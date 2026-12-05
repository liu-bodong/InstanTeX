use instantex::{Engine, FileFinder};
use std::path::PathBuf;
use std::time::Instant;

fn usage() -> ! {
    eprintln!("usage: instantex [--ini] [--etex] [--jobname NAME] [--no-pdf] [--quiet] FILE[.tex]");
    eprintln!("  Typesets FILE with plain TeX (loaded from plain.tex unless --ini) and writes FILE.pdf and FILE.log.");
    eprintln!("  --etex enters e-TeX extended mode with pdfTeX's primitives, as `pdftex -etex` does.");
    std::process::exit(2);
}

fn main() {
    let mut ini = false;
    let mut pdf = true;
    let mut quiet = false;
    let mut etex = false;
    let mut jobname: Option<String> = None;
    let mut file: Option<String> = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--ini" => ini = true,
            "--etex" => etex = true,
            "--jobname" => jobname = Some(args.next().unwrap_or_else(|| usage())),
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
    if etex {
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
    let from_input = jobname.is_none() && (file.starts_with('\\') || file.starts_with('&'));
    if let Some(j) = &jobname {
        e.job_name = j.clone().into_bytes();
        e.jobname_set = true;
    } else if !from_input {
        e.job_name = PathBuf::from(&file).file_stem().map(|s| s.to_string_lossy().as_bytes().to_vec()).unwrap_or_else(|| b"texput".to_vec());
        e.jobname_set = true;
    }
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
    if !e.jobname_set {
        e.job_name = b"texput".to_vec();
    }
    let stem = String::from_utf8_lossy(&e.job_name).into_owned();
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
    let mut full = format!("This is InstanTeX, Version {}\n{mode}**{}\n", env!("CARGO_PKG_VERSION"), first).into_bytes();
    full.extend_from_slice(&e.log);
    let _ = std::fs::write(&log, &full);
    if !quiet {
        eprintln!("[{:.1} ms]", t0.elapsed().as_secs_f64() * 1000.0);
    }
    std::process::exit(if e.fatal.is_some() { 1 } else { 0 });
}
