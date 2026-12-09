//! Locating TeX input files, fonts and map files.
//!
//! Files are looked up first relative to the working directory, then in the
//! TeX trees listed in the `ls-R` databases (the same databases kpathsea uses),
//! after the trees kpathsea searches on disk (such as `TEXMFHOME`).

use std::path::{Path, PathBuf};
use std::process::Command;

/// The names in the `ls-R` databases, as one sorted table that is read from
/// a cache file in a single read and searched in place: a full TeX Live has a
/// quarter of a million files, too many to put in a hash table on every run.
#[derive(Default, Clone)]
struct Index {
    dirs: Vec<PathBuf>,
    /// (name offset, name length, directory) triples, sorted by name, then
    /// in tree order; 12 bytes each.
    entries: Vec<u8>,
    names: Vec<u8>,
}

impl Index {
    fn len(&self) -> usize {
        self.entries.len() / 12
    }
    fn entry(&self, i: usize) -> (&[u8], u32) {
        let e = &self.entries[i * 12..i * 12 + 12];
        let off = u32::from_le_bytes([e[0], e[1], e[2], e[3]]) as usize;
        let len = u32::from_le_bytes([e[4], e[5], e[6], e[7]]) as usize;
        let dir = u32::from_le_bytes([e[8], e[9], e[10], e[11]]);
        (&self.names[off..off + len], dir)
    }
    /// The directories holding `name`, in tree order.
    fn lookup(&self, name: &[u8]) -> Vec<u32> {
        let (mut lo, mut hi) = (0, self.len());
        while lo < hi {
            let mid = (lo + hi) / 2;
            if self.entry(mid).0 < name {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        let mut out = Vec::new();
        while lo < self.len() && self.entry(lo).0 == name {
            out.push(self.entry(lo).1);
            lo += 1;
        }
        out
    }
    fn build(roots: &[PathBuf]) -> Index {
        let mut dirs = Vec::new();
        let mut list: Vec<(Box<str>, u32)> = Vec::new();
        for root in roots {
            load_ls_r(&mut dirs, &mut list, root);
        }
        Self::from_list(dirs, list)
    }
    /// An index of the files on disk under `roots` (trees kpathsea searches
    /// without `ls-R`, such as `TEXMFHOME`).
    fn walk(roots: &[PathBuf]) -> Index {
        let mut dirs = Vec::new();
        let mut list: Vec<(Box<str>, u32)> = Vec::new();
        // Only the directories InstanTeX looks in (`tex/`, `fonts/`), so a
        // large cache elsewhere in `TEXMFVAR` costs nothing.
        for root in roots {
            for top in ["tex", "fonts"] {
                walk_dir(&mut dirs, &mut list, &root.join(top), 0);
            }
        }
        Self::from_list(dirs, list)
    }
    fn from_list(dirs: Vec<PathBuf>, mut list: Vec<(Box<str>, u32)>) -> Index {
        list.sort_by(|a, b| a.0.cmp(&b.0)); // stable: tree order within a name
        let mut ix = Index { dirs, entries: Vec::with_capacity(list.len() * 12), names: Vec::new() };
        for (name, dir) in list {
            ix.entries.extend_from_slice(&(ix.names.len() as u32).to_le_bytes());
            ix.entries.extend_from_slice(&(name.len() as u32).to_le_bytes());
            ix.entries.extend_from_slice(&dir.to_le_bytes());
            ix.names.extend_from_slice(name.as_bytes());
        }
        ix
    }
    fn encode(&self, stamp: &[u8]) -> Vec<u8> {
        let mut out = b"ITEXLSR1".to_vec();
        let put = |out: &mut Vec<u8>, b: &[u8]| {
            out.extend_from_slice(&(b.len() as u64).to_le_bytes());
            out.extend_from_slice(b);
        };
        put(&mut out, stamp);
        let mut dirs: Vec<u8> = Vec::new();
        for d in &self.dirs {
            dirs.extend_from_slice(d.to_string_lossy().as_bytes());
            dirs.push(0);
        }
        put(&mut out, &dirs);
        put(&mut out, &self.entries);
        put(&mut out, &self.names);
        out
    }
    fn decode(data: Vec<u8>, stamp: &[u8]) -> Option<Index> {
        let mut p = 8;
        let get = |p: &mut usize| -> Option<std::ops::Range<usize>> {
            let start = p.checked_add(8)?;
            let n = usize::try_from(u64::from_le_bytes(data.get(*p..start)?.try_into().ok()?)).ok()?;
            let r = start..start.checked_add(n)?;
            data.get(r.clone())?;
            *p = r.end;
            Some(r)
        };
        if !data.starts_with(b"ITEXLSR1") {
            return None;
        }
        let st = get(&mut p)?;
        if &data[st] != stamp {
            return None;
        }
        let d = get(&mut p)?;
        let e = get(&mut p)?;
        let n = get(&mut p)?;
        let entries = &data[e];
        let names = &data[n];
        if !entries.len().is_multiple_of(12) {
            return None;
        }
        let dirs: Vec<PathBuf> = data[d].split(|&b| b == 0).filter(|s| !s.is_empty()).map(|s| PathBuf::from(String::from_utf8_lossy(s).into_owned())).collect();
        for chunk in entries.as_chunks::<12>().0 {
            let off = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]) as usize;
            let len = u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]) as usize;
            let dir = u32::from_le_bytes([chunk[8], chunk[9], chunk[10], chunk[11]]) as usize;
            if !off.checked_add(len).is_some_and(|end| end <= names.len()) || dir >= dirs.len() {
                return None;
            }
        }
        Some(Index { dirs, entries: entries.to_vec(), names: names.to_vec() })
    }
}

