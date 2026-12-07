//! Preamble snapshots: the state of a LaTeX run when it reaches the line with
//! `\begin{document}`, saved so the next run of the same document can start
//! there instead of loading the class and packages again.
//!
//! A snapshot is taken at the top of `main_control`, where nothing is on the
//! Rust stack, as soon as the main file's current line is the
//! `\begin{document}` line. It holds what a format holds plus the input stack,
//! the transcript so far, and the PDF state. It is used only when the key (the
//! build, the format, the job and the bytes of the file through that line)
//! matches and every file the preamble looked for is as it was.

use crate::engine::Engine;
use crate::fmt::Format;
use crate::input::{FileLevel, InputLevel};
use crate::token::Token;
use std::path::{Path, PathBuf};
use std::rc::Rc;

const MAGIC: &[u8; 8] = b"ITEXSNP\x02";

/// A snapshot to take during this run.
#[derive(Clone)]
pub struct Checkpoint {
    /// The line (1-based) holding `\begin{document}`, and the offset just past it.
    pub line: i32,
    pub end: usize,
    pub key: Vec<u8>,
    pub snap_path: PathBuf,
    pub deps_path: PathBuf,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Deps {
    pub key: Vec<u8>,
    /// Every path probed while the preamble ran, with (size, mtime) when it existed.
    pub files: Vec<(PathBuf, Option<(u64, u128)>)>,
}

#[derive(serde::Serialize, serde::Deserialize)]
enum Level {
    File { name: String, data: Option<Vec<u8>>, next: usize, buf: Vec<u8>, loc: usize, state: u8, line: i32, terminal: bool, source: u32 },
    Toks { list: Vec<Token>, pos: usize, kind: u8, param_start: usize, cs: u32 },
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Snapshot {
    format: Format,
    input: Vec<Level>,
    param_stack: Vec<Vec<Token>>,
    sources: Vec<PathBuf>,
    log: Vec<u8>,
    term: Vec<u8>,
    file_offset: usize,
    term_offset: usize,
    open_parens: i32,
    job_name: Vec<u8>,
    jobname_set: bool,
    align_state: i32,
    pdf: crate::pdfext::PdfState,
    randoms: crate::random::Randoms,
    random_seed: i32,
    page: crate::page::PageState,
    cur_list: crate::engine::ListState,
    shown_mode: i32,
    mag_set: i32,
    last_badness: i32,
    deletions_allowed: bool,
    dead_cycles: i32,
    insert_penalties: i32,
}

pub fn file_stamp(p: &Path) -> Option<(u64, u128)> {
    let m = std::fs::metadata(p).ok()?;
    let t = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    Some((m.len(), t))
}

/// Whether the snapshot recorded in `deps_path` can be used for `key`.
pub fn deps_match(deps_path: &Path, key: &[u8]) -> bool {
    let Ok(d) = std::fs::read(deps_path) else { return false };
    let Ok(deps) = bincode::deserialize::<Deps>(&d) else { return false };
    if std::env::var_os("INSTANTEX_DEBUG").is_some() {
        eprintln!("snapshot key {}", if deps.key == key { "matches" } else { "differs" });
        for (p, st) in &deps.files {
            if file_stamp(p) != *st {
                eprintln!("snapshot dependency changed: {}", p.display());
            }
        }
    }
    deps.key == key && deps.files.iter().all(|(p, st)| file_stamp(p) == *st)
}

impl Engine {
    /// Called at the top of `main_control` while a checkpoint is pending.
    pub(crate) fn maybe_checkpoint(&mut self) {
        let Some(cp) = self.checkpoint.as_ref() else { return };
        // The main file is the second file level (the terminal is the first).
        let files: Vec<usize> = (0..self.input.len()).filter(|&i| matches!(self.input[i], InputLevel::File(_))).collect();
        if files.len() != 2 || files[0] != 0 {
            return;
        }
        let InputLevel::File(f) = &self.input[files[1]] else { return };
        if f.line < cp.line {
            return;
        }
        let cp = self.checkpoint.take().unwrap();
        if std::env::var_os("INSTANTEX_DEBUG").is_some() {
            eprintln!("checkpoint at line {} (want {}), state {}", f.line, cp.line, if self.quiet_state() { "ok" } else { "busy" });
        }
        // The probe log stays: `--serve` records it for its own snapshots,
        // which depend on the files looked for in the preamble too.
        if f.line != cp.line || f.next != cp.end || f.pseudo.is_some() || f.read.is_some() || !self.quiet_state() {
            self.term_record = None;
            return;
        }
        // The main file is covered by the key (its bytes through the
        // \begin{document} line), not by its time stamp.
        let main_path = self.sources.get(f.source as usize).cloned();
        if let Some(data) = self.capture_snapshot() {
            let mut files: Vec<(PathBuf, Option<(u64, u128)>)> = Vec::new();
            let probes = self.finder.probes.borrow().clone().unwrap_or_default();
            let mut seen = std::collections::HashSet::new();
            if let Some(m) = main_path {
                seen.insert(m);
            }
            for (p, _) in probes.into_iter().chain(self.sources.iter().skip(1).map(|p| (p.clone(), true))) {
                if seen.insert(p.clone()) {
                    let st = file_stamp(&p);
                    files.push((p, st));
                }
            }
            let deps = Deps { key: cp.key.clone(), files };
            if let Ok(d) = bincode::serialize(&deps) {
                if let Some(dir) = cp.snap_path.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                // Write the snapshot first and the deps last, each atomically,
                // so a reader never pairs new deps with an old snapshot.
                let _ = std::fs::remove_file(&cp.deps_path);
                let tmp = cp.snap_path.with_extension(format!("{}.tmp", std::process::id()));
                if std::fs::write(&tmp, &data).is_ok() && std::fs::rename(&tmp, &cp.snap_path).is_ok() {
                    let tmp = cp.deps_path.with_extension(format!("{}.dtmp", std::process::id()));
                    if std::fs::write(&tmp, &d).is_ok() {
                        let _ = std::fs::rename(&tmp, &cp.deps_path);
                    }
                }
            }
        }
        self.term_record = None;
    }

