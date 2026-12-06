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
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--ini" => ini = true,
            "--etex" => etex = true,
            "--fmt" => fmt = Some(args.next().unwrap_or_else(|| usage())),
            "--latex" => fmt = Some("pdflatex".into()),
            "--jobname" => jobname = Some(args.next().unwrap_or_else(|| usage())),
            "--no-pdf" => pdf = false,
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
    if let Some(name) = &fmt {
        let data = match find_format(name, &cwd, quiet) {
            Ok(d) => d,
            Err(msg) => {
                eprintln!("{msg}");
                std::process::exit(1);
            }
        };
        if let Err(msg) = e.load_fmt_file(&data) {
            eprintln!("{msg}");
            std::process::exit(1);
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
    if let Some(j) = &jobname {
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
    // With a format, a first line that is not a command names the file and
    // is input before \everyjob runs (§1337); plain TeX without a format
    // gets `\input plain \input FILE`.
    let direct = fmt.is_some() && !file.starts_with('\\');
    if file.starts_with('\\') || direct {
        first.push_str(&file);
    } else {
        first.push_str("\\input ");
        first.push_str(&file);
    }
    e.push_terminal(first.as_bytes());
    if direct {
        e.start_input();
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
    std::process::exit(if e.fatal.is_some() { 1 } else { 0 });
}

/// Where formats built on demand are kept: `$INSTANTEX_CACHE`, else
/// `$XDG_CACHE_HOME/instantex`, else `~/.cache/instantex`.
fn cache_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("INSTANTEX_CACHE") {
        return PathBuf::from(d);
    }
    if let Some(d) = std::env::var_os("XDG_CACHE_HOME") {
        return PathBuf::from(d).join("instantex");
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    home.join(".cache").join("instantex")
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

/// Reads NAME.fmt from the working directory or the cache. A known format
/// that is missing or was made by another build is (re)built into the cache.
fn find_format(name: &str, cwd: &std::path::Path, quiet: bool) -> Result<Vec<u8>, String> {
    let file = if name.ends_with(".fmt") { name.to_string() } else { format!("{name}.fmt") };
    let local = cwd.join(&file);
    if let Ok(d) = std::fs::read(&local) {
        if instantex::fmt::is_current(&d) || format_source(name).is_none() {
            return Ok(d);
        }
    }
    let dir = cache_dir();
    let cached = dir.join(&file);
    if let Ok(d) = std::fs::read(&cached) {
        if instantex::fmt::is_current(&d) || format_source(name).is_none() {
            return Ok(d);
        }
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
    match std::fs::read(&cached) {
        Ok(d) if status.success() => Ok(d),
        _ => Err(format!("could not build the {name} format; see {}", dir.join(format!("{stem}.log")).display())),
    }
}

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;
