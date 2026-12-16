//! Oracles for `tactics_grid`: reachable set, cost and chosen parent.
//!
//! Every expected value here is computed by code in this file that does not
//! call the module under test:
//! - brute force over every simple path (boards up to 5×5, budget bounded),
//! - breadth-first search when every cost is 1,
//! - Bellman-Ford relaxation (a different algorithm from the module's).
//!
//! The chosen parent of a cell is checked against the rule written in the
//! module doc: among predecessors `p` with `dist[p] + cost(v) == dist[v]`,
//! the one with the smallest `(dist[p], p.y, p.x)`.

use alice_game_engine::battle::GridCell;
use alice_game_engine::tactics_grid::{Reach, TacticsGrid, TacticsGridError, BLOCKED};
use std::collections::{BTreeMap, VecDeque};

/// Small linear congruential generator for test boards only (Knuth MMIX
/// constants), independent of anything in the engine.
struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as u32
    }
}

struct Board {
    w: usize,
    h: usize,
    y0: i32,
    cost: Vec<u16>,
}

impl Board {
    fn at(&self, x: i32, y: i32) -> Option<u16> {
        let ry = y - self.y0;
        if x < 0 || ry < 0 || x as usize >= self.w || ry as usize >= self.h {
            return None;
        }
        let c = self.cost[ry as usize * self.w + x as usize];
        (c != BLOCKED).then_some(c)
    }
    fn neighbours(x: i32, y: i32) -> [(i32, i32); 4] {
        [(x, y - 1), (x - 1, y), (x + 1, y), (x, y + 1)]
    }
    fn grid(&self) -> TacticsGrid {
        let mut g = TacticsGrid::new(self.w as u32, self.h as u32, self.y0).unwrap();
        for ry in 0..self.h {
            g.set_row(
                self.y0 + ry as i32,
                &self.cost[ry * self.w..(ry + 1) * self.w],
            )
            .unwrap();
        }
        g
    }
}

fn random_board(rng: &mut Lcg, w: usize, h: usize, unit_cost: bool) -> Board {
    let y0 = (rng.next() % 7) as i32 - 3;
    let cost = (0..w * h)
        .map(|_| {
            let r = rng.next() % 10;
            if r == 0 {
                BLOCKED
            } else if unit_cost {
                1
            } else {
                1 + (rng.next() % 4) as u16
            }
        })
        .collect();
    Board { w, h, y0, cost }
}

/// Minimum cost to every cell over all simple paths from `start`, within `budget`.
fn brute_force(
    b: &Board,
    start: (i32, i32),
    budget: u32,
    nodes: &mut u64,
) -> BTreeMap<(i32, i32), u32> {
    fn walk(
        b: &Board,
        at: (i32, i32),
        spent: u32,
        budget: u32,
        seen: &mut Vec<(i32, i32)>,
        best: &mut BTreeMap<(i32, i32), u32>,
        nodes: &mut u64,
    ) {
        *nodes += 1;
        let e = best.entry(at).or_insert(u32::MAX);
        if spent < *e {
            *e = spent;
        }
        for n in Board::neighbours(at.0, at.1) {
            if seen.contains(&n) {
                continue;
            }
            if let Some(c) = b.at(n.0, n.1) {
                let s = spent + u32::from(c);
                if s <= budget {
                    seen.push(n);
                    walk(b, n, s, budget, seen, best, nodes);
                    seen.pop();
                }
            }
        }
    }
    let mut best = BTreeMap::new();
    let mut seen = vec![start];
    walk(b, start, 0, budget, &mut seen, &mut best, nodes);
    best
}

fn bfs(b: &Board, start: (i32, i32), budget: u32) -> BTreeMap<(i32, i32), u32> {
    let mut d = BTreeMap::new();
    d.insert(start, 0u32);
    let mut q = VecDeque::from([start]);
    while let Some(p) = q.pop_front() {
        let dp = d[&p];
        if dp == budget {
            continue;
        }
        for n in Board::neighbours(p.0, p.1) {
            if b.at(n.0, n.1).is_some() && !d.contains_key(&n) {
                d.insert(n, dp + 1);
                q.push_back(n);
            }
        }
    }
    d
}

