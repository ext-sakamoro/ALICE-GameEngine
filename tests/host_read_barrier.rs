//! Every buffer the CPU reads after the GPU wrote it gets the move to `MAP_READ` recorded first
//!
//! wgpu does not record that move when a buffer is mapped (the `TODO(#9306)` in wgpu-core's
//! `Buffer::map_async`), so on Vulkan nothing orders the copy before the host's read unless
//! [`gpu_wait::before_host_read`] is called. This scan reads the sources, not the program, so a
//! new readback without the call fails here on every adapter, GPU or not
//!
//! Every `.rs` file under the crate's directory is read (all but build output and hidden
//! directories), so a readback in a new directory is seen too. Counted, each on its own:
//! mappings (`map_async`, only inside `gpu_wait`), reads (`read_buffer(` calls), and calls of `before_host_read` that name the same buffer as the read
//! below them, within [`BACK`] lines before the encoder is submitted. Nothing counted is a failure
//!
//! [`gpu_wait::before_host_read`]: alice_game_engine::gpu_wait::before_host_read

use std::fs;
use std::path::{Path, PathBuf};

const THIS_FILE: &str = "host_read_barrier.rs";

/// How many lines above the submit the call may be: the copy and the call sit in the same
/// encoding block
const BACK: usize = 30;

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            // build output and hidden directories (.git and the like) hold no sources of ours
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.') || name.starts_with("target") {
                continue;
            }
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs")
            && path.file_name().is_some_and(|n| n != THIS_FILE)
        {
            out.push(path);
        }
    }
}

fn sources() -> Vec<(PathBuf, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    rust_files(root, &mut files);
    files.sort();
    files
        .into_iter()
        .map(|p| {
            let text = fs::read_to_string(&p).expect("read a source file");
            (p, text)
        })
        .collect()
}

/// The second argument of a call `name(a, &b, ...)` on `line`, without the `&`
fn second_arg(line: &str, name: &str) -> Option<String> {
    let start = line.find(name)? + name.len();
    let args = &line[start..];
    let second = args.split(',').nth(1)?.trim();
    let second = second
        .trim_start_matches('&')
        .trim_end_matches([')', ';'])
        .trim();
    Some(second.to_string())
}

#[test]
fn every_read_of_a_mapped_buffer_has_its_barrier_recorded() {
    let files = sources();
    assert!(files.len() > 10, "found only {} source files", files.len());
    let mut reads = 0;
    let mut missing = Vec::new();
    for (path, text) in &files {
        let lines: Vec<&str> = text.lines().collect();
        for (i, line) in lines.iter().enumerate() {
            if !line.contains("read_buffer(") || line.contains("fn read_buffer") {
                continue;
            }
            if line.trim_start().starts_with("//") {
                continue;
            }
            reads += 1;
            let Some(buffer) = second_arg(line, "read_buffer(") else {
                missing.push(format!("{}:{}: no buffer argument", path.display(), i + 1));
                continue;
            };
            // back to the submit of the encoder, then the call between the copy and that submit
            let submit = (0..i).rev().take(4).find(|&j| lines[j].contains("submit("));
            let covered = submit.is_some_and(|j| {
                (j.saturating_sub(BACK)..j).any(|k| {
                    lines[k].contains("before_host_read(")
                        && second_arg(lines[k], "before_host_read(").as_deref()
                            == Some(buffer.as_str())
                })
            });
            if !covered {
                missing.push(format!("{}:{}: {buffer}", path.display(), i + 1));
            }
        }
    }
    assert!(reads > 0, "no read of a mapped buffer found");
    assert!(
        missing.is_empty(),
        "reads without before_host_read on the same buffer just before the submit: {missing:#?}"
    );
}

#[test]
fn buffers_are_mapped_only_inside_gpu_wait() {
    let files = sources();
    let mut mappings = Vec::new();
    for (path, text) in &files {
        for (i, line) in text.lines().enumerate() {
            if line.contains(".map_async(") && !line.trim_start().starts_with("//") {
                mappings.push(format!("{}:{}", path.display(), i + 1));
            }
        }
    }
    assert_eq!(
        mappings.len(),
        1,
        "map_async outside read_buffer: {mappings:#?}"
    );
    assert!(mappings[0].contains("gpu_wait.rs"), "{mappings:?}");
}
