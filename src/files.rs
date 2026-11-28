//! Locating TeX input files, fonts and map files.
//!
//! Files are looked up first relative to the working directory, then in the
//! TeX trees listed in the `ls-R` databases (the same databases kpathsea uses).

use crate::fxhash::FxHashMap as HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Default, Clone)]
struct Index {
    dirs: Vec<PathBuf>,
    /// file name -> directories containing it, in tree order
    names: HashMap<Box<str>, Vec<u32>>,
}

#[derive(Default, Clone)]
pub struct FileFinder {
    pub cwd: PathBuf,
    /// Built on first use, so documents that only read local files never pay for it.
    index: std::cell::OnceCell<Index>,
}

impl FileFinder {
    pub fn new(cwd: PathBuf) -> FileFinder {
        FileFinder { cwd, index: std::cell::OnceCell::new() }
    }

    fn index(&self) -> &Index {
        self.index.get_or_init(|| {
            let mut ix = Index::default();
            for root in texmf_roots() {
                load_ls_r(&mut ix, &root);
            }
            ix
        })
    }

    /// Finds `name`, trying `name` then `name + ext` (when `name` has no extension).
    /// `subdir_hint` prefers paths containing that component (e.g. "fonts/tfm").
    pub fn find(&self, name: &str, ext: &str, subdir_hint: &str) -> Option<PathBuf> {
        let has_ext = Path::new(name).extension().is_some();
        let mut candidates = Vec::new();
        if !has_ext || !ext.is_empty() && !name.ends_with(ext) {
            candidates.push(format!("{name}{ext}"));
        }
        candidates.push(name.to_string());
        for c in &candidates {
            let p = if Path::new(c).is_absolute() { PathBuf::from(c) } else { self.cwd.join(c) };
            if p.is_file() {
                return Some(p);
            }
        }
        for c in &candidates {
            let base = Path::new(c).file_name()?.to_str()?;
            let ix = self.index();
            if let Some(list) = ix.names.get(base) {
                let paths: Vec<PathBuf> = list.iter().map(|&d| ix.dirs[d as usize].join(base)).collect();
                let pick = paths
                    .iter()
                    .find(|p| p.to_string_lossy().contains(subdir_hint) && p.is_file())
                    .or_else(|| paths.iter().find(|p| p.is_file()));
                if let Some(p) = pick {
                    return Some(p.clone());
                }
            }
        }
        None
    }
}

fn load_ls_r(ix: &mut Index, root: &Path) {
    let Ok(text) = std::fs::read_to_string(root.join("ls-R")) else {
        return;
    };
    let mut dir = u32::MAX;
    for line in text.lines() {
        if line.is_empty() || line.starts_with('%') {
            continue;
        }
        if let Some(d) = line.strip_suffix(':') {
            let d = d.strip_prefix("./").unwrap_or(d);
            let d = if d == "." { "" } else { d };
            ix.dirs.push(root.join(d));
            dir = (ix.dirs.len() - 1) as u32;
            continue;
        }
        if dir == u32::MAX {
            ix.dirs.push(root.to_path_buf());
            dir = (ix.dirs.len() - 1) as u32;
        }
        match ix.names.get_mut(line) {
            Some(v) => v.push(dir),
            None => {
                ix.names.insert(line.into(), vec![dir]);
            }
        }
    }
}

fn roots_cache_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))?;
    Some(base.join("instantex").join("texmf-roots"))
}

/// The TeX trees to search: from $INSTANTEX_TEXMF, a small cache, or kpathsea.
fn texmf_roots() -> Vec<PathBuf> {
    if let Ok(v) = std::env::var("INSTANTEX_TEXMF") {
        return std::env::split_paths(&v).collect();
    }
    let cache = roots_cache_path();
    if let Some(c) = &cache {
        if let Ok(text) = std::fs::read_to_string(c) {
            let roots: Vec<PathBuf> = text.lines().filter(|l| !l.is_empty()).map(PathBuf::from).collect();
            if !roots.is_empty() && roots.iter().all(|r| r.join("ls-R").is_file()) {
                return roots;
            }
        }
    }
    let roots = discover_roots();
    if let Some(c) = &cache {
        if let Some(dir) = c.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let text: String = roots.iter().map(|r| format!("{}\n", r.display())).collect();
        let _ = std::fs::write(c, text);
    }
    roots
}

fn discover_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    // Ask kpathsea where the trees are, once.
    if let Ok(out) = Command::new("kpsewhich").arg("-var-value=TEXMFDBS").output() {
        let s = String::from_utf8_lossy(&out.stdout);
        for part in s.trim().split(|c| c == ':' || c == ';') {
            let part = part.trim_start_matches('!').trim_start_matches('!');
            let part = part.trim_matches(|c| c == '{' || c == '}');
            for p in part.split(',') {
                let p = p.trim_start_matches('!');
                if !p.is_empty() && Path::new(p).join("ls-R").is_file() {
                    roots.push(PathBuf::from(p));
                }
            }
        }
    }
    if roots.is_empty() {
        for p in [
            "/usr/share/texlive/texmf-dist",
            "/usr/share/texmf",
            "/var/lib/texmf",
            "/usr/local/texlive/2024/texmf-dist",
            "/usr/local/texlive/2025/texmf-dist",
            "/usr/local/texlive/2026/texmf-dist",
        ] {
            if Path::new(p).join("ls-R").is_file() {
                roots.push(PathBuf::from(p));
            }
        }
    }
    roots
}
