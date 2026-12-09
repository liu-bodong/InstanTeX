use instantex::input::InputLevel;
use instantex::{Engine, FileFinder};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

fn usage() -> ! {
    eprintln!("usage: instantex [--ini] [--etex] [--fmt NAME | --latex] [--jobname NAME] [--watch | --serve] [--no-pdf] [--no-cache] [--quiet] [--file-line-error] FILE[.tex]");
    eprintln!("  Typesets FILE with plain TeX (loaded from plain.tex unless --ini) and writes FILE.pdf and FILE.log.");
    eprintln!("  --etex enters e-TeX extended mode with pdfTeX's primitives, as `pdftex -etex` does.");
    eprintln!("  --fmt NAME (or a first line `&NAME ...`) starts from the format NAME.fmt, made by \\dump in --ini mode.");
    eprintln!("  --latex runs LaTeX, building the pdflatex format into the cache on first use.");
    eprintln!("  --watch typesets again whenever an input file changes (and reruns for cross-references).");
    eprintln!("  --serve typesets once for each `compile` line on standard input, resuming after an edit from a copy of its state taken before it, and reports on standard output (see the README).");
    eprintln!("  --no-cache does not use or save preamble snapshots.");
    eprintln!("  --synctex writes FILE.synctex.gz for the synctex tool and PDF viewers (also -synctex=1).");
    eprintln!("  --file-line-error starts error messages with file:line: instead of !, as TeX Live's -file-line-error does.");
    std::process::exit(2);
}

#[derive(Clone)]
struct Opts {
    ini: bool,
    pdf: bool,
    quiet: bool,
    etex: bool,
    jobname: Option<String>,
    fmt: Option<String>,
    file: String,
    use_cache: bool,
    watch: bool,
    serve: bool,
    file_line_error: bool,
    synctex: bool,
}

/// What a run leaves behind for `--watch`.
struct Outcome {
    code: i32,
    /// Files the run read, and files it wrote.
    inputs: Vec<PathBuf>,
    outputs: Vec<PathBuf>,
    /// LaTeX asked for another run to get cross-references right.
    rerun: bool,
    pages: usize,
    /// `PdfResult::page_hashes` of the PDF written.
    page_hashes: Vec<u64>,
}

/// A resumable engine kept in memory between runs of `--watch`.
struct Pristine {
    key: Vec<u8>,
    deps_path: PathBuf,
    engine: Engine,
}

/// The engine's stack: TeX's own limits (`expansion depth` and the like)
/// nest Rust calls deeper than a default thread allows. Only the pages used
/// are committed.
const STACK: usize = 1 << 30;

fn main() {
    let t = std::thread::Builder::new().name("main".into()).stack_size(STACK).spawn(real_main).expect("cannot start the engine thread");
    if t.join().is_err() {
        std::process::exit(3);
    }
}

fn real_main() {
    let mut o = Opts { ini: false, pdf: true, quiet: false, etex: false, jobname: None, fmt: None, file: String::new(), use_cache: true, watch: false, serve: false, file_line_error: false, synctex: false };
    let mut file: Option<String> = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--ini" => o.ini = true,
            "--etex" => o.etex = true,
            "--fmt" => o.fmt = Some(args.next().unwrap_or_else(|| usage())),
            "--latex" => o.fmt = Some("pdflatex".into()),
            "--jobname" => o.jobname = Some(args.next().unwrap_or_else(|| usage())),
            "--no-pdf" => o.pdf = false,
            "--no-cache" => o.use_cache = false,
            "--watch" | "-w" => o.watch = true,
            "--serve" => o.serve = true,
            "--quiet" | "-q" => o.quiet = true,
            "--file-line-error" | "-file-line-error" => o.file_line_error = true,
            "--synctex" | "--synctex=1" | "-synctex=1" => o.synctex = true,
            "--synctex=0" | "-synctex=0" => o.synctex = false,
            "-h" | "--help" => usage(),
            _ if file.is_none() => file = Some(a),
            _ => usage(),
        }
    }
    let Some(mut file) = file else { usage() };
    // `&name rest`: the format comes from the first line, as in TeX (§524).
    if file.starts_with('&') {
        let end = file.find(' ').unwrap_or(file.len());
        o.fmt = Some(file[1..end].to_string());
        file = file[end..].trim_start().to_string();
        if file.is_empty() {
            usage();
        }
    }
    o.file = file;
    if o.serve {
        serve(&o);
    }
    let mut pristine = None;
    if !o.watch {
        let r = compile(&o, &mut pristine);
        std::process::exit(r.code);
    }
    watch(&o);
}