/// Whether TeX may read a file it was asked for by this name (`openin_any`, default `a`).
pub fn in_name_ok(name: &str) -> bool {
    name_ok(name, &std::env::var("openin_any").unwrap_or_default(), "a")
}

/// Whether TeX may write a file of this name (`openout_any`, default `p`).
pub fn out_name_ok(name: &str) -> bool {
    name_ok(name, &std::env::var("openout_any").unwrap_or_default(), "p")
}

/// kpathsea's check of a file name (`kpathsea_name_ok`), with TeX Live's
/// settings: `a` allows any name; `r` refuses dot files other than `.tex`;
/// `p` (paranoid) also refuses absolute names outside `TEXMFOUTPUT` and
/// names that go up a directory with `..`.
pub fn name_ok(name: &str, choice: &str, default: &str) -> bool {
    let choice = if choice.is_empty() { default } else { choice };
    if matches!(choice.as_bytes()[0], b'a' | b'y' | b'1') {
        return true;
    }
    let base = name.rsplit('/').next().unwrap_or(name);
    if base.is_empty() || base.starts_with('.') && base != ".tex" {
        return false;
    }
    if matches!(choice.as_bytes()[0], b'r' | b'n' | b'0') {
        return true;
    }
    if Path::new(name).is_absolute() {
        let out = std::env::var("TEXMFOUTPUT").unwrap_or_default();
        let out = out.trim_end_matches('/');
        if out.is_empty() || !name.strip_prefix(out).is_some_and(|rest| rest.starts_with('/')) {
            return false;
        }
    }
    !name.split('/').any(|part| part == "..")
}

/// TeX Live puts a job name that contains spaces in quotes (so `\jobname.aux`
/// is one file name).
pub fn quote_job_name(stem: Vec<u8>) -> Vec<u8> {
    if stem.contains(&b' ') {
        let mut q = vec![b'"'];
        q.extend(stem);
        q.push(b'"');
        q
    } else {
        stem
    }
}

#[derive(Default, Clone)]
pub struct FileFinder {
    pub cwd: PathBuf,
    /// The TeX trees and their index, built on first use, so documents that
    /// only read local files never pay for it.
    index: std::cell::OnceCell<[(Vec<PathBuf>, Index); 2]>,
    /// When recording, every path probed: (path, whether it was found).
    /// A preamble snapshot depends on all of them staying as they were.
    pub probes: std::cell::RefCell<Option<Vec<(PathBuf, bool)>>>,
    /// Directory listings for case-insensitive lookups, with the directory's mtime.
    listings: std::cell::RefCell<std::collections::HashMap<PathBuf, (Option<std::time::SystemTime>, Vec<String>)>>,
}

