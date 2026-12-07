use instantex::{Engine, FileFinder};
use std::path::PathBuf;
use std::time::Instant;

fn usage() -> ! {
    eprintln!("usage: instantex [--ini] [--etex] [--fmt NAME | --latex] [--jobname NAME] [--watch] [--no-pdf] [--no-cache] [--quiet] [--file-line-error] FILE[.tex]");
    eprintln!("  Typesets FILE with plain TeX (loaded from plain.tex unless --ini) and writes FILE.pdf and FILE.log.");
    eprintln!("  --etex enters e-TeX extended mode with pdfTeX's primitives, as `pdftex -etex` does.");
    eprintln!("  --fmt NAME (or a first line `&NAME ...`) starts from the format NAME.fmt, made by \\dump in --ini mode.");
    eprintln!("  --latex runs LaTeX, building the pdflatex format into the cache on first use.");
    eprintln!("  --watch typesets again whenever an input file changes (and reruns for cross-references).");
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
}

/// A resumable engine kept in memory between runs of `--watch`.
struct Pristine {
    key: Vec<u8>,
    deps_path: PathBuf,
    engine: Engine,
}

fn main() {
    let mut o = Opts { ini: false, pdf: true, quiet: false, etex: false, jobname: None, fmt: None, file: String::new(), use_cache: true, watch: false, file_line_error: false, synctex: false };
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
        Outcome { code: 1, inputs: Vec::new(), outputs: Vec::new(), rerun: false, pages: 0 }
    };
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
            Err(msg) => return fail(msg),
        };
        if timing {
            eprintln!("found format {:?}", t0.elapsed());
        }
        if direct && o.use_cache {
            match preamble_cache(&e, &fmt_path, file, o.jobname.as_deref(), pristine) {
                Some(Cached::Memory(eng)) => {
                    e = eng;
                    resumed = true;
                }
                Some(Cached::Hit(snap, main, key, deps_path)) => {
                    if timing {
                        eprintln!("read snapshot {:?}", t0.elapsed());
                    }
                    match e.restore_snapshot(&snap, main) {
                        Ok(()) => {
                            resumed = true;
                            if o.watch {
                                *pristine = Some(Pristine { key, deps_path, engine: e.clone() });
                            }
                        }
                        Err(msg) => {
                            if debug {
                                eprintln!("snapshot not used: {msg}");
                            }
                            e = Engine::new(FileFinder::new(cwd.clone()));
                        }
                    }
                }
                Some(Cached::Miss(cp)) => checkpoint = Some(cp),
                None => {}
            }
            e.echo_terminal = !quiet;
        }
        if !resumed {
            let data = std::fs::read(&fmt_path).unwrap_or_default();
            if let Err(msg) = e.load_fmt_file(&data) {
                return fail(msg);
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
    if o.synctex {
        e.synctex = Some(Default::default());
    }
    e.main_control();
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
    if o.pdf && pages > 0 {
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
        let instantex::pdf::PdfResult { data, files, warnings } = instantex::pdf::write_pdf(&e.shipped, &e.fonts, &e.finder, &doc);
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
    Outcome { code: if e.fatal.is_some() { 1 } else { 0 }, inputs, outputs, rerun, pages }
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
    /// A resumable engine from memory (`--watch`).
    Memory(Engine),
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
            return Some(Cached::Memory(p.engine.resume_copy(std::rc::Rc::from(data))));
        }
    }
    if instantex::snapshot::deps_match(&deps_path, &key) {
        if let Ok(snap) = std::fs::read(&snap_path) {
            return Some(Cached::Hit(snap, std::rc::Rc::from(data), key, deps_path));
        }
    }
    Some(Cached::Miss(instantex::snapshot::Checkpoint { line, end, key, snap_path, deps_path }))
}

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;