/// `--watch`: typeset, then typeset again whenever an input changes.
fn watch(o: &Opts) -> ! {
    let mut o = o.clone();
    o.quiet = true;
    let mut pristine = None;
    let stamp = |p: &PathBuf| instantex::snapshot::file_stamp(p);
    loop {
        let t = Instant::now();
        let mut runs = 0;
        let mut r = loop {
            let r = compile(&o, &mut pristine);
            runs += 1;
            if !r.rerun || runs == 3 {
                break r;
            }
        };
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        let what = if r.code == 0 { format!("{} page{}", r.pages, if r.pages == 1 { "" } else { "s" }) } else { "errors, see the log".to_string() };
        let reruns = if runs > 1 { format!(", {runs} runs") } else { String::new() };
        eprintln!("[{}] {} ({what}{reruns}) in {ms:.0} ms", clock(), o.file);
        // Watch what was read, except what the run wrote itself (the .aux file).
        r.inputs.retain(|p| !r.outputs.contains(p));
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        if let Ok(p) = std::fs::canonicalize(cwd.join(&o.file)).or_else(|_| std::fs::canonicalize(cwd.join(format!("{}.tex", o.file)))) {
            r.inputs.push(p);
        } else {
            r.inputs.push(cwd.join(&o.file));
            if !o.file.ends_with(".tex") {
                r.inputs.push(cwd.join(format!("{}.tex", o.file)));
            }
        }
        let mut seen: Vec<(PathBuf, Option<(u64, u128)>)> = r.inputs.iter().map(|p| (p.clone(), stamp(p))).collect();
        seen.sort_by(|a, b| a.0.cmp(&b.0));
        seen.dedup_by(|a, b| a.0 == b.0);
        loop {
            std::thread::sleep(std::time::Duration::from_millis(50));
            if seen.iter().any(|(p, st)| stamp(p) != *st) {
                // Let the editor finish writing.
                std::thread::sleep(std::time::Duration::from_millis(20));
                break;
            }
        }
    }
}

fn clock() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    format!("{:02}:{:02}:{:02}", secs / 3600 % 24, secs / 60 % 60, secs % 60)
}

/// One run of the engine.
fn compile(o: &Opts, pristine: &mut Option<Pristine>) -> Outcome {
    let mut run = match start(o, pristine) {
        Ok(run) => run,
        Err(outcome) => return outcome,
    };
    run.e.main_control();
    finish(o, run)
}

/// An engine about to typeset the document, and what finishing the run needs.
struct Run {
    e: Engine,
    t0: Instant,
    ini: bool,
    etex: bool,
    /// The first line, as the log's banner shows it.
    first: String,
    /// The key of the preamble snapshot the run starts from or takes (see `preamble_cache`).
    preamble_key: Option<Vec<u8>>,
}

/// Sets up an engine for a run: from a preamble snapshot, a format, or nothing.
fn start(o: &Opts, pristine: &mut Option<Pristine>) -> Result<Run, Outcome> {
    let t0 = Instant::now();
    let timing = std::env::var_os("INSTANTEX_TIME").is_some();
    let debug = std::env::var_os("INSTANTEX_DEBUG").is_some();
    let quiet = o.quiet;
    let mut ini = o.ini;
    let mut etex = o.etex;
    let file = &o.file;
    let fmt = &o.fmt;
    let fail = |msg: String| {
        eprintln!("{msg}");
        Outcome { code: 1, inputs: Vec::new(), outputs: Vec::new(), rerun: false, pages: 0, page_hashes: Vec::new() }
    };
    let mut preamble_key = None;
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let mut e = Engine::new(FileFinder::new(cwd.clone()));
    e.echo_terminal = !quiet;
    // With a format, a first line that is not a command names the file and
    // is input before \everyjob runs (§1337); plain TeX without a format
    // gets `\input plain \input FILE`.
    let direct = fmt.is_some() && !file.starts_with('\\');
    let mut resumed = false;
    let mut checkpoint = None;
    if let Some(name) = fmt {
        let fmt_path = match find_format(name, &cwd, quiet) {
            Ok(p) => p,
            Err(msg) => return Err(fail(msg)),
        };
        if timing {
            eprintln!("found format {:?}", t0.elapsed());
        }
        if direct && o.use_cache {
            match preamble_cache(&e, &fmt_path, file, o.jobname.as_deref(), pristine) {
                Some(Cached::Memory(eng, key)) => {
                    e = eng;
                    preamble_key = Some(key);
                    resumed = true;
                }
                Some(Cached::Hit(snap, main, key, deps_path)) => {
                    preamble_key = Some(key.clone());
                    if timing {
                        eprintln!("read snapshot {:?}", t0.elapsed());
                    }
                    match e.restore_snapshot(&snap, main) {
                        Ok(()) => {
                            resumed = true;
                            if o.watch || o.serve {
                                *pristine = Some(Pristine { key, deps_path, engine: e.clone() });
                            }
                        }
                        Err(msg) => {
                            if debug {
                                eprintln!("snapshot not used: {msg}");
                            }
                            e = Engine::new(FileFinder::new(cwd.clone()));
                            preamble_key = None;
                        }
                    }
                }
                Some(Cached::Miss(cp)) => {
                    preamble_key = Some(cp.key.clone());
                    checkpoint = Some(cp);
                }
                None => {}
            }
            e.echo_terminal = !quiet;
        }
        if !resumed {
            let data = std::fs::read(&fmt_path).unwrap_or_default();
            if let Err(msg) = e.load_fmt_file(&data) {
                return Err(fail(msg));
            }
            if let Some(cp) = checkpoint {
                e.checkpoint = Some(Box::new(cp));
                *e.finder.probes.borrow_mut() = Some(Vec::new());
                e.term_record = Some(Vec::new());
            }
        }
        ini = false;
        etex = e.etex;
        e.tcx_printable = true;
    } else if etex {
        instantex::etex::enter_extended_mode(&mut e);
        if !ini {
            // What the pdftex format sets from pdftexconfig.tex.
            use instantex::eqtb::{dimen, int};
            e.eq.int[int::PDF_OUTPUT] = 1;
            e.eq.int[int::PDF_MINOR_VERSION] = 5;
            e.eq.int[int::PDF_COMPRESS_LEVEL] = 9;
            e.eq.int[int::PDF_DECIMAL_DIGITS] = 3;
            e.eq.int[int::PDF_PK_RESOLUTION] = 600;
            e.eq.dimen[dimen::PDF_PAGE_HEIGHT] = 55380990; // 297 true mm
            e.eq.dimen[dimen::PDF_PAGE_WIDTH] = 39158276; // 210 true mm
            e.eq.dimen[dimen::PDF_H_ORIGIN] = 4736286; // 1 true in
            e.eq.dimen[dimen::PDF_V_ORIGIN] = 4736286;
        }
    }
    // A first line that starts with a command takes the job name from the
    // first \input, as TeX does; otherwise it is the file's name.
    let from_input = o.jobname.is_none() && file.starts_with('\\');
    if resumed {
        // The snapshot holds the job name and the input stack.
    } else if let Some(j) = &o.jobname {
        e.job_name = j.clone().into_bytes();
        e.jobname_set = true;
    } else if !from_input {
        e.job_name = instantex::files::quote_job_name(PathBuf::from(file).file_stem().map(|s| s.to_string_lossy().as_bytes().to_vec()).unwrap_or_else(|| b"texput".to_vec()));
        e.jobname_set = true;
    }
    let mut first = String::new();
    if !ini && fmt.is_none() {
        first.push_str("\\input plain ");
    }
    // A name with spaces is quoted, as TeX Live does with its command line.
    let quoted = if !file.starts_with('\\') && file.contains(' ') { format!("\"{file}\"") } else { file.clone() };
    if file.starts_with('\\') || direct {
        first.push_str(&quoted);
    } else {
        first.push_str("\\input ");
        first.push_str(&quoted);
    }
    if !resumed {
        e.push_terminal(first.as_bytes());
        if direct {
            e.start_input();
        }
    }
    if timing {
        eprintln!("start {:?}", t0.elapsed());
    }
    e.file_line_error = o.file_line_error;
    // What web2c's warnings call the program (`kpse_invocation_name`).
    e.invocation_name = if matches!(fmt.as_deref(), Some("pdflatex" | "latex")) { "pdflatex" } else { "pdftex" };
    // `-synctex=1` sets `\synctex`, as in web2c; a document (or a preamble
    // snapshot) that set it turns SyncTeX on too.
    if o.synctex {
        e.eq.int[instantex::eqtb::int::SYNCTEX] = 1;
    }
    if e.eq.int[instantex::eqtb::int::SYNCTEX] != 0 && e.synctex.is_none() {
        e.synctex = Some(Default::default());
    }
    Ok(Run { e, t0, ini, etex, first, preamble_key })
}

