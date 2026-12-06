//! Stamps the binary with a hash of its sources, so a format file written by
//! one build is never read by another (their memory layouts may differ).
use std::hash::{Hash, Hasher};

fn main() {
    let mut files: Vec<_> = std::fs::read_dir("src").unwrap().filter_map(|e| e.ok()).map(|e| e.path()).collect();
    files.sort();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for f in &files {
        println!("cargo:rerun-if-changed={}", f.display());
        std::fs::read(f).unwrap_or_default().hash(&mut h);
    }
    println!("cargo:rerun-if-changed=Cargo.lock");
    std::fs::read("Cargo.lock").unwrap_or_default().hash(&mut h);
    println!("cargo:rustc-env=INSTANTEX_BUILD={:016x}", h.finish());
}
