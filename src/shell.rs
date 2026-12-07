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

/// The arguments after the program name, as web2c's `shell_cmd_is_allowed`
/// passes them on: words separated by white space, double quotes group (also
/// inside a word, as in `--format="other text files"`), and a single quote,
/// a missing closing quote or a closing quote not followed by white space is
/// a quotation error. Each word then reaches the program unchanged, since
/// web2c quotes every one of them for the shell.
fn split_args(rest: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut cur = String::new();
    let mut in_word = false;
    let mut chars = rest.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\'' => return None,
            '"' => {
                in_word = true;
                loop {
                    match chars.next() {
                        None | Some('\'') => return None,
                        Some('"') => break,
                        Some(q) => cur.push(q),
                    }
                }
                if chars.peek().is_some_and(|n| !n.is_ascii_whitespace()) {
                    return None;
                }
            }
            c if c.is_ascii_whitespace() => {
                if in_word {
                    words.push(std::mem::take(&mut cur));
                    in_word = false;
                }
            }
            c => {
                cur.push(c);
                in_word = true;
            }
        }
    }
    if in_word {
        words.push(cur);
    }
    Some(words)
}

pub fn run_restricted(cmd: &[u8], cwd: &Path) -> Outcome {
    let cmd = String::from_utf8_lossy(cmd);
    let cmd = cmd.trim_start_matches(|c: char| c.is_ascii_whitespace());
    // The program is the first word as written; only then is the rest parsed.
    let (prog, rest) = cmd.split_once(|c: char| c.is_ascii_whitespace()).unwrap_or((cmd, ""));
    if !ALLOWED.contains(&prog) {
        return Outcome::Disabled;
    }
    let Some(args) = split_args(rest) else { return Outcome::QuoteError };
    let mut c = std::process::Command::new(prog);
    c.args(&args).current_dir(cwd).stdin(std::process::Stdio::null());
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
        assert_eq!(split_args(r#" "a b.eps"  --outfile=x.pdf"#).unwrap(), vec!["a b.eps", "--outfile=x.pdf"]);
        assert_eq!(split_args(r#"--format="other text files" config"#).unwrap(), vec!["--format=other text files", "config"]);
        // Characters a shell would interpret reach the program as they are.
        assert_eq!(split_args("a;b $x").unwrap(), vec!["a;b", "$x"]);
        assert!(split_args("'x'").is_none());
        assert!(split_args("\"x").is_none());
        assert!(split_args("\"x\"y").is_none());
    }

    #[test]
    fn only_allowed_programs_have_their_quoting_checked() {
        let dir = std::env::temp_dir();
        // pdfTeX says "disabled" for a program that is not allowed, whatever its quoting.
        assert!(matches!(run_restricted(b"python3 -c \"print('x')\"", &dir), Outcome::Disabled));
        assert!(matches!(run_restricted(b"\"kpsewhich\" x", &dir), Outcome::Disabled));
        assert!(matches!(run_restricted(b"kpsewhich 'x'", &dir), Outcome::QuoteError));
    }
}