    /// Nothing is in progress that a snapshot does not hold.
    fn quiet_state(&self) -> bool {
        self.cur_level == 1
            && self.save_stack.is_empty()
            && self.cond_stack.is_empty()
            && self.nest.is_empty()
            && self.adjust_tail.is_none()
            && self.pre_adjust_tail.is_none()
            && self.shipped.is_empty()
            && self.align.is_none()
            && self.align_stack.is_empty()
            && self.write_open.iter().all(|o| !o)
            && self.read_open.iter().all(|o| !o)
            && self.cur_mark.iter().all(|m| m.is_none())
            && self.marks.is_empty()
            && self.page_disc.is_empty()
            && self.split_disc.is_empty()
            && self.after_token.is_none()
            && self.history_errors == 0
            && self.error_count == 0
            && self.fatal.is_none()
            && !self.stop_requested
            && !self.output_active
            && self.scanner_status == crate::input::NORMAL
    }

    fn capture_snapshot(&self) -> Option<Vec<u8>> {
        let mut input = Vec::new();
        for l in &self.input {
            input.push(match l {
                InputLevel::File(f) => Level::File {
                    name: f.name.clone(),
                    data: f.terminal.then(|| f.data.to_vec()),
                    next: f.next,
                    buf: f.buf.clone(),
                    loc: f.loc,
                    state: f.state,
                    line: f.line,
                    terminal: f.terminal,
                    source: f.source,
                },
                InputLevel::Toks { list, pos, kind, param_start, cs } => Level::Toks { list: list.to_vec(), pos: *pos, kind: *kind, param_start: *param_start, cs: *cs },
            });
        }
        let mut term = self.term_record.clone().unwrap_or_default();
        term.extend_from_slice(&self.term);
        let snap = Snapshot {
            format: self.capture_format(self.format_ident.clone()),
            input,
            param_stack: self.param_stack.iter().map(|p| p.to_vec()).collect(),
            sources: self.sources.clone(),
            log: self.log.clone(),
            term,
            file_offset: self.file_offset,
            term_offset: self.term_offset,
            open_parens: self.open_parens,
            job_name: self.job_name.clone(),
            jobname_set: self.jobname_set,
            align_state: self.align_state,
            pdf: self.pdf.clone(),
            randoms: self.randoms.clone(),
            random_seed: self.random_seed,
            page: self.page.clone(),
            cur_list: self.cur_list.clone(),
            shown_mode: self.shown_mode,
            mag_set: self.mag_set,
            last_badness: self.last_badness,
            deletions_allowed: self.deletions_allowed,
            dead_cycles: self.dead_cycles,
            insert_penalties: self.insert_penalties,
        };
        self.encode_state(MAGIC, &snap)
    }

