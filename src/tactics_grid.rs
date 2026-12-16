//! Integer tactics board: movement range and a board that advances row by row.
//!
//! Rules only, no drawing (`scene2d::TileMap` stays the drawing side). Every
//! quantity is an integer, so the same board gives the same answer on every
//! machine.
//!
//! - Cells are [`crate::battle::GridCell`] in **world** coordinates: `x` is the
//!   column, `y` the world row. When the board advances, units keep their
//!   coordinates; the rows move under them.
//! - The board holds a fixed number of rows in a ring. [`TacticsGrid::advance`]
//!   drops the back row (it collapses) and adds a new front row. A row that is
//!   not held answers "absent" (`None` / [`TacticsGridError::OutsideBoard`]).
//! - Entering a cell costs that cell's `u16` cost. [`BLOCKED`] cannot be
//!   entered. The start cell's own cost is not paid. Moves are 4-neighbour.
//! - [`TacticsGrid::reachable`] is an integer Dijkstra. Sums are `u32` with
//!   checked addition; a sum that would overflow is treated as out of budget.
//! - Tie-break: cells are settled in increasing `(cost, y, x)` order, and a
//!   cell's parent is the first settled neighbour that reaches it at its final
//!   cost. So among predecessors `p` with `dist[p] + cost(v) == dist[v]`, the
//!   parent is the one with the smallest `(dist[p], p.y, p.x)`. The reachable
//!   set and costs do not depend on this rule; only parents and paths do.

use crate::battle::GridCell;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// Cost value of a cell that cannot be entered.
pub const BLOCKED: u16 = u16::MAX;

/// Most cells a board may hold.
pub const MAX_CELLS: u64 = 1 << 24;

/// Why a board operation was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum TacticsGridError {
    /// Width or row count is zero.
    ZeroSize,
    /// Width × rows is above [`MAX_CELLS`].
    TooLarge,
    /// A world row number would pass `i32::MAX`.
    RowOverflow,
    /// A row slice had the wrong length.
    RowLength { expected: u32, got: usize },
    /// The world row is not held by the board.
    RowNotHeld { y: i32 },
    /// The cell is not on the board (column out of range or row not held).
    OutsideBoard { x: i32, y: i32 },
    /// A cell of the path names a parent that is not among the reachable cells.
    /// [`TacticsGrid::reachable`] never builds such a tree; the path is refused, not guessed.
    ParentNotReached { x: i32, y: i32 },
}

impl core::fmt::Display for TacticsGridError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::ZeroSize => write!(f, "board width and row count must be non-zero"),
            Self::TooLarge => write!(f, "board holds more than {MAX_CELLS} cells"),
            Self::RowOverflow => write!(f, "world row number would pass i32::MAX"),
            Self::RowLength { expected, got } => {
                write!(f, "row has {got} cells, board width is {expected}")
            }
            Self::RowNotHeld { y } => write!(f, "world row {y} is not held by the board"),
            Self::OutsideBoard { x, y } => write!(f, "cell ({x}, {y}) is not on the board"),
            Self::ParentNotReached { x, y } => {
                write!(f, "parent cell ({x}, {y}) is not among the reachable cells")
            }
        }
    }
}

impl std::error::Error for TacticsGridError {}

/// One reachable cell: its total entry cost and the neighbour it was reached from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reach {
    pub cell: GridCell,
    pub cost: u32,
    /// `None` for the start cell.
    pub parent: Option<GridCell>,
}

/// A board of `width` columns holding `rows` consecutive world rows in a ring.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TacticsGrid {
    width: u32,
    rows: u32,
    /// `rows - 1`, checked to fit `i32` at construction.
    span: i32,
    back_row: i32,
    cost: Vec<u16>,
}

impl TacticsGrid {
    /// A board holding world rows `back_row ..= back_row + rows - 1`, every cell [`BLOCKED`].
    ///
    /// # Errors
    /// [`TacticsGridError::ZeroSize`] for a zero width or row count, [`TacticsGridError::TooLarge`]
    /// above [`MAX_CELLS`], [`TacticsGridError::RowOverflow`] when the front row would pass `i32::MAX`.
    pub fn new(width: u32, rows: u32, back_row: i32) -> Result<Self, TacticsGridError> {
        if width == 0 || rows == 0 {
            return Err(TacticsGridError::ZeroSize);
        }
        let cells = u64::from(width) * u64::from(rows);
        if cells > MAX_CELLS {
            return Err(TacticsGridError::TooLarge);
        }
        Self::front_of(back_row, rows)?;
        let span = i32::try_from(rows - 1).map_err(|_| TacticsGridError::RowOverflow)?;
        Ok(Self {
            width,
            rows,
            span,
            back_row,
            cost: vec![BLOCKED; cells as usize],
        })
    }

