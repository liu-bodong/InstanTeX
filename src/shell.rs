//! `\write18` in web2c's restricted mode (`shell_escape = p`), which is how
//! pdflatex runs by default: only the commands in TeX Live's
//! `shell_escape_commands` may run, and they run without a shell.

use std::path::Path;

pub enum Outcome {
    /// The command line could not be split into words (web2c returns -1).
    QuoteError,
    /// The program is not one of the allowed ones (web2c returns 0).
    Disabled,
    /// The program ran (web2c returns 2).
    Ran,
}

/// TeX Live's `shell_escape_commands`.
const ALLOWED: &[&str] = &[
    "bibtex",
    "bibtex8",
    "extractbb",
    "gregorio",
    "kpsewhich",
    "makeindex",
    "memoize-extract.pl",
    "memoize-extract.py",
    "repstopdf",
    "r-mpost",
    "texosquery-jre8",
];

/// Splits a command line as web2c's `shell_cmd_is_allowed` does: words are
/// separated by spaces, double quotes group, and single quotes are refused.
fn split(cmd: &str) -> Option<Vec<String>> {
    if cmd.contains('\'') {
        return None;
    }
    let mut words = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut any = false;
    for c in cmd.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            ' ' | '\t' if !quoted => {
                if any {
                    words.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            _ => {
                cur.push(c);
                any = true;
            }
        }
    }
    if quoted {
        return None;
    }
    if any {
        words.push(cur);
    }
    Some(words)
}

pub fn run_restricted(cmd: &[u8], cwd: &Path) -> Outcome {
    let cmd = String::from_utf8_lossy(cmd);
    let Some(words) = split(&cmd) else { return Outcome::QuoteError };
    let Some(prog) = words.first() else { return Outcome::Disabled };
    // Anything a shell would interpret could not be passed on safely.
    if !ALLOWED.contains(&prog.as_str()) || words.iter().any(|w| w.contains(['`', '$', ';', '|', '&', '<', '>'])) {
        return Outcome::Disabled;
    }
    let mut c = std::process::Command::new(prog);
    c.args(&words[1..]).current_dir(cwd).stdin(std::process::Stdio::null());
    if std::env::var_os("TEXMF_OUTPUT_DIRECTORY").is_none() {
        c.env("openout_any", "p");
    }
    let _ = c.status();
    Outcome::Ran
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_like_web2c() {
        assert_eq!(split(r#"repstopdf "a b.eps" --outfile=x.pdf"#).unwrap(), vec!["repstopdf", "a b.eps", "--outfile=x.pdf"]);
        assert!(split("kpsewhich 'x'").is_none());
        assert!(split("kpsewhich \"x").is_none());
    }
}