    /// A copy of a just-restored engine, to run again with the main file's
    /// current contents (`--watch` keeps the restored engine in memory).
    pub fn resume_copy(&self, main: Rc<[u8]>) -> Engine {
        let mut e = self.clone();
        let mut files = 0;
        for l in e.input.iter_mut() {
            if let InputLevel::File(f) = l {
                files += 1;
                if files == 2 {
                    f.data = main.clone();
                }
            }
        }
        e.start_time = std::time::Instant::now();
        e
    }

    /// Restores a snapshot; `main` is the main file's current contents.
    /// Afterwards `main_control` continues where the snapshot was taken.
    pub fn restore_snapshot(&mut self, data: &[u8], main: Rc<[u8]>) -> Result<(), String> {
        let t = std::time::Instant::now();
        let (meanings, s) = crate::fmt::decode_state::<Snapshot>(data, MAGIC)?;
        let t1 = t.elapsed();
        self.install_format(s.format, meanings);
        if std::env::var_os("INSTANTEX_TIME").is_some() {
            eprintln!("decode {t1:?} install {:?}", t.elapsed());
        }
        self.fix_date_and_time();
        self.input.clear();
        for l in s.input {
            self.input.push(match l {
                Level::File { name, data, next, buf, loc, state, line, terminal, source } => InputLevel::File(Box::new(FileLevel {
                    name,
                    data: match data {
                        Some(d) => Rc::from(d),
                        None => main.clone(),
                    },
                    next,
                    buf,
                    loc,
                    state,
                    line,
                    terminal,
                    source,
                    read: None,
                    pseudo: None,
                    traced: false,
                    eof_seen: false,
                })),
                Level::Toks { list, pos, kind, param_start, cs } => InputLevel::Toks { list: Rc::from(list), pos, kind, param_start, cs },
            });
        }
        self.param_stack = s.param_stack.into_iter().map(Rc::from).collect();
        self.sources = s.sources;
        self.log = s.log;
        self.term = s.term;
        self.file_offset = s.file_offset;
        self.term_offset = s.term_offset;
        self.open_parens = s.open_parens;
        self.job_name = s.job_name;
        self.jobname_set = s.jobname_set;
        self.align_state = s.align_state;
        self.pdf = s.pdf;
        self.randoms = s.randoms;
        self.random_seed = s.random_seed;
        self.page = s.page;
        self.cur_list = s.cur_list;
        self.shown_mode = s.shown_mode;
        self.mag_set = s.mag_set;
        self.last_badness = s.last_badness;
        self.deletions_allowed = s.deletions_allowed;
        self.dead_cycles = s.dead_cycles;
        self.insert_penalties = s.insert_penalties;
        self.resumed = true;
        if std::env::var_os("INSTANTEX_TIME").is_some() {
            eprintln!("restored {:?}", t.elapsed());
        }
        Ok(())
    }
}