/// Ends a run whose `main_control` has returned: writes the PDF, SyncTeX
/// data and log.
fn finish(o: &Opts, run: Run) -> Outcome {
    let Run { mut e, t0, ini, etex, first, .. } = run;
    let timing = std::env::var_os("INSTANTEX_TIME").is_some();
    let quiet = o.quiet;
    let file = &o.file;
    let fmt = &o.fmt;
    let cwd = e.finder.cwd.clone();
    if timing {
        eprintln!("typeset {:?}", t0.elapsed());
    }
    e.final_cleanup();
    if let Some(m) = e.macro_counts.take() {
        let mut v: Vec<(u64, u32)> = m.into_iter().map(|(k, n)| (n, k)).collect();
        v.sort_unstable_by(|a, b| b.cmp(a));
        let total: u64 = v.iter().map(|x| x.0).sum();
        eprintln!("{total} macro calls");
        for (n, cs) in v.iter().take(40) {
            eprintln!("{n:8} {}", String::from_utf8_lossy(&e.cs_names.get(*cs as usize).cloned().unwrap_or_default()));
        }
    }
    if !e.jobname_set {
        e.job_name = b"texput".to_vec();
    }
    // Output files are named without the quotes of a job name with spaces.
    let stem = String::from_utf8_lossy(&e.job_name).replace('"', "");
    if e.dump_requested {
        if ini {
            if let Some(data) = e.store_fmt_file() {
                let out = cwd.join(format!("{stem}.fmt"));
                if let Err(err) = std::fs::write(&out, &data) {
                    eprintln!("cannot write {}: {err}", out.display());
                    e.fatal = Some("cannot write format".into());
                }
            }
        } else {
            e.print_nl("(\\dump is performed only by INITEX)");
        }
    }
    let pages = e.shipped.len();
    let mut pdf_bytes = 0;
    let mut page_hashes = Vec::new();
    if o.pdf && pages > 0 {
        let instantex::pdf::PdfResult { data, files, warnings, page_hashes: hashes } = render_pdf(&mut e);
        page_hashes = hashes;
        // pdfTeX lists the font files it embedded; TeX and DVI mode do not.
        let listed = if e.etex && e.eq.int[instantex::eqtb::int::PDF_OUTPUT] > 0 { files } else { Vec::new() };
        for f in listed {
            e.print_char(b'<');
            e.print(&f);
            e.print_char(b'>');
        }
        // In the log, so editors can tell that the PDF does not look as it should.
        for warning in warnings {
            if warning.starts_with("pdfTeX warning") {
                e.print_nl(&warning);
                e.print_ln();
                e.print_ln();
                continue;
            }
            e.print_nl(&format!("InstanTeX warning: {warning}."));
        }
        pdf_bytes = data.len();
        if timing {
            eprintln!("pdf {:?}", t0.elapsed());
        }
        let out = cwd.join(format!("{stem}.pdf"));
        if let Err(err) = std::fs::write(&out, &data) {
            eprintln!("cannot write {}: {err}", out.display());
        }
    }
    let synctex_path = cwd.join(format!("{stem}.synctex.gz"));
    if let Some(st) = e.synctex.take() {
        if pages > 0 {
            // Files are named as pdfTeX names them: absolute, with `./` after the
            // working directory for the files in it.
            let inputs: Vec<String> = e
                .sources
                .iter()
                .skip(1)
                .map(|p| match p.strip_prefix(&cwd) {
                    Ok(rel) => format!("{}/./{}", cwd.display(), rel.display()),
                    Err(_) => p.display().to_string(),
                })
                .collect();
            if let Err(err) = std::fs::write(&synctex_path, st.finish(&inputs)) {
                eprintln!("cannot write {}: {err}", synctex_path.display());
            }
        }
    }
    if pages == 0 {
        e.print_nl("No pages of output.");
    } else {
        e.print_nl("Output written on ");
        e.print(&format!("{stem}.pdf ({pages} page{}, {pdf_bytes} bytes).", if pages == 1 { "" } else { "s" }));
    }
    e.print_ln();
    e.flush_terminal();
    let log = cwd.join(format!("{stem}.log"));
    let mode = if etex { "entering extended mode\n" } else { "" };
    let ident = if fmt.is_some() { String::from_utf8_lossy(&e.format_ident).into_owned() } else { String::new() };
    let mut full = format!("This is InstanTeX, Version {}{ident}\n{mode}**{}\n", env!("CARGO_PKG_VERSION"), first).into_bytes();
    full.extend_from_slice(&e.log);
    let _ = std::fs::write(&log, &full);
    if !quiet {
        eprintln!("[{:.1} ms]", t0.elapsed().as_secs_f64() * 1000.0);
    }
    if timing {
        eprintln!("done {:?}", t0.elapsed());
    }
    let rerun = e.log.windows(12).any(|w| w == b"Rerun to get");
    let mut outputs: Vec<PathBuf> = e.output_files.iter().map(|(n, _)| cwd.join(String::from_utf8_lossy(n).as_ref())).collect();
    outputs.push(log);
    outputs.push(cwd.join(format!("{stem}.pdf")));
    outputs.push(synctex_path);
    let mut inputs: Vec<PathBuf> = e.sources.iter().skip(1).cloned().collect();
    if let Ok(p) = std::fs::canonicalize(cwd.join(file)).or_else(|_| std::fs::canonicalize(cwd.join(format!("{file}.tex")))) {
        inputs.push(p);
    }
    Outcome { code: if e.fatal.is_some() { 1 } else { 0 }, inputs, outputs, rerun, pages, page_hashes }
}

