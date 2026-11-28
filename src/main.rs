use instantex::{Engine, FileFinder};
use std::path::PathBuf;
use std::time::Instant;

fn usage() -> ! {
    eprintln!("usage: instantex [--ini] [--no-pdf] [--quiet] FILE[.tex]");
    eprintln!("  Typesets FILE with plain TeX (loaded from plain.tex unless --ini) and writes FILE.pdf and FILE.log.");
    std::process::exit(2);
}

fn main() {
    let mut ini = false;
    let mut pdf = true;
    let mut quiet = false;
    let mut file: Option<String> = None;
    for a in std::env::args().skip(1) {
        match a.as_str() {
            "--ini" => ini = true,
            "--no-pdf" => pdf = false,
            "--quiet" | "-q" => quiet = true,
            "-h" | "--help" => usage(),
            _ if file.is_none() => file = Some(a),
            _ => usage(),
        }
    }
    let Some(file) = file else { usage() };
    let t0 = Instant::now();
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let finder = FileFinder::new(cwd.clone());
    let mut e = Engine::new(finder);
    e.echo_terminal = !quiet;
    let stem = PathBuf::from(&file).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "texput".into());
    e.job_name = stem.clone().into_bytes();
    e.jobname_set = true;
    let mut first = String::new();
    if !ini {
        first.push_str("\\input plain ");
    }
    if file.starts_with('\\') || file.starts_with('&') {
        first.push_str(&file);
    } else {
        first.push_str("\\input ");
        first.push_str(&file);
    }
    e.push_terminal(first.as_bytes());
    e.main_control();
    e.final_cleanup();
    let pages = e.shipped.len();
    let mut pdf_bytes = 0;
    if pdf && pages > 0 {
        let data = instantex::pdf::write_pdf(&e.shipped, &e.fonts, &e.finder, true);
        pdf_bytes = data.len();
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
    let mut full = format!("This is InstanTeX, Version {}\n**{}\n", env!("CARGO_PKG_VERSION"), first).into_bytes();
    full.extend_from_slice(&e.log);
    let _ = std::fs::write(&log, &full);
    if !quiet {
        eprintln!("[{:.1} ms]", t0.elapsed().as_secs_f64() * 1000.0);
    }
    std::process::exit(if e.fatal.is_some() { 1 } else { 0 });
}