impl FileFinder {
    pub fn new(cwd: PathBuf) -> FileFinder {
        FileFinder { cwd, ..Default::default() }
    }

    /// The trees searched on disk (`TEXMFHOME` and the like), then the trees
    /// with `ls-R` databases, each with its index, in kpathsea's search order.
    fn index(&self) -> &[(Vec<PathBuf>, Index); 2] {
        self.index.get_or_init(|| {
            let Trees { disk, ls_r } = texmf_roots();
            let disk_ix = Index::walk(&disk);
            let ix = Self::load_index(&ls_r);
            [(disk, disk_ix), (ls_r, ix)]
        })
    }

    fn load_index(roots: &[PathBuf]) -> Index {
        // The cache is valid while the roots and their ls-R files are unchanged.
        let mut stamp = Vec::new();
        for r in roots {
            stamp.extend_from_slice(r.to_string_lossy().as_bytes());
            if let Ok(m) = std::fs::metadata(r.join("ls-R")) {
                let t = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
                stamp.extend_from_slice(format!(" {} {t}\n", m.len()).as_bytes());
            }
        }
        let path = cache_base().map(|b| b.join("ls-R.idx"));
        if let Some(ix) = path.as_ref().and_then(|p| std::fs::read(p).ok()).and_then(|d| Index::decode(d, &stamp)) {
            return ix;
        }
        let ix = Index::build(roots);
        if let Some(p) = &path {
            if let Some(dir) = p.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let tmp = p.with_extension(format!("{}.tmp", std::process::id()));
            if std::fs::write(&tmp, ix.encode(&stamp)).is_ok() {
                let _ = std::fs::rename(&tmp, p);
            }
        }
        ix
    }

    /// A found file's name as kpathsea gives it to TeX: `./name` for a file
    /// under the working directory, `../name` above it, else the full path.
    pub fn shown_name(&self, path: &Path) -> String {
        match path.strip_prefix(&self.cwd) {
            Ok(rel) if rel.starts_with("..") => rel.display().to_string(),
            Ok(rel) => format!("./{}", rel.display()),
            Err(_) => path.display().to_string(),
        }
    }

    /// Finds `name`, trying `name` then `name + ext` (when `name` has no extension).
    /// In the TeX trees, only files under `subdir` (e.g. "fonts/tfm") count,
    /// as kpathsea searches each kind of file in its own directories: TeX
    /// inputs under `tex/`, preferring `tex/latex` then `tex/generic`, never
    /// the copies that documentation directories hold.
    /// A name that `openin_any` refuses (see `name_ok`) is not found.
    pub fn find(&self, name: &str, ext: &str, subdir: &str) -> Option<PathBuf> {
        let r = if in_name_ok(name) { self.find_inner(name, ext, subdir) } else { None };
        if let Some(log) = self.probes.borrow_mut().as_mut() {
            match &r {
                Some(p) => log.push((p.clone(), true)),
                None => log.push((self.cwd.join(name), false)),
            }
        }
        r
    }