/// The PDF of the pages shipped so far.
fn render_pdf(e: &mut Engine) -> instantex::pdf::PdfResult {
    let pages_attr = match e.eq.toks[instantex::eqtb::toks::PDF_PAGES_ATTR].clone() {
        Some(t) => e.tokens_to_string(&t),
        None => Vec::new(),
    };
    let pk_mode = match e.eq.toks[instantex::eqtb::toks::PDF_PK_MODE].clone() {
        Some(t) => String::from_utf8_lossy(&e.tokens_to_string(&t)).trim().to_string(),
        None => String::new(),
    };
    let doc = instantex::pdf::DocInfo {
        pdf: &e.pdf,
        pages_attr,
        link_margin: e.eq.dimen[instantex::eqtb::dimen::PDF_LINK_MARGIN],
        dest_margin: e.eq.dimen[instantex::eqtb::dimen::PDF_DEST_MARGIN],
        thread_margin: e.eq.dimen[instantex::eqtb::dimen::PDF_THREAD_MARGIN],
        gen_tounicode: e.eq.int[instantex::eqtb::int::PDF_GEN_TOUNICODE] > 0,
        compress: e.eq.int[instantex::eqtb::int::PDF_COMPRESS_LEVEL] != 0 || !e.etex,
        pk_resolution: e.eq.int[instantex::eqtb::int::PDF_PK_RESOLUTION],
        pk_mode,
        invocation_name: e.invocation_name,
    };
    instantex::pdf::write_pdf(&e.shipped, &e.fonts, &e.finder, &doc)
}

/// Where formats and preamble snapshots are kept (see `files::cache_base`).
fn cache_dir() -> PathBuf {
    instantex::files::cache_base().unwrap_or_else(|| PathBuf::from(".instantex-cache"))
}

/// The `.ini` file that builds a format we know how to make on demand.
fn format_source(name: &str) -> Option<&'static str> {
    match name {
        "pdflatex" => Some("pdflatex.ini"),
        "latex" => Some("pdflatex.ini"),
        "etex" | "pdfetex" => Some("etex.ini"),
        _ => None,
    }
}

