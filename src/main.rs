use instantex::{Engine, FileFinder};
use std::path::PathBuf;
use std::time::Instant;

fn usage() -> ! {
    eprintln!("usage: instantex [--ini] [--etex] [--fmt NAME | --latex] [--jobname NAME] [--no-pdf] [--quiet] FILE[.tex]");
    eprintln!("  Typesets FILE with plain TeX (loaded from plain.tex unless --ini) and writes FILE.pdf and FILE.log.");
    eprintln!("  --etex enters e-TeX extended mode with pdfTeX's primitives, as `pdftex -etex` does.");
    eprintln!("  --fmt NAME (or a first line `&NAME ...`) starts from the format NAME.fmt, made by \\dump in --ini mode.");
    eprintln!("  --latex runs LaTeX, building the pdflatex format into the cache on first use.");
    std::process::exit(2);
}

fn main() {
    let mut ini = false;
    let mut pdf = true;
    let mut quiet = false;
    let mut etex = false;
    let mut jobname: Option<String> = None;
    let mut fmt: Option<String> = None;
    let mut file: Option<String> = None;
    let mut use_cache = true;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--ini" => ini = true,
            "--etex" => etex = true,
            "--fmt" => fmt = Some(args.next().unwrap_or_else(|| usage())),
            "--latex" => fmt = Some("pdflatex".into()),
            "--jobname" => jobname = Some(args.next().unwrap_or_else(|| usage())),
            "--no-pdf" => pdf = false,
            "--no-cache" => use_cache = false,
            "--quiet" | "-q" => quiet = true,
            "-h" | "--help" => usage(),
            _ if file.is_none() => file = Some(a),
            _ => usage(),
        }
    }
    let Some(mut file) = file else { usage() };
    // `&name rest`: the format comes from the first line, as in TeX (§524).
    if file.starts_with('&') {
        let end = file.find(' ').unwrap_or(file.len());
        fmt = Some(file[1..end].to_string());
        file = file[end..].trim_start().to_string();
        if file.is_empty() {
            usage();
        }
    }
    let t0 = Instant::now();
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let finder = FileFinder::new(cwd.clone());
    let mut e = Engine::new(finder);
    e.echo_terminal = !quiet;
    // With a format, a first line that is not a command names the file and
    // is input before \everyjob runs (§1337); plain TeX without a format
    // gets `\input plain \input FILE`.
    let direct = fmt.is_some() && !file.starts_with('\\');
    let mut resumed = false;
    let mut checkpoint = None;
    if let Some(name) = &fmt {
        let fmt_path = match find_format(name, &cwd, quiet) {
            Ok(p) => p,
            Err(msg) => {
                eprintln!("{msg}");
                std::process::exit(1);
            }
        };
        if std::env::var_os("INSTANTEX_TIME").is_some() {
            eprintln!("found format {:?}", t0.elapsed());
        }
        if direct && use_cache {
            match preamble_cache(&e, &fmt_path, &file, jobname.as_deref()) {
                Some(Cached::Hit(snap, main)) => match {
                    if std::env::var_os("INSTANTEX_TIME").is_some() {
                        eprintln!("read snapshot {:?}", t0.elapsed());
                    }
                    e.restore_snapshot(&snap, main)
                } {
                    Ok(()) => resumed = true,
                    Err(msg) => {
                        if std::env::var_os("INSTANTEX_DEBUG").is_some() {
                            eprintln!("snapshot not used: {msg}");
                        }
                        e = Engine::new(FileFinder::new(cwd.clone()));
                    }
                },
                Some(Cached::Miss(cp)) => checkpoint = Some(cp),
                None => {}
            }
            e.echo_terminal = !quiet;
        }
        if !resumed {
            let data = std::fs::read(&fmt_path).unwrap_or_default();
            if let Err(msg) = e.load_fmt_file(&data) {
                eprintln!("{msg}");
                std::process::exit(1);
            }
            if let Some(cp) = checkpoint {
                e.checkpoint = Some(Box::new(cp));
                *e.finder.probes.borrow_mut() = Some(Vec::new());
                e.term_record = Some(Vec::new());
            }
        }
        ini = false;
        etex = e.etex;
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
    let from_input = jobname.is_none() && file.starts_with('\\');
    if resumed {
        // The snapshot holds the job name and the input stack.
    } else if let Some(j) = &jobname {
        e.job_name = j.clone().into_bytes();
        e.jobname_set = true;
    } else if !from_input {
        e.job_name = PathBuf::from(&file).file_stem().map(|s| s.to_string_lossy().as_bytes().to_vec()).unwrap_or_else(|| b"texput".to_vec());
        e.jobname_set = true;
    }
    let mut first = String::new();
    if !ini && fmt.is_none() {
        first.push_str("\\input plain ");
    }
    if file.starts_with('\\') || direct {
        first.push_str(&file);
    } else {
        first.push_str("\\input ");
        first.push_str(&file);
    }
    if !resumed {
        e.push_terminal(first.as_bytes());
        if direct {
            e.start_input();
        }
    }
    let timing = std::env::var_os("INSTANTEX_TIME").is_some();
    if timing {
        eprintln!("start {:?}", t0.elapsed());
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
    let stem = String::from_utf8_lossy(&e.job_name).into_owned();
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
    if pdf && pages > 0 {
        let pages_attr = match e.eq.toks[instantex::eqtb::toks::PDF_PAGES_ATTR].clone() {
            Some(t) => e.tokens_to_string(&t),
            None => Vec::new(),
        };
        let doc = instantex::pdf::DocInfo {
            pdf: &e.pdf,
            pages_attr,
            link_margin: e.eq.dimen[instantex::eqtb::dimen::PDF_LINK_MARGIN],
            dest_margin: e.eq.dimen[instantex::eqtb::dimen::PDF_DEST_MARGIN],
            compress: e.eq.int[instantex::eqtb::int::PDF_COMPRESS_LEVEL] != 0 || !e.etex,
        };
        let data = instantex::pdf::write_pdf(&e.shipped, &e.fonts, &e.finder, &doc);
        pdf_bytes = data.len();
        if timing {
            eprintln!("pdf {:?}", t0.elapsed());
        }
        let out = cwd.join(format!("{stem}.pdf"));
        if let Err(err) = std::fs::write(&out, &data) {
            eprintln!("cannot write {}: {err}", out.display());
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
    let first_line = first.clone();
    let mut full = format!("This is InstanTeX, Version {}{ident}\n{mode}**{}\n", env!("CARGO_PKG_VERSION"), first_line).into_bytes();
    full.extend_from_slice(&e.log);
    let _ = std::fs::write(&log, &full);
    if !quiet {
        eprintln!("[{:.1} ms]", t0.elapsed().as_secs_f64() * 1000.0);
    }
    if timing {
        eprintln!("done {:?}", t0.elapsed());
    }
    std::process::exit(if e.fatal.is_some() { 1 } else { 0 });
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
    /// A usable snapshot, and the main file's contents.
    Hit(Vec<u8>, std::rc::Rc<[u8]>),
    /// Take a snapshot during this run.
    Miss(instantex::snapshot::Checkpoint),
}

/// Looks for a preamble snapshot of FILE (see `snapshot.rs`).
fn preamble_cache(e: &Engine, fmt_path: &std::path::Path, file: &str, jobname: Option<&str>) -> Option<Cached> {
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
    let secs = std::env::var("SOURCE_DATE_EPOCH")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or_else(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0));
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
    if instantex::snapshot::deps_match(&deps_path, &key) {
        if let Ok(snap) = std::fs::read(&snap_path) {
            return Some(Cached::Hit(snap, std::rc::Rc::from(data)));
        }
    }
    Some(Cached::Miss(instantex::snapshot::Checkpoint { line, end, key, snap_path, deps_path }))
}

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;