    fn find_inner(&self, name: &str, ext: &str, subdir: &str) -> Option<PathBuf> {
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
            if let Some(log) = self.probes.borrow_mut().as_mut() {
                log.push((p, false));
            }
        }
        for c in &candidates {
            let base = Path::new(c).file_name()?.to_str()?;
            // (tree, rank within the tree, path), in kpathsea's search order.
            let mut found: Vec<(usize, u8, PathBuf)> = Vec::new();
            let mut first_tree = 0;
            for (roots, ix) in self.index() {
                found.extend(ix.lookup(base.as_bytes()).iter().filter_map(|&d| {
                    let dir = &ix.dirs[d as usize];
                    let (tree, rel) = roots.iter().enumerate().find_map(|(i, r)| Some((first_tree + i, dir.strip_prefix(r).ok()?)))?;
                    search_rank(rel, subdir).map(|rank| (tree, rank, dir.join(base)))
                }));
                first_tree += roots.len();
            }
            found.sort_by_key(|(tree, rank, _)| (*tree, *rank)); // stable: tree order within a rank
            if let Some((_, _, p)) = found.into_iter().find(|(_, _, p)| p.is_file()) {
                return Some(p);
            }
        }
        // Like kpathsea (texmf_casefold_search), accept a name that differs
        // only in case when nothing matches exactly.
        for c in &candidates {
            let p = if Path::new(c).is_absolute() { PathBuf::from(c) } else { self.cwd.join(c) };
            let (Some(dir), Some(base)) = (p.parent(), p.file_name().and_then(|b| b.to_str())) else { continue };
            let Ok(meta) = std::fs::metadata(dir) else { continue };
            let mtime = meta.modified().ok();
            let mut ls = self.listings.borrow_mut();
            let entry = ls.entry(dir.to_path_buf()).or_default();
            if entry.0 != mtime || mtime.is_none() {
                let names = std::fs::read_dir(dir).map(|rd| rd.flatten().filter_map(|e| e.file_name().into_string().ok()).collect()).unwrap_or_default();
                *entry = (mtime, names);
            }
            if let Some(n) = entry.1.iter().find(|n| n.eq_ignore_ascii_case(base)) {
                let q = dir.join(n);
                if q.is_file() {
                    return Some(q);
                }
            }
        }
        None
    }
}

/// Where a directory of a TeX tree (`rel`, relative to the tree) comes in
/// kpathsea's search for files under `subdir`, or None if it is not searched.
/// TeX inputs (`subdir` "tex/") follow pdfLaTeX's `TEXINPUTS`,
/// `$TEXMF/tex/{latex,generic,}//`.
fn search_rank(rel: &Path, subdir: &str) -> Option<u8> {
    if !rel.starts_with(subdir) {
        return None;
    }
    if Path::new(subdir) != Path::new("tex") {
        return Some(0);
    }
    Some(if rel.starts_with("tex/latex") {
        0
    } else if rel.starts_with("tex/generic") {
        1
    } else {
        2
    })
}

fn load_ls_r(dirs: &mut Vec<PathBuf>, list: &mut Vec<(Box<str>, u32)>, root: &Path) {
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
            dirs.push(root.join(d));
            dir = (dirs.len() - 1) as u32;
            continue;
        }
        if dir == u32::MAX {
            dirs.push(root.to_path_buf());
            dir = (dirs.len() - 1) as u32;
        }
        list.push((line.into(), dir));
    }
}

/// InstanTeX's cache directory: `$INSTANTEX_CACHE`, else
/// `$XDG_CACHE_HOME/instantex`, else `~/.cache/instantex`.
pub fn cache_base() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("INSTANTEX_CACHE") {
        return Some(PathBuf::from(d));
    }
    let base = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))?;
    Some(base.join("instantex"))
}

fn roots_cache_path() -> Option<PathBuf> {
    Some(cache_base()?.join("texmf-trees"))
}

/// The TeX trees to search, in kpathsea's order.
#[derive(Default, Debug, PartialEq)]
struct Trees {
    /// Trees kpathsea searches on disk (`TEXMF` entries without `!!`, such as
    /// `TEXMFHOME`, where people put their own packages without running
    /// `mktexlsr`). They come first in TeX Live's `TEXMF`.
    disk: Vec<PathBuf>,
    /// Trees searched through their `ls-R` databases (`TEXMFDBS`).
    ls_r: Vec<PathBuf>,
}