/// Finds NAME.fmt in the working directory or the cache. A known format
/// that is missing or was made by another build is (re)built into the cache.
fn find_format(name: &str, cwd: &std::path::Path, quiet: bool) -> Result<PathBuf, String> {
    let file = if name.ends_with(".fmt") { name.to_string() } else { format!("{name}.fmt") };
    let current = |p: &std::path::Path| {
        use std::io::Read;
        let mut head = vec![0u8; 256];
        let n = std::fs::File::open(p).and_then(|mut f| f.read(&mut head)).unwrap_or(0);
        instantex::fmt::is_current(&head[..n])
    };
    let local = cwd.join(&file);
    if local.is_file() && (format_source(name).is_none() || current(&local)) {
        return Ok(local);
    }
    let dir = cache_dir();
    let cached = dir.join(&file);
    if cached.is_file() && (format_source(name).is_none() || current(&cached)) {
        return Ok(cached);
    }
    let Some(ini) = format_source(name) else {
        return Err(format!("Sorry, I can't find the format `{file}'; will try `plain.fmt'."));
    };
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    if !quiet {
        eprintln!("Building the {name} format (once; it is cached in {})...", dir.display());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let stem = file.trim_end_matches(".fmt");
    let status = std::process::Command::new(exe)
        .current_dir(&dir)
        .args(["--ini", "--etex", "--quiet", "--no-pdf", "--jobname", stem, ini])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() && current(&cached) {
        Ok(cached)
    } else {
        Err(format!("could not build the {name} format; see {}", dir.join(format!("{stem}.log")).display()))
    }
}

enum Cached {
    /// A resumable engine from memory (`--watch`), and its key.
    Memory(Engine, Vec<u8>),
    /// A usable snapshot, the main file's contents, the key and the deps file.
    Hit(Vec<u8>, std::rc::Rc<[u8]>, Vec<u8>, PathBuf),
    /// Take a snapshot during this run.
    Miss(instantex::snapshot::Checkpoint),
}

/// Looks for a preamble snapshot of FILE (see `snapshot.rs`).
fn preamble_cache(e: &Engine, fmt_path: &std::path::Path, file: &str, jobname: Option<&str>, pristine: &Option<Pristine>) -> Option<Cached> {
    let path = e.finder.find(file, ".tex", "tex/")?;
    let data = std::fs::read(&path).ok()?;
    // The line holding \begin{document}, and the offset just past it.
    let mut start = 0;
    let mut line = 1;
    let end = loop {
        if start >= data.len() {
            return None;
        }
        let nl = data[start..].iter().position(|&b| b == b'\n').map_or(data.len(), |i| start + i + 1);
        let text = &data[start..nl];
        let trimmed = text.iter().position(|&b| b != b' ' && b != b'\t').map_or(&text[..0], |i| &text[i..]);
        if trimmed.starts_with(b"\\begin{document}") {
            break nl;
        }
        start = nl;
        line += 1;
    };
    let secs = instantex::engine::tex_clock_secs();
    let mut key = Vec::new();
    for part in [
        instantex::fmt::build_id().into_bytes(),
        fmt_path.to_string_lossy().as_bytes().to_vec(),
        format!("{:?}", instantex::snapshot::file_stamp(fmt_path)).into_bytes(),
        jobname.unwrap_or("").as_bytes().to_vec(),
        file.as_bytes().to_vec(),
        path.to_string_lossy().as_bytes().to_vec(),
        // the local date: LaTeX's \today is fixed in the preamble
        (secs / 86400).to_string().into_bytes(),
        data[..end].to_vec(),
    ] {
        key.extend_from_slice(&(part.len() as u64).to_le_bytes());
        key.extend_from_slice(&part);
    }
    let id = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (path.to_string_lossy(), jobname, fmt_path).hash(&mut h);
        format!("{:016x}", h.finish())
    };
    let dir = cache_dir().join("preamble");
    let snap_path = dir.join(format!("{id}.snap"));
    let deps_path = dir.join(format!("{id}.deps"));
    if let Some(p) = pristine {
        if p.key == key && p.deps_path == deps_path && instantex::snapshot::deps_match(&deps_path, &key) {
            return Some(Cached::Memory(p.engine.resume_copy(std::rc::Rc::from(data)), key));
        }
    }
    if instantex::snapshot::deps_match(&deps_path, &key) {
        if let Ok(snap) = std::fs::read(&snap_path) {
            return Some(Cached::Hit(snap, std::rc::Rc::from(data), key, deps_path));
        }
    }
    Some(Cached::Miss(instantex::snapshot::Checkpoint { line, end, key, snap_path, deps_path }))
}

/// mimalloc, counting each thread's heap (`engine::HEAP`), so a document
/// whose memory keeps growing stops with TeX's "capacity exceeded" instead
/// of filling the machine.
struct Counting;

