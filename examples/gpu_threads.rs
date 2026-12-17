//! N threads, each with its own renderer: `gpu_threads <threads> <rounds> <free|make|life>`
//! free: no lock; make: one at a time while a renderer is made; life: one renderer alive at a time
//! edges: one at a time while a renderer is made and while it is dropped, drawing in parallel
//! churn, churn-make, churn-life, churn-edges: the same locks, but each renderer is dropped at once without drawing
use alice_game_engine::math::Vec3;
use alice_game_engine::scene_image::{SceneCamera, SceneImageRenderer};
use alice_game_engine::vrm_render::{ToonParams, ToonPart};
use std::sync::Mutex;

static ONE: Mutex<()> = Mutex::new(());

fn camera() -> SceneCamera {
    SceneCamera { eye: Vec3::new(0.0, 9.9, 6.4), target: Vec3::new(0.0, 0.0, -3.5), fov_y: 0.56, near: 1.0, far: 40.0 }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let threads: usize = a[1].parse().unwrap();
    let rounds: usize = a[2].parse().unwrap();
    let churn = a[3].starts_with("churn");
    let mode = a[3].trim_start_matches("churn-").to_string();
    let handles: Vec<_> = (0..threads)
        .map(|t| {
            let mode = mode.clone();
            std::thread::Builder::new().name(format!("drawer {t}")).spawn(move || {
                let positions = [[-1.0, 0.0, -1.0], [1.0, 0.0, -1.0], [0.0, 0.0, 1.0]];
                let normals = [[0.0, 1.0, 0.0]; 3];
                let indices = [0, 2, 1];
                let part = ToonPart {
                    positions: &positions, normals: &normals, indices: &indices,
                    params: ToonParams { view_proj: [0.0; 16], base_color: [0.5, 0.6, 0.3, 1.0], shade_color: [0.5, 0.6, 0.3, 1.0],
                        light_dir: [1.0, 0.0, -1.0], shading_shift: 0.0, shading_toony: 1.0, clear: [1.0; 4] },
                    paint: None, outline: None, surface: None,
                };
                let mut drawn = 0;
                for _ in 0..rounds {
                    let life = (mode == "life").then(|| ONE.lock().unwrap());
                    let mut s = {
                        let _make = (mode == "make" || mode == "edges").then(|| ONE.lock().unwrap());
                        SceneImageRenderer::new(1280, 720).unwrap()
                    };
                    s.add_image(2, 2, &[255; 16]).unwrap();
                    for _ in 0..if churn { 0 } else { t * 3 + 1 } {
                        let img = s.draw(&camera(), [0.1, 0.1, 0.1, 1.0], &[part], &[]).unwrap();
                        assert_eq!(img.rgba.len(), 1280 * 720 * 4);
                        drawn += 1;
                    }
                    {
                        let _gone = (mode == "edges").then(|| ONE.lock().unwrap());
                        drop(s);
                    }
                    drop(life);
                }
                drawn
            }).unwrap()
        })
        .collect();
    let drawn: Vec<_> = handles.into_iter().map(|h| h.join().map_err(|_| ())).collect();
    let failed = drawn.iter().filter(|d| d.is_err()).count();
    let images: usize = drawn.iter().flatten().sum();
    println!("DONE {threads} threads, {failed} failed, {images} images");
    std::process::exit(i32::from(failed > 0));
}