/// The TeX trees to search: from $INSTANTEX_TEXMF (`ls-R` trees only), a
/// small cache, or kpathsea.
fn texmf_roots() -> Trees {
    if let Ok(v) = std::env::var("INSTANTEX_TEXMF") {
        return Trees { disk: Vec::new(), ls_r: std::env::split_paths(&v).collect() };
    }
    let cache = roots_cache_path();
    if let Some(c) = &cache {
        if let Ok(text) = std::fs::read_to_string(c) {
            let mut t = Trees::default();
            for l in text.lines() {
                match l.split_once(' ') {
                    Some(("disk", p)) => t.disk.push(PathBuf::from(p)),
                    Some(("ls-R", p)) => t.ls_r.push(PathBuf::from(p)),
                    _ => {}
                }
            }
            if !t.ls_r.is_empty() && t.ls_r.iter().all(|r| r.join("ls-R").is_file()) {
                return t;
            }
        }
    }
    let t = discover_roots();
    if let Some(c) = &cache {
        if let Some(dir) = c.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let mut text = String::new();
        for r in &t.disk {
            text.push_str(&format!("disk {}\n", r.display()));
        }
        for r in &t.ls_r {
            text.push_str(&format!("ls-R {}\n", r.display()));
        }
        let tmp = c.with_extension(format!("{}.tmp", std::process::id()));
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, c);
        }
    }
    t
}

/// The entries of a kpathsea path value such as `{!!/a,/b}:/c`, with their
/// `!!` (search only through `ls-R`) marks. Entries are separated by commas
/// in braces and by the platform's path separator (`;` on Windows, where
/// `:` belongs to drive letters).
fn kpse_path_entries(value: &str) -> Vec<(bool, String)> {
    let sep = if cfg!(windows) { ';' } else { ':' };
    value
        .trim()
        .split(|c| c == ',' || c == sep)
        .map(|p| p.trim_matches(|c| c == '{' || c == '}'))
        .filter(|p| !p.is_empty())
        .map(|p| (p.starts_with("!!"), p.trim_start_matches('!').to_string()))
        .collect()
}

