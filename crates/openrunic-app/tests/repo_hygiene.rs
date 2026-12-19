//! Repository clean-room hygiene test: ensures no proprietary game assets, binary archives,
//! packed caches, or screenshots are ever present in the repository tree or git index.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const BLOCKED_EXTENSIONS: &[&str] = &[
    "pak",
    "man",
    "mod",
    "zip",
    "dat",
    "adm",
    "layout",
    "cmp",
    "raw",
    "hie",
    "template",
    "animation",
    "ruleset",
    "levelset",
    "mesh",
    "skeleton",
    "material",
    "particle",
    "pu",
    "compositor",
    "program",
    "imageset",
    "looknfeel",
    "scheme",
    "dds",
    "tga",
    "ogg",
    "wav",
    "mp3",
    "bik",
    "ttf",
    "otf",
    "exe",
    "dll",
    "so",
    "dylib",
    "oridx",
    "ortex",
    "ormsh",
    "orlvl",
    "ppm",
    "png",
    "jpg",
    "jpeg",
    "bmp",
];

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

fn is_blocked(path: &Path) -> Option<String> {
    let ext = path.extension()?.to_string_lossy().to_ascii_lowercase();
    if BLOCKED_EXTENSIONS.contains(&ext.as_str()) {
        Some(ext)
    } else {
        None
    }
}

#[test]
fn workspace_contains_no_blocked_asset_extensions() {
    let root = repo_root();
    let mut violations = Vec::new();
    let mut stack = vec![root.clone()];

    while let Some(dir) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if matches!(
                name.as_str(),
                ".git" | "target" | ".openrunic" | "dist" | "__pycache__"
            ) {
                continue;
            }
            if path.is_dir() {
                stack.push(path);
            } else if let Some(ext) = is_blocked(&path) {
                let rel = path.strip_prefix(&root).unwrap_or(&path);
                violations.push(format!("{} (.{ext})", rel.display()));
            }
        }
    }

    assert!(
        violations.is_empty(),
        "blocked asset/binary files found in workspace:\n  {}",
        violations.join("\n  ")
    );
}

#[test]
fn git_index_tracks_no_blocked_asset_extensions() {
    let root = repo_root();
    let Ok(out) = Command::new("git")
        .arg("-C")
        .arg(&root)
        .args(["ls-files", "-z"])
        .output()
    else {
        return;
    };
    if !out.status.success() {
        return;
    }
    let mut violations = Vec::new();
    for raw in out.stdout.split(|&b| b == 0) {
        if raw.is_empty() {
            continue;
        }
        let s = String::from_utf8_lossy(raw);
        let p = Path::new(s.as_ref());
        if let Some(ext) = is_blocked(p) {
            violations.push(format!("{s} (.{ext})"));
        }
    }
    assert!(
        violations.is_empty(),
        "blocked asset/binary files tracked in git:\n  {}",
        violations.join("\n  ")
    );
}