    fn front_of(back_row: i32, rows: u32) -> Result<i32, TacticsGridError> {
        let span = i32::try_from(rows - 1).map_err(|_| TacticsGridError::RowOverflow)?;
        back_row
            .checked_add(span)
            .ok_or(TacticsGridError::RowOverflow)
    }

    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    #[must_use]
    pub const fn rows(&self) -> u32 {
        self.rows
    }

    /// Oldest world row still held.
    #[must_use]
    pub const fn back_row(&self) -> i32 {
        self.back_row
    }

    /// Newest world row held.
    #[must_use]
    pub const fn front_row(&self) -> i32 {
        // Cannot overflow: checked at construction and on every advance.
        self.back_row + self.span
    }

    /// Ring slot of world row `y`, if the row is held.
    fn slot(&self, y: i32) -> Option<usize> {
        let offset = i64::from(y) - i64::from(self.back_row);
        if offset < 0 || offset >= i64::from(self.rows) {
            return None;
        }
        // rem_euclid keeps negative world rows on the right slot.
        Some(i64::from(y).rem_euclid(i64::from(self.rows)) as usize)
    }

    fn index(&self, cell: GridCell) -> Option<usize> {
        if cell.x < 0 || i64::from(cell.x) >= i64::from(self.width) {
            return None;
        }
        let slot = self.slot(cell.y)?;
        Some(slot * self.width as usize + cell.x as usize)
    }

    /// Writes the costs of held world row `y`.
    ///
    /// # Errors
    /// [`TacticsGridError::RowLength`] when `costs` is not one row long,
    /// [`TacticsGridError::RowNotHeld`] when the board does not hold row `y`.
    pub fn set_row(&mut self, y: i32, costs: &[u16]) -> Result<(), TacticsGridError> {
        if costs.len() != self.width as usize {
            return Err(TacticsGridError::RowLength {
                expected: self.width,
                got: costs.len(),
            });
        }
        let slot = self.slot(y).ok_or(TacticsGridError::RowNotHeld { y })?;
        let w = self.width as usize;
        self.cost[slot * w..(slot + 1) * w].copy_from_slice(costs);
        Ok(())
    }

    /// Drops the back row and adds `costs` as the new front row.
    /// Returns the world row that collapsed.
    ///
    /// # Errors
    /// [`TacticsGridError::RowLength`] when `costs` is not one row long,
    /// [`TacticsGridError::RowOverflow`] when the new front row would pass `i32::MAX`
    /// (the board is unchanged).
    pub fn advance(&mut self, costs: &[u16]) -> Result<i32, TacticsGridError> {
        if costs.len() != self.width as usize {
            return Err(TacticsGridError::RowLength {
                expected: self.width,
                got: costs.len(),
            });
        }
        let new_back = self
            .back_row
            .checked_add(1)
            .ok_or(TacticsGridError::RowOverflow)?;
        let new_front = Self::front_of(new_back, self.rows)?;
        let dropped = self.back_row;
        self.back_row = new_back;
        self.set_row(new_front, costs)?;
        Ok(dropped)
    }

    /// Cost of entering `cell`; `None` if it is not on the board or is [`BLOCKED`].
    #[must_use]
    pub fn cost(&self, cell: GridCell) -> Option<u16> {
        self.raw_cost(cell).filter(|&c| c != BLOCKED)
    }

    /// Stored cost of `cell` including [`BLOCKED`]; `None` if it is not on the board.
    #[must_use]
    pub fn raw_cost(&self, cell: GridCell) -> Option<u16> {
        self.index(cell).map(|i| self.cost[i])
    }