unsafe impl std::alloc::GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: std::alloc::Layout) -> *mut u8 {
        note_heap(l.size() as isize);
        unsafe { mimalloc::MiMalloc.alloc(l) }
    }
    unsafe fn alloc_zeroed(&self, l: std::alloc::Layout) -> *mut u8 {
        note_heap(l.size() as isize);
        unsafe { mimalloc::MiMalloc.alloc_zeroed(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: std::alloc::Layout) {
        note_heap(-(l.size() as isize));
        unsafe { mimalloc::MiMalloc.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: std::alloc::Layout, new: usize) -> *mut u8 {
        note_heap(new as isize - l.size() as isize);
        unsafe { mimalloc::MiMalloc.realloc(p, l, new) }
    }
}

use instantex::engine::note_heap;

#[global_allocator]
static GLOBAL: Counting = Counting;

// ----------------------------------------------------------------------
// --serve: a long-running engine for an editor, with page checkpoints.

/// How often a run copies its state between pages (it also does after each
/// page): copying takes about 3 ms for a LaTeX paper.
const SNAP_EVERY: std::time::Duration = std::time::Duration::from_millis(20);
/// Snapshots kept: each holds about 15 MB for a LaTeX paper. Past this
/// number, the snapshot closest to its neighbours goes, so that the rest
/// stay spread over the document.
const MAX_SNAPS: usize = 16;

/// The state of a run after some pages, to resume from after an edit that
/// comes later in the document.
struct PageSnap {
    /// Pages shipped out when it was taken.
    pages: usize,
    /// Milliseconds of typesetting from the preamble to it.
    at: f64,
    engine: Engine,
    /// Files under the working directory that the run looked for, with their
    /// stamps then (None: missing), other than the files it read (see `valid`).
    looked_up: Rc<HashMap<PathBuf, Option<(u64, u128)>>>,
}

#[derive(Default)]
struct Session {
    pristine: Option<Pristine>,
    /// The preamble snapshot the page snapshots continue (`Run::preamble_key`).
    key: Option<Vec<u8>>,
    /// Page snapshots by increasing page count.
    snaps: Vec<PageSnap>,
    /// What the last complete run read from files under the working directory.
    last_read: HashMap<PathBuf, Rc<[u8]>>,
}

/// Contents of files under the working directory as they are now, read once per run.
struct Disk {
    cwd: PathBuf,
    files: HashMap<PathBuf, Option<Rc<[u8]>>>,
}

impl Disk {
    fn get(&mut self, p: &Path) -> Option<Rc<[u8]>> {
        self.files.entry(p.to_path_buf()).or_insert_with(|| std::fs::read(p).ok().map(Rc::from)).clone()
    }

    fn mine(&self, p: &Path) -> bool {
        p.starts_with(&self.cwd)
    }
}

/// The files open on the input stack, with how far each has been read.
fn open_files(e: &Engine) -> Vec<(PathBuf, Rc<[u8]>, usize)> {
    e.input
        .iter()
        .filter_map(|l| match l {
            InputLevel::File(f) if !f.terminal && f.read.is_none() && f.pseudo.is_none() => {
                Some((e.sources.get(f.source as usize)?.clone(), f.data.clone(), f.next))
            }
            _ => None,
        })
        .collect()
}

impl PageSnap {
    /// Whether everything the run had read and looked for when the snapshot
    /// was taken is as it was: the files it had read entirely are unchanged,
    /// the files it was reading are unchanged up to where it was, and the
    /// files it looked for (such as images) have the same stamps. Files
    /// outside the working directory (the TeX distribution) are taken to be
    /// unchanged, as with preamble snapshots.
    fn valid(&self, disk: &mut Disk) -> bool {
        let mut checked = std::collections::HashSet::new();
        for (path, data, next) in open_files(&self.engine) {
            if disk.mine(&path) {
                match disk.get(&path) {
                    Some(now) if now.len() >= next && now[..next] == data[..next] => {}
                    _ => return false,
                }
            }
            checked.insert(path);
        }
        // A file the run wrote over must also be as it was before: the run
        // read it (or found it missing) before writing it.
        for (path, before) in &self.engine.overwritten {
            if let Some(data) = before {
                if disk.mine(path) && disk.get(path).as_deref() != Some(&**data) {
                    return false;
                }
            }
        }
        for (path, data) in &self.engine.file_cache {
            if disk.mine(path) && checked.insert(path.clone()) && disk.get(path).as_deref() != Some(&**data) {
                return false;
            }
        }
        let missing_before = |path: &PathBuf| matches!(self.engine.overwritten.get(path), Some(None));
        self.looked_up.iter().all(|(path, stamp)| {
            checked.contains(path) && !missing_before(path) || instantex::snapshot::file_stamp(path) == *stamp
        })
    }

    /// A copy of the snapshot's engine that reads files as they are now.
    fn resume(&self, disk: &mut Disk) -> Engine {
        let mut e = self.engine.clone();
        let sources = e.sources.clone();
        for l in e.input.iter_mut() {
            if let InputLevel::File(f) = l {
                if let Some(path) = sources.get(f.source as usize).filter(|p| !f.terminal && disk.mine(p)) {
                    if let Some(now) = disk.get(path) {
                        f.data = now;
                    }
                }
            }
        }
        for (path, data) in e.file_cache.iter_mut() {
            if disk.mine(path) {
                if let Some(now) = disk.get(path) {
                    *data = now;
                }
            }
        }
        e.start_time = Instant::now();
        e
    }
}

/// Where each file the last run read first differs from what it holds now.
fn changes(last: &HashMap<PathBuf, Rc<[u8]>>, disk: &mut Disk) -> Vec<(PathBuf, usize)> {
    let mut out = Vec::new();
    for (path, old) in last {
        let now = disk.get(path).unwrap_or_else(|| Rc::from(Vec::new()));
        if now != *old {
            let at = old.iter().zip(now.iter()).position(|(a, b)| a != b).unwrap_or(old.len().min(now.len()));
            out.push((path.clone(), at));
        }
    }
    out
}

/// Whether the run has read past one of the `changes`.
fn passed(e: &Engine, changes: &[(PathBuf, usize)]) -> bool {
    let open = open_files(e);
    changes.iter().any(|(path, at)| match open.iter().find(|(p, ..)| p == path) {
        Some((_, _, next)) => next > at,
        None => e.file_cache.contains_key(path),
    })
}

/// Where the `changes` are, as SyncTeX tags them: (source id, line).
fn change_lines(e: &Engine, changes: &[(PathBuf, usize)], disk: &mut Disk) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    for (path, at) in changes {
        let Some(now) = disk.get(path) else { continue };
        let line = 1 + now[..(*at).min(now.len())].iter().filter(|&&b| b == b'\n').count() as u32;
        for (id, p) in e.sources.iter().enumerate() {
            if p == path {
                out.push((id as u32, line));
            }
        }
    }
    out
}

/// Whether a list holds material made on one of `lines` (by SyncTeX tags).
/// Only that line will do: a page's head and foot are made when the page is
/// shipped out, with the line being read then.
fn reaches(list: &[instantex::node::Node], lines: &[(u32, u32)]) -> bool {
    use instantex::node::Node;
    let hit = |src: u32| src != 0 && lines.iter().any(|&(tag, line)| src >> 20 == tag && src & 0xFFFFF == line);
    list.iter().any(|n| match n {
        Node::HList(b) | Node::VList(b) => hit(b.src) || reaches(&b.list, lines),
        Node::Glue { src, .. } | Node::Kern { src, .. } | Node::Math { src, .. } => hit(*src),
        Node::Ins { list, .. } | Node::Adjust { list, .. } => reaches(list, lines),
        Node::Disc { pre, post, .. } => reaches(pre, lines) || reaches(post, lines),
        _ => false,
    })
}

/// Whether material made on one of `lines` waits to be shipped out: on the
/// current page, in a list being built (such as the paragraph), or in a box
/// register (a float, or the first column of a two-column page).
fn unshipped_reaches(e: &Engine, lines: &[(u32, u32)]) -> bool {
    reaches(&e.page.list, lines)
        || reaches(&e.cur_list.list, lines)
        || e.nest.iter().any(|l| reaches(&l.list, lines))
        || e.eq.boxes.iter().flatten().any(|b| reaches(std::slice::from_ref(&**b), lines))
}

/// What a run read from files under the working directory: the files it
/// read and the files it is reading.
fn files_read(e: &Engine, disk: &Disk) -> HashMap<PathBuf, Rc<[u8]>> {
    let mut read: HashMap<PathBuf, Rc<[u8]>> = e.file_cache.iter().filter(|(p, _)| disk.mine(p)).map(|(p, d)| (p.clone(), d.clone())).collect();
    for (path, data, _) in open_files(e) {
        if disk.mine(&path) {
            read.insert(path, data);
        }
    }
    read
}

fn hashes_json(hashes: &[u64]) -> String {
    let items: Vec<String> = hashes.iter().map(|h| format!("\"{h:016x}\"")).collect();
    format!("[{}]", items.join(","))
}

fn emit(line: &str) {
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

/// `--serve`: typesets FILE once for each `compile` line on standard input,
/// and reports on standard output, one JSON object per line:
///
/// - `{"event":"preview","pages":N,"hashes":[...],"ms":T}`: the pages that
///   include an edit are typeset, and FILE.preview.pdf holds the pages so
///   far (with their `PdfResult::page_hashes`); the run goes on.
/// - `{"event":"done","code":C,"pages":N,"hashes":[...],"ms":T,"resumed":K}`:
///   the run ended and wrote FILE.pdf, FILE.log and the other outputs, as a
///   run without `--serve` does. K is the page it resumed after (0: the
///   preamble).
/// - `{"event":"aborted","ms":T}`: a line arrived during the run, which
///   stopped without writing its outputs. A run stops for a new line only
///   once its preview, if one is due, is out.
///
/// The engine keeps a copy of its state after each page. A run after an edit
/// resumes from the last copy taken before anything the edit changed was
/// read, so an edit near the end of a document typesets only the last pages.
fn serve(o: &Opts) -> ! {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    let mut o = o.clone();
    o.quiet = true;
    let received = Arc::new(AtomicUsize::new(0));
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    {
        let received = received.clone();
        std::thread::spawn(move || {
            for line in std::io::stdin().lines() {
                let Ok(line) = line else { break };
                received.fetch_add(1, Ordering::SeqCst);
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
    }
    let mut session = Session::default();
    let mut taken = 0;
    while let Ok(line) = rx.recv() {
        taken += 1;
        match line.trim() {
            "compile" => serve_run(&o, &mut session, &|| received.load(Ordering::SeqCst) > taken),
            "" | "abort" => {}
            other => emit(&format!("{{\"event\":\"error\",\"message\":\"unknown command: {}\"}}", other.replace(['"', '\\'], ""))),
        }
    }
    std::process::exit(0);
}

fn serve_run(o: &Opts, s: &mut Session, interrupted: &dyn Fn() -> bool) {
    let t0 = Instant::now();
    let ms = || t0.elapsed().as_secs_f64() * 1000.0;
    let mut run = match start(o, &mut s.pristine) {
        Ok(run) => run,
        Err(r) => {
            emit(&format!("{{\"event\":\"done\",\"code\":{},\"pages\":0,\"hashes\":[],\"ms\":{:.1},\"resumed\":0}}", r.code, ms()));
            return;
        }
    };
    let mut disk = Disk { cwd: run.e.finder.cwd.clone(), files: HashMap::new() };
    if run.preamble_key.is_none() || run.preamble_key != s.key {
        s.snaps.clear();
        s.key = run.preamble_key.clone();
    }
    let mut looked_up = Rc::new(HashMap::new());
    let mut resumed = 0;
    let mut base = 0.0;
    if let Some(i) = s.snaps.iter().rposition(|snap| snap.valid(&mut disk)) {
        let snap = &s.snaps[i];
        run.e = snap.resume(&mut disk);
        looked_up = snap.looked_up.clone();
        resumed = snap.pages;
        base = snap.at - ms();
        if std::env::var_os("INSTANTEX_TIME").is_some() {
            let at: Vec<String> = open_files(&snap.engine).iter().map(|(p, _, next)| format!("{}@{next}", p.display())).collect();
            eprintln!("resuming from snapshot {} of {} ({} pages, reading {})", i + 1, s.snaps.len(), snap.pages, at.join(" "));
        }
        s.snaps.truncate(i + 1);
    } else {
        s.snaps.clear();
    }
    let checkpoints = s.key.is_some();
    run.e.pausing = checkpoints.then_some(SNAP_EVERY);
    run.e.paused_pages = run.e.shipped.len();
    run.e.paused_at = Instant::now();
    if checkpoints && run.e.checkpoint.is_none() {
        *run.e.finder.probes.borrow_mut() = Some(Vec::new());
    }
    let changes = changes(&s.last_read, &mut disk);
    let mut preview_at = None;
    let mut previewed = changes.is_empty();
    let mut shipped = run.e.shipped.len();
    loop {
        run.e.main_control();
        if !run.e.paused {
            break;
        }
        run.e.paused = false;
        let pages = run.e.shipped.len();
        // The probes so far, the preamble's included (a pending preamble
        // snapshot reads the log first).
        if run.e.checkpoint.is_none() {
            let probes = run.e.finder.probes.borrow_mut().replace(Vec::new()).unwrap_or_default();
            let fresh: Vec<_> = probes.into_iter().filter(|(p, _)| disk.mine(p) && !looked_up.contains_key(p)).collect();
            if !fresh.is_empty() {
                let map = Rc::make_mut(&mut looked_up);
                for (p, _) in fresh {
                    let stamp = instantex::snapshot::file_stamp(&p);
                    map.insert(p, stamp);
                }
            }
        }
        let tc = Instant::now();
        s.snaps.push(PageSnap { pages, at: base + ms(), engine: run.e.clone(), looked_up: looked_up.clone() });
        if s.snaps.len() > MAX_SNAPS {
            let at = |i: usize| s.snaps[i].at;
            let i = (1..s.snaps.len() - 1).min_by(|&a, &b| (at(a + 1) - at(a - 1)).total_cmp(&(at(b + 1) - at(b - 1)))).unwrap_or(0);
            s.snaps.remove(i);
        }
        if std::env::var_os("INSTANTEX_TIME").is_some() {
            eprintln!("snapshot after {pages} pages at {:.1} ms, copying took {:?}", ms(), tc.elapsed());
        }
        // Preview once the pages with the edit are out: when a page with
        // material from the edited line has been shipped and none is left
        // to ship, or else (when SyncTeX tags do not tell, as when the line
        // was deleted) at the second page after reading past the edit.
        let mut preview = false;
        if !previewed && pages > shipped {
            let lines = change_lines(&run.e, &changes, &mut disk);
            let out = run.e.shipped[shipped..].iter().any(|pg| reaches(std::slice::from_ref(&pg.b), &lines));
            preview = out && !unshipped_reaches(&run.e, &lines) || preview_at.is_some_and(|at| pages >= at);
        }
        shipped = pages;
        if preview_at.is_none() && !previewed && passed(&run.e, &changes) {
            preview_at = Some(pages + 2);
        }
        if preview {
            previewed = true;
            let stem = String::from_utf8_lossy(&run.e.job_name).replace('"', "");
            let tr = Instant::now();
            let r = render_pdf(&mut run.e);
            if std::env::var_os("INSTANTEX_TIME").is_some() {
                eprintln!("preview of {pages} pages took {:?}", tr.elapsed());
            }
            let out = disk.cwd.join(format!("{stem}.preview.pdf"));
            let tmp = disk.cwd.join(format!(".{stem}.preview.pdf.tmp"));
            if std::fs::write(&tmp, &r.data).is_ok() && std::fs::rename(&tmp, &out).is_ok() {
                emit(&format!("{{\"event\":\"preview\",\"pages\":{pages},\"hashes\":{},\"ms\":{:.1}}}", hashes_json(&r.page_hashes), ms()));
            }
        }
        if previewed && interrupted() {
            emit(&format!("{{\"event\":\"aborted\",\"ms\":{:.1}}}", ms()));
            return;
        }
    }
    s.last_read = files_read(&run.e, &disk);
    let r = finish(o, run);
    emit(&format!("{{\"event\":\"done\",\"code\":{},\"pages\":{},\"hashes\":{},\"ms\":{:.1},\"resumed\":{resumed}}}", r.code, r.pages, hashes_json(&r.page_hashes), ms()));
}