fn kpse_var(name: &str) -> Option<String> {
    let out = Command::new("kpsewhich").arg(format!("-var-value={name}")).output().ok()?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn discover_roots() -> Trees {
    let mut t = Trees::default();
    // Ask kpathsea where the trees are, once.
    if let Some(s) = kpse_var("TEXMFDBS") {
        for (_, p) in kpse_path_entries(&s) {
            if Path::new(&p).join("ls-R").is_file() {
                t.ls_r.push(PathBuf::from(p));
            }
        }
    }
    if t.ls_r.is_empty() {
        for p in [
            "/usr/share/texlive/texmf-dist",
            "/usr/share/texmf",
            "/var/lib/texmf",
            "/usr/local/texlive/2024/texmf-dist",
            "/usr/local/texlive/2025/texmf-dist",
            "/usr/local/texlive/2026/texmf-dist",
        ] {
            if Path::new(p).join("ls-R").is_file() {
                t.ls_r.push(PathBuf::from(p));
            }
        }
    }
    // The trees kpathsea searches on disk. They are kept even when they do
    // not exist yet, so a ~/texmf made later is found without clearing the cache.
    if let Some(s) = kpse_var("TEXMF") {
        for (ls_r_only, p) in kpse_path_entries(&s) {
            let p = PathBuf::from(p);
            if !ls_r_only && !t.ls_r.contains(&p) && !t.disk.contains(&p) {
                t.disk.push(p);
            }
        }
    }
    t
}

/// Lists the files under `dir` into an index, as kpathsea's disk search
/// sees them (dot directories are skipped, symbolic links followed).
fn walk_dir(dirs: &mut Vec<PathBuf>, list: &mut Vec<(Box<str>, u32)>, dir: &Path, depth: u32) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut subdirs = Vec::new();
    let mut id = None;
    for e in rd.flatten() {
        let Ok(name) = e.file_name().into_string() else { continue };
        let path = e.path();
        if path.is_dir() {
            if !name.starts_with('.') && depth < 32 {
                subdirs.push(path);
            }
            continue;
        }
        let d = *id.get_or_insert_with(|| {
            dirs.push(dir.to_path_buf());
            (dirs.len() - 1) as u32
        });
        list.push((name.into(), d));
    }
    subdirs.sort();
    for s in subdirs {
        walk_dir(dirs, list, &s, depth + 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_raw(stamp: &[u8], dirs: &[u8], entries: &[u8], names: &[u8]) -> Vec<u8> {
        let mut out = b"ITEXLSR1".to_vec();
        for b in [stamp, dirs, entries, names] {
            out.extend_from_slice(&(b.len() as u64).to_le_bytes());
            out.extend_from_slice(b);
        }
        out
    }

    fn entry_bytes(off: u32, len: u32, dir: u32) -> [u8; 12] {
        let mut e = [0u8; 12];
        e[0..4].copy_from_slice(&off.to_le_bytes());
        e[4..8].copy_from_slice(&len.to_le_bytes());
        e[8..12].copy_from_slice(&dir.to_le_bytes());
        e
    }

    #[test]
    fn decode_roundtrip_valid() {
        let ix = Index {
            dirs: vec![PathBuf::from("/texmf/tex")],
            entries: entry_bytes(0, 9, 0).to_vec(),
            names: b"plain.tex".to_vec(),
        };
        let encoded = ix.encode(b"stamp");
        let decoded = Index::decode(encoded, b"stamp").expect("valid index should decode");
        assert_eq!(decoded.dirs, vec![PathBuf::from("/texmf/tex")]);
        assert_eq!(decoded.lookup(b"plain.tex"), vec![0]);
    }

    #[test]
    fn decode_rejects_bad_magic_stamp_and_truncation() {
        let raw = make_raw(b"stamp", b"/texmf\0", &entry_bytes(0, 5, 0), b"a.tex");
        assert!(Index::decode(raw[..7].to_vec(), b"stamp").is_none());
        assert!(Index::decode(raw[..raw.len() - 1].to_vec(), b"stamp").is_none());
        assert!(Index::decode(raw.clone(), b"other").is_none());
        let mut bad_magic = raw;
        bad_magic[0] = b'X';
        assert!(Index::decode(bad_magic, b"stamp").is_none());
    }

    #[test]
    fn decode_rejects_unaligned_entries() {
        let raw = make_raw(b"stamp", b"/texmf\0", &[0u8; 11], b"a.tex");
        assert!(Index::decode(raw, b"stamp").is_none());
        let raw = make_raw(b"stamp", b"/texmf\0", &[0u8; 13], b"a.tex");
        assert!(Index::decode(raw, b"stamp").is_none());
    }

    #[test]
    fn decode_rejects_out_of_bounds_name_slice() {
        let raw = make_raw(b"stamp", b"/texmf\0", &entry_bytes(0, 6, 0), b"a.tex");
        assert!(Index::decode(raw, b"stamp").is_none());
        let raw = make_raw(b"stamp", b"/texmf\0", &entry_bytes(4, 2, 0), b"a.tex");
        assert!(Index::decode(raw, b"stamp").is_none());
        let raw = make_raw(b"stamp", b"/texmf\0", &entry_bytes(u32::MAX, 1, 0), b"a.tex");
        assert!(Index::decode(raw, b"stamp").is_none());
    }

    #[test]
    fn decode_rejects_out_of_bounds_dir_index() {
        let raw = make_raw(b"stamp", b"/texmf\0", &entry_bytes(0, 5, 1), b"a.tex");
        assert!(Index::decode(raw, b"stamp").is_none());
        let raw = make_raw(b"stamp", b"", &entry_bytes(0, 5, 0), b"a.tex");
        assert!(Index::decode(raw, b"stamp").is_none());
    }

    #[test]
    fn tree_files_are_found_where_kpathsea_looks() {
        let root = std::env::temp_dir().join(format!("instantex-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        // A tree as TeX Live lays it out: documentation holds copies of
        // configuration files that pdflatex never reads (din1505's natbib.cfg).
        let files = ["doc/latex/din1505/natbib.cfg", "tex/plain/x/both.tex", "tex/latex/x/both.tex", "doc/latex/x/only-doc.sty", "fonts/tfm/x/f.tfm"];
        for f in files {
            let p = root.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, "").unwrap();
        }
        let ls_r = "% ls-R\n./doc/latex/din1505:\nnatbib.cfg\n\n./doc/latex/x:\nonly-doc.sty\n\n./fonts/tfm/x:\nf.tfm\n\n./tex/plain/x:\nboth.tex\n\n./tex/latex/x:\nboth.tex\n";
        std::fs::write(root.join("ls-R"), ls_r).unwrap();
        let cwd = root.join("work");
        std::fs::create_dir_all(&cwd).unwrap();
        let finder = FileFinder::new(cwd);
        let roots = vec![root.clone()];
        let _ = finder.index.set([(Vec::new(), Index::default()), (roots.clone(), Index::build(&roots))]);

        assert_eq!(finder.find("natbib.cfg", ".tex", "tex/"), None);
        assert_eq!(finder.find("only-doc", ".sty", "tex/"), None);
        assert_eq!(finder.find("both", ".tex", "tex/"), Some(root.join("tex/latex/x/both.tex")));
        assert_eq!(finder.find("f", ".tfm", "fonts/tfm"), Some(root.join("fonts/tfm/x/f.tfm")));
        assert_eq!(finder.find("f", ".tfm", "tex/"), None);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn home_tree_is_searched_on_disk_before_ls_r_trees() {
        let base = std::env::temp_dir().join(format!("instantex-home-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (home, dist) = (base.join("texmf"), base.join("dist"));
        std::fs::create_dir_all(home.join("tex/latex/mine")).unwrap();
        std::fs::create_dir_all(home.join("doc/mine")).unwrap();
        std::fs::create_dir_all(dist.join("tex/latex/x")).unwrap();
        std::fs::write(home.join("tex/latex/mine/mine.sty"), "").unwrap();
        std::fs::write(home.join("tex/latex/mine/both.sty"), "").unwrap();
        std::fs::write(home.join("doc/mine/doc.sty"), "").unwrap();
        std::fs::write(dist.join("tex/latex/x/both.sty"), "").unwrap();
        std::fs::write(dist.join("ls-R"), "% ls-R\n./tex/latex/x:\nboth.sty\n").unwrap();
        let cwd = base.join("work");
        std::fs::create_dir_all(&cwd).unwrap();
        let finder = FileFinder::new(cwd);
        let (disk, ls_r) = (vec![home.clone()], vec![dist.clone()]);
        let _ = finder.index.set([(disk.clone(), Index::walk(&disk)), (ls_r.clone(), Index::build(&ls_r))]);

        assert_eq!(finder.find("mine", ".sty", "tex/"), Some(home.join("tex/latex/mine/mine.sty")));
        assert_eq!(finder.find("both", ".sty", "tex/"), Some(home.join("tex/latex/mine/both.sty")));
        assert_eq!(finder.find("doc", ".sty", "tex/"), None);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn kpathsea_path_values_are_split_into_trees() {
        let v = "{{}/h/.texlive/texmf-config,/h/texmf,!!/usr/local/share/texmf,!!/usr/share/texlive/texmf-dist}\n";
        assert_eq!(
            kpse_path_entries(v),
            vec![
                (false, "/h/.texlive/texmf-config".to_string()),
                (false, "/h/texmf".to_string()),
                (true, "/usr/local/share/texmf".to_string()),
                (true, "/usr/share/texlive/texmf-dist".to_string()),
            ]
        );
    }

    #[test]
    fn name_checks_follow_kpathsea() {
        assert!(name_ok("/etc/passwd", "a", "p"));
        assert!(name_ok("../x.tex", "", "a"));
        assert!(!name_ok(".bashrc", "r", "a"));
        assert!(name_ok("sub/.tex", "r", "a"));
        assert!(name_ok("chapters/one.aux", "p", "a"));
        assert!(!name_ok("/etc/passwd", "p", "a"));
        assert!(!name_ok("../x.tex", "", "p"));
        assert!(!name_ok("a/../../x.tex", "p", "a"));
        assert!(!name_ok("dir/.ssh", "p", "a"));
        assert!(name_ok("a..b.tex", "p", "a"));
    }
}