    /// Every cell reachable from `start` with total entry cost `<= budget`,
    /// sorted by `(y, x)`. The start cell (cost 0, no parent) is included.
    ///
    /// # Errors
    /// [`TacticsGridError::OutsideBoard`] when `start` is not on the board.
    pub fn reachable(&self, start: GridCell, budget: u32) -> Result<Vec<Reach>, TacticsGridError> {
        let start_index = self.index(start).ok_or(TacticsGridError::OutsideBoard {
            x: start.x,
            y: start.y,
        })?;
        let n = self.cost.len();
        let mut dist = vec![u32::MAX; n];
        let mut parent: Vec<Option<GridCell>> = vec![None; n];
        let mut done = vec![false; n];
        let mut out = Vec::new();
        // Min-heap on (cost, y, x).
        let mut heap = BinaryHeap::new();
        dist[start_index] = 0;
        heap.push(Reverse((0u32, start.y, start.x)));
        while let Some(Reverse((d, y, x))) = heap.pop() {
            let cell = GridCell::new(x, y);
            let Some(i) = self.index(cell) else { continue };
            if done[i] || d != dist[i] {
                continue;
            }
            done[i] = true;
            out.push(Reach {
                cell,
                cost: d,
                parent: parent[i],
            });
            for (dx, dy) in [(0, -1), (-1, 0), (1, 0), (0, 1)] {
                let (Some(nx), Some(ny)) = (x.checked_add(dx), y.checked_add(dy)) else {
                    continue;
                };
                let next = GridCell::new(nx, ny);
                let Some(j) = self.index(next) else { continue };
                let c = self.cost[j];
                if c == BLOCKED || done[j] {
                    continue;
                }
                let Some(nd) = d.checked_add(u32::from(c)) else {
                    continue;
                };
                // Strictly better only: the first settled parent keeps a tie.
                if nd <= budget && nd < dist[j] {
                    dist[j] = nd;
                    parent[j] = Some(cell);
                    heap.push(Reverse((nd, ny, nx)));
                }
            }
        }
        out.sort_unstable_by_key(|r| (r.cell.y, r.cell.x));
        Ok(out)
    }

    /// The chosen path from `start` to `target` (both ends included), or
    /// `None` if `target` is not reachable within `budget`.
    ///
    /// # Errors
    /// [`TacticsGridError::OutsideBoard`] when `start` is not on the board,
    /// [`TacticsGridError::ParentNotReached`] when the tree of parents is broken.
    pub fn path(
        &self,
        start: GridCell,
        budget: u32,
        target: GridCell,
    ) -> Result<Option<Vec<GridCell>>, TacticsGridError> {
        walk_back(&self.reachable(start, budget)?, target)
    }
}

/// The path to `target` along the parents of `reach`, which is sorted by `(y, x)`; `None` if
/// `target` is not in it.
fn walk_back(reach: &[Reach], target: GridCell) -> Result<Option<Vec<GridCell>>, TacticsGridError> {
    let find = |c: GridCell| {
        reach
            .binary_search_by_key(&(c.y, c.x), |r| (r.cell.y, r.cell.x))
            .ok()
            .map(|k| reach[k])
    };
    let Some(mut at) = find(target) else {
        return Ok(None);
    };
    let mut path = vec![at.cell];
    while let Some(p) = at.parent {
        at = find(p).ok_or(TacticsGridError::ParentNotReached { x: p.x, y: p.y })?;
        path.push(at.cell);
    }
    path.reverse();
    Ok(Some(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reach(x: i32, y: i32, cost: u32, parent: Option<(i32, i32)>) -> Reach {
        Reach {
            cell: GridCell::new(x, y),
            cost,
            parent: parent.map(|(x, y)| GridCell::new(x, y)),
        }
    }

    /// Written by hand: start (0,0) -> (1,0) -> (2,0), then the same tree without (1,0).
    #[test]
    fn a_missing_parent_is_refused_and_named() {
        let whole = [
            reach(0, 0, 0, None),
            reach(1, 0, 1, Some((0, 0))),
            reach(2, 0, 2, Some((1, 0))),
        ];
        let target = GridCell::new(2, 0);
        assert_eq!(
            walk_back(&whole, target),
            Ok(Some(vec![
                GridCell::new(0, 0),
                GridCell::new(1, 0),
                GridCell::new(2, 0)
            ]))
        );
        let broken = [whole[0], whole[2]];
        assert_eq!(
            walk_back(&broken, target),
            Err(TacticsGridError::ParentNotReached { x: 1, y: 0 })
        );
        assert_eq!(walk_back(&broken, GridCell::new(1, 0)), Ok(None));
    }
}