fn bellman_ford(b: &Board, start: (i32, i32), budget: u32) -> BTreeMap<(i32, i32), u32> {
    let cells: Vec<(i32, i32)> = (0..b.h as i32)
        .flat_map(|ry| (0..b.w as i32).map(move |x| (x, b.y0 + ry)))
        .collect();
    let mut d: BTreeMap<(i32, i32), u32> = BTreeMap::new();
    d.insert(start, 0);
    for _ in 0..cells.len() {
        let mut changed = false;
        for &u in &cells {
            let Some(&du) = d.get(&u) else { continue };
            for v in Board::neighbours(u.0, u.1) {
                if let Some(c) = b.at(v.0, v.1) {
                    let nd = du + u32::from(c);
                    if nd < *d.get(&v).unwrap_or(&u32::MAX) {
                        d.insert(v, nd);
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }
    d.retain(|_, v| *v <= budget);
    d
}

fn as_map(r: &[Reach]) -> BTreeMap<(i32, i32), u32> {
    r.iter().map(|e| ((e.cell.x, e.cell.y), e.cost)).collect()
}

/// Counts (false reach, missed reach, wrong cost) between module and oracle.
fn compare(
    got: &BTreeMap<(i32, i32), u32>,
    want: &BTreeMap<(i32, i32), u32>,
) -> (usize, usize, usize) {
    let false_reach = got.keys().filter(|k| !want.contains_key(k)).count();
    let missed = want.keys().filter(|k| !got.contains_key(k)).count();
    let wrong = got
        .iter()
        .filter(|(k, v)| want.get(k).is_some_and(|w| w != *v))
        .count();
    (false_reach, missed, wrong)
}

fn start_cell(rng: &mut Lcg, b: &mut Board) -> (i32, i32) {
    let x = (rng.next() as usize % b.w) as i32;
    let ry = rng.next() as usize % b.h;
    b.cost[ry * b.w + x as usize] = 1;
    (x, b.y0 + ry as i32)
}

#[test]
fn reachable_matches_brute_force_up_to_5x5() {
    let mut rng = Lcg(0x5eed_0001);
    let (mut compared, mut fr, mut mi, mut wr, mut nodes) = (0usize, 0, 0, 0, 0u64);
    for case in 0..2000 {
        let w = 1 + case % 5;
        let h = 1 + (case / 5) % 5;
        let mut b = random_board(&mut rng, w, h, false);
        let s = start_cell(&mut rng, &mut b);
        let budget = rng.next() % 15;
        let want = brute_force(&b, s, budget, &mut nodes);
        let got = as_map(&b.grid().reachable(GridCell::new(s.0, s.1), budget).unwrap());
        let (a, c, d) = compare(&got, &want);
        fr += a;
        mi += c;
        wr += d;
        compared += want.len();
    }
    eprintln!("brute force: cells compared {compared}, false reach {fr}, missed {mi}, wrong cost {wr}, dfs nodes {nodes}");
    assert!(compared > 8000, "too few cells compared: {compared}");
    assert_eq!((fr, mi, wr), (0, 0, 0));
}

#[test]
fn reachable_matches_bfs_when_every_cost_is_one() {
    let mut rng = Lcg(0x5eed_0002);
    let (mut compared, mut fr, mut mi, mut wr) = (0usize, 0, 0, 0);
    for case in 0..300 {
        let w = 1 + case % 12;
        let h = 1 + (case / 12) % 12;
        let mut b = random_board(&mut rng, w, h, true);
        let s = start_cell(&mut rng, &mut b);
        let budget = rng.next() % 16;
        let want = bfs(&b, s, budget);
        let got = as_map(&b.grid().reachable(GridCell::new(s.0, s.1), budget).unwrap());
        let (a, c, d) = compare(&got, &want);
        fr += a;
        mi += c;
        wr += d;
        compared += want.len();
    }
    eprintln!("bfs: cells compared {compared}, false reach {fr}, missed {mi}, wrong cost {wr}");
    assert!(compared > 5000, "too few cells compared: {compared}");
    assert_eq!((fr, mi, wr), (0, 0, 0));
}

#[test]
fn reachable_and_parent_match_bellman_ford() {
    let mut rng = Lcg(0x5eed_0003);
    let (mut compared, mut fr, mut mi, mut wr, mut parents, mut bad_parent, mut ties) =
        (0usize, 0, 0, 0, 0usize, 0usize, 0usize);
    for case in 0..300 {
        let w = 1 + case % 14;
        let h = 1 + (case / 14) % 14;
        let mut b = random_board(&mut rng, w, h, case % 3 == 0);
        let s = start_cell(&mut rng, &mut b);
        // Every fourth board has no budget limit, so a blocked cell (cost 65535) would be
        // reachable if the search entered it.
        let budget = if case % 4 == 1 {
            u32::MAX
        } else {
            rng.next() % 25
        };
        let want = bellman_ford(&b, s, budget);
        let reach = b.grid().reachable(GridCell::new(s.0, s.1), budget).unwrap();
        let got = as_map(&reach);
        let (a, c, d) = compare(&got, &want);
        fr += a;
        mi += c;
        wr += d;
        compared += want.len();
        for e in &reach {
            let v = (e.cell.x, e.cell.y);
            if v == s {
                assert_eq!(e.parent, None, "start has no parent");
                continue;
            }
            let cv = u32::from(b.at(v.0, v.1).unwrap());
            let mut cands: Vec<(u32, i32, i32)> = Board::neighbours(v.0, v.1)
                .into_iter()
                .filter_map(|p| want.get(&p).map(|&dp| (dp, p.1, p.0)))
                .filter(|&(dp, _, _)| Some(&(dp + cv)) == want.get(&v))
                .collect();
            cands.sort_unstable();
            if cands.len() > 1 {
                ties += 1;
            }
            parents += 1;
            let expect = cands.first().map(|&(_, y, x)| GridCell::new(x, y));
            if e.parent != expect {
                bad_parent += 1;
            }
        }
    }
    eprintln!(
        "bellman-ford: cells compared {compared}, false reach {fr}, missed {mi}, wrong cost {wr}; parents {parents} (with a tie {ties}), wrong parent {bad_parent}"
    );
    assert!(
        compared > 5000 && ties > 200,
        "too little coverage: {compared} cells, {ties} ties"
    );
    assert_eq!((fr, mi, wr, bad_parent), (0, 0, 0, 0));
}

#[test]
fn path_follows_parents_back_to_start() {
    // 3×3 all cost 1, start at the centre of the top row (world row 10).
    let b = Board {
        w: 3,
        h: 3,
        y0: 10,
        cost: vec![1; 9],
    };
    let g = b.grid();
    let path = g
        .path(GridCell::new(1, 10), 4, GridCell::new(2, 12))
        .unwrap()
        .unwrap();
    // Ties are broken toward the smaller (cost, y, x) parent: (2,12) has parents
    // (2,11) and (1,12), both at cost 2; (2,11) has y 11 < 12, so it wins.
    // (2,11) has parents (1,11) and (2,10), both at cost 1; (2,10) has y 10.
    assert_eq!(
        path,
        vec![
            GridCell::new(1, 10),
            GridCell::new(2, 10),
            GridCell::new(2, 11),
            GridCell::new(2, 12)
        ]
    );
    assert_eq!(
        g.path(GridCell::new(1, 10), 2, GridCell::new(2, 12))
            .unwrap(),
        None
    );
}

/// The tree of parents is whole on every board: each reachable cell's parent is reachable too, and
/// the path to it runs from the start by neighbour steps whose entry costs add up to the cost that
/// Bellman-Ford (this file) gives. So `ParentNotReached` never comes out of a real board.
#[test]
fn every_reachable_cell_has_a_whole_path() {
    let mut rng = Lcg(0x7061_7468);
    let mut paths = 0usize;
    let mut longest = 0usize;
    for round in 0..200 {
        let w = 1 + (rng.next() % 7) as usize;
        let h = 1 + (rng.next() % 8) as usize;
        let mut b = random_board(&mut rng, w, h, round % 2 == 0);
        let start = start_cell(&mut rng, &mut b);
        let budget = rng.next() % 16;
        let g = b.grid();
        let from = GridCell::new(start.0, start.1);
        let want = bellman_ford(&b, start, budget);
        let reach = g.reachable(from, budget).unwrap();
        assert_eq!(as_map(&reach), want, "round {round}");
        for r in &reach {
            let cell = (r.cell.x, r.cell.y);
            match r.parent {
                None => assert_eq!(cell, start, "round {round}: only the start has no parent"),
                Some(p) => assert!(
                    want.contains_key(&(p.x, p.y)),
                    "round {round}: parent of {cell:?} is not reachable"
                ),
            }
            let path = g.path(from, budget, r.cell).unwrap().unwrap();
            assert_eq!(path.first(), Some(&from), "round {round}");
            assert_eq!(path.last(), Some(&r.cell), "round {round}");
            let mut sum = 0;
            for s in path.windows(2) {
                assert!(
                    Board::neighbours(s[0].x, s[0].y).contains(&(s[1].x, s[1].y)),
                    "round {round}: {:?} to {:?} is not one step",
                    s[0],
                    s[1]
                );
                sum += u32::from(b.at(s[1].x, s[1].y).unwrap());
            }
            assert_eq!(
                sum, want[&cell],
                "round {round}: cost of the path to {cell:?}"
            );
            paths += 1;
            longest = longest.max(path.len());
        }
    }
    assert!(paths >= 1000, "only {paths} paths compared");
    assert!(longest >= 6, "longest path has only {longest} cells");
}

#[test]
fn advancing_drops_the_back_row_and_keeps_world_coordinates() {
    let mut g = TacticsGrid::new(2, 3, 0).unwrap();
    for y in 0..3 {
        g.set_row(y, &[1, 1]).unwrap();
    }
    let unit = GridCell::new(1, 2);
    assert_eq!(g.advance(&[2, 2]).unwrap(), 0, "row 0 collapses");
    assert_eq!(g.advance(&[3, 3]).unwrap(), 1, "row 1 collapses");
    assert_eq!((g.back_row(), g.front_row()), (2, 4));
    // The unit's world coordinate is unchanged and its row still exists.
    assert_eq!(g.cost(unit), Some(1));
    assert_eq!(g.cost(GridCell::new(0, 3)), Some(2));
    assert_eq!(g.cost(GridCell::new(0, 4)), Some(3));
    // Rows that left the ring, and rows not yet made, answer "absent".
    for y in [-1, 0, 1, 5, 6] {
        assert_eq!(g.cost(GridCell::new(0, y)), None, "row {y}");
    }
    // The ring slot that held row 0 now holds row 3; reading it by the old
    // world row must not return the new row's cost.
    assert_eq!(g.cost(GridCell::new(1, 0)), None);
    // A start cell in a collapsed row is refused.
    assert_eq!(
        g.reachable(GridCell::new(0, 1), 3),
        Err(TacticsGridError::OutsideBoard { x: 0, y: 1 })
    );
}

#[test]
fn bad_input_is_refused() {
    assert_eq!(
        TacticsGrid::new(0, 3, 0).err(),
        Some(TacticsGridError::ZeroSize)
    );
    assert_eq!(
        TacticsGrid::new(3, 0, 0).err(),
        Some(TacticsGridError::ZeroSize)
    );
    assert_eq!(
        TacticsGrid::new(u32::MAX, u32::MAX, 0).err(),
        Some(TacticsGridError::TooLarge)
    );
    // The front row would pass i32::MAX.
    assert_eq!(
        TacticsGrid::new(2, 3, i32::MAX - 1).err(),
        Some(TacticsGridError::RowOverflow)
    );
    let mut g = TacticsGrid::new(2, 2, i32::MAX - 1).unwrap();
    assert_eq!(
        g.set_row(0, &[1, 1]),
        Err(TacticsGridError::RowNotHeld { y: 0 })
    );
    assert_eq!(
        g.set_row(i32::MAX - 1, &[1]),
        Err(TacticsGridError::RowLength {
            expected: 2,
            got: 1
        })
    );
    assert_eq!(g.advance(&[1, 1]), Err(TacticsGridError::RowOverflow));
    let g = TacticsGrid::new(2, 2, 0).unwrap();
    assert_eq!(
        g.reachable(GridCell::new(2, 0), 1),
        Err(TacticsGridError::OutsideBoard { x: 2, y: 0 })
    );
}

#[test]
fn a_new_grid_is_blocked_everywhere() {
    let g = TacticsGrid::new(3, 3, 0).unwrap();
    assert_eq!(g.cost(GridCell::new(1, 1)), None);
    assert_eq!(g.raw_cost(GridCell::new(1, 1)), Some(BLOCKED));
}

#[test]
fn large_costs_do_not_overflow() {
    // Costs near u16::MAX on a long corridor and a u32::MAX budget.
    let w = 4000u32;
    let mut g = TacticsGrid::new(w, 1, 0).unwrap();
    g.set_row(0, &vec![BLOCKED - 1; w as usize]).unwrap();
    let r = g.reachable(GridCell::new(0, 0), u32::MAX).unwrap();
    assert_eq!(r.len(), w as usize);
    let last = r.iter().find(|e| e.cell.x == w as i32 - 1).unwrap();
    assert_eq!(last.cost, (w - 1) * u32::from(BLOCKED - 1));
}

#[test]
fn blocked_cells_are_never_entered_even_with_a_huge_budget() {
    // 3×1 corridor with the middle blocked: the far end is unreachable at any budget.
    let b = Board {
        w: 3,
        h: 1,
        y0: 0,
        cost: vec![1, BLOCKED, 1],
    };
    let r = b.grid().reachable(GridCell::new(0, 0), u32::MAX).unwrap();
    assert_eq!(
        r.iter().map(|e| e.cell).collect::<Vec<_>>(),
        vec![GridCell::new(0, 0)]
    );
}
