//! Format files: TeX's `store_fmt_file` and `load_fmt_file` (§1299–§1329).
//!
//! A format holds everything `\dump` preserves in TeX: the table of
//! equivalents (with macros, registers, boxes and codes), the hash table,
//! the fonts and the hyphenation tables.
//!
//! Layout: a magic number and the build id (formats are tied to the build
//! that wrote them), then the meanings of all control sequences in a compact
//! hand-rolled encoding (macros dominate the file, and shared macros stay
//! shared, as `\let` makes them), then everything else as bincode. Nothing
//! is compressed: loading has to be as fast as reading the file.

use crate::engine::{Engine, Interaction};
use crate::eqtb::Eqtb;
use crate::hyph::Hyphenator;
use crate::tfm::Font;
use crate::token::{Macro, Meaning, Token};
use std::rc::Rc;

const MAGIC: &[u8; 8] = b"ITEXFMT\x02";

#[derive(serde::Serialize, serde::Deserialize)]
struct Format {
    /// The build that wrote it; formats are not portable across versions.
    build: String,
    format_ident: Vec<u8>,
    etex: bool,
    interaction: u8,
    eq: Eqtb,
    #[serde(with = "crate::rawvec::names")]
    cs_names: Vec<Vec<u8>>,
    cs_map: Vec<(Vec<u8>, u32)>,
    fonts: Vec<Font>,
    font_paths: Vec<Option<std::path::PathBuf>>,
    font_id_cs: Vec<u32>,
    hyph: Hyphenator,
    frozen_primitive: u32,
    prim_copies: Vec<(Vec<u8>, u32)>,
    par_cs: u32,
    write_cs: u32,
}

/// Identifies this build, so that a stale format is rebuilt rather than misread.
pub fn build_id() -> String {
    format!("{}-{}", env!("CARGO_PKG_VERSION"), env!("INSTANTEX_BUILD"))
}

/// Whether a format file was written by this build.
pub fn is_current(data: &[u8]) -> bool {
    let mut r = Reader { d: data, p: 0 };
    r.bytes(MAGIC.len()) == Some(MAGIC.as_slice()) && r.u32().and_then(|n| r.bytes(n as usize)) == Some(build_id().as_bytes())
}

struct Reader<'a> {
    d: &'a [u8],
    p: usize,
}

impl<'a> Reader<'a> {
    #[inline]
    fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let b = self.d.get(self.p..self.p.checked_add(n)?)?;
        self.p += n;
        Some(b)
    }
    #[inline]
    fn u8(&mut self) -> Option<u8> {
        let b = *self.d.get(self.p)?;
        self.p += 1;
        Some(b)
    }
    #[inline]
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.bytes(4)?.try_into().ok()?))
    }
}

// Token encoding: one word each; a control sequence is 0x8000_0000 | id,
// a character (cat << 24) | code. Character codes are below 256 in an 8-bit
// engine, so they always fit.
const CS_FLAG: u32 = 0x8000_0000;

fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn put_token(out: &mut Vec<u8>, t: Token) -> Option<()> {
    match t {
        Token::Cs(p) if p < CS_FLAG => put_u32(out, CS_FLAG | p),
        Token::Char(c, ch) if ch < 1 << 24 && c < 128 => put_u32(out, (c as u32) << 24 | ch),
        _ => return None,
    }
    Some(())
}

#[inline]
fn token_of(w: u32) -> Token {
    if w & CS_FLAG != 0 {
        Token::Cs(w & !CS_FLAG)
    } else {
        Token::Char((w >> 24) as u8, w & 0x00ff_ffff)
    }
}

/// Meanings: 0 undefined; 1 cmd, chr; 2 a new macro (flags, body start,
/// length, tokens); 3 the n-th macro already written.
fn encode_meanings(meanings: &[Meaning], out: &mut Vec<u8>) -> Option<()> {
    let mut seen: crate::fxhash::FxHashMap<*const Macro, u32> = Default::default();
    put_u32(out, meanings.len() as u32);
    for m in meanings {
        match m {
            Meaning::Undefined => out.push(0),
            Meaning::Cmd(c, ch) => {
                out.push(1);
                out.push(*c);
                put_u32(out, *ch);
            }
            Meaning::Macro(rc) => {
                if let Some(&k) = seen.get(&Rc::as_ptr(rc)) {
                    out.push(3);
                    put_u32(out, k);
                    continue;
                }
                let k = seen.len() as u32;
                seen.insert(Rc::as_ptr(rc), k);
                out.push(2);
                out.push(rc.long as u8 | (rc.outer as u8) << 1 | (rc.protected as u8) << 2);
                put_u32(out, rc.body as u32);
                put_u32(out, rc.toks.len() as u32);
                for &t in rc.toks.iter() {
                    put_token(out, t)?;
                }
            }
        }
    }
    Some(())
}

fn decode_meanings(r: &mut Reader) -> Option<Vec<Meaning>> {
    let n = r.u32()? as usize;
    let mut v = Vec::with_capacity(n);
    let mut macros: Vec<Rc<Macro>> = Vec::new();
    for _ in 0..n {
        v.push(match r.u8()? {
            0 => Meaning::Undefined,
            1 => {
                let c = r.u8()?;
                Meaning::Cmd(c, r.u32()?)
            }
            2 => {
                let flags = r.u8()?;
                let body = r.u32()? as usize;
                let len = r.u32()? as usize;
                let raw = r.bytes(len.checked_mul(4)?)?;
                let toks: Rc<[Token]> = raw.chunks_exact(4).map(|b| token_of(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))).collect();
                let m = Rc::new(Macro { long: flags & 1 != 0, outer: flags & 2 != 0, protected: flags & 4 != 0, toks, body });
                macros.push(m.clone());
                Meaning::Macro(m)
            }
            3 => Meaning::Macro(macros.get(r.u32()? as usize)?.clone()),
            _ => return None,
        });
    }
    Some(v)
}

impl Engine {
    /// TeX's `store_fmt_file`: called after `final_cleanup` when the job ended
    /// with `\dump`. Returns the bytes of the format file.
    pub fn store_fmt_file(&mut self) -> Option<Vec<u8>> {
        // §1304: if dumping is not allowed, abort
        if self.cur_level > 1 {
            self.print_err("You can't dump inside a group");
            self.help = vec!["`{...\\dump}' is a no-no.".to_string()];
            self.error();
            self.fatal = Some("dump inside a group".into());
            return None;
        }
        // §1328: create the format_ident, open the format file, and inform the user
        let mut ident = b" (preloaded format=".to_vec();
        ident.extend_from_slice(&self.job_name);
        ident.extend_from_slice(
            format!(
                " {}.{}.{})",
                self.eq.int[crate::eqtb::int::YEAR],
                self.eq.int[crate::eqtb::int::MONTH],
                self.eq.int[crate::eqtb::int::DAY]
            )
            .as_bytes(),
        );
        self.format_ident = ident.clone();
        self.print_nl("Beginning to dump on file ");
        let name = String::from_utf8_lossy(&self.job_name).into_owned();
        self.print(&format!("{name}.fmt"));
        self.print_nl("");
        self.slow_print(&ident);
        // §1318: statistics for the table of equivalents
        self.print_ln();
        // Font identifiers live in the hash under private names; TeX keeps them
        // outside it (`font_id_base`), so they are not counted.
        let multiletter = self.cs_map.keys().filter(|k| k.first() != Some(&1)).count();
        self.print_int(multiletter as i64);
        self.print(" multiletter control sequences");
        // §1320: the font information
        let mut words = 0usize;
        for k in 0..self.fonts.len() {
            self.print_nl("\\font");
            let id = self.font_id_text(k);
            self.print_esc_bytes(&id);
            self.print_char(b'=');
            let f = &self.fonts[k];
            let (fname, size, dsize) = (f.name.clone(), f.size, f.dsize);
            words += f.info.len() + f.width.len() + f.height.len() + f.depth.len() + f.italic.len() + f.lig_kern.len() + f.kern.len() + f.exten.len() + f.params.len();
            self.slow_print(&fname);
            if size != dsize {
                self.print(" at ");
                self.print_scaled(size);
                self.print("pt");
            }
        }
        self.print_ln();
        self.print_int(words as i64);
        self.print(" words of font info for ");
        self.print_int(self.fonts.len() as i64 - 1);
        self.print(" preloaded font");
        if self.fonts.len() != 2 {
            self.print_char(b's');
        }
        // §1324: the hyphenation tables
        let n = self.hyph.data.exceptions.len();
        self.print_ln();
        self.print_int(n as i64);
        self.print(" hyphenation exception");
        if n != 1 {
            self.print_char(b's');
        }
        let mut langs: Vec<u8> = self.hyph.data.patterns.keys().copied().collect();
        langs.sort_unstable_by(|a, b| b.cmp(a));
        if !langs.is_empty() {
            self.print_nl("Hyphenation patterns for ");
            self.print_int(langs.len() as i64);
            self.print(" language");
            if langs.len() != 1 {
                self.print_char(b's');
            }
            for l in langs {
                self.print_nl("  language ");
                self.print_int(l as i64);
            }
        }
        let fmt = Format {
            build: build_id(),
            format_ident: ident,
            etex: self.etex,
            interaction: match self.interaction {
                Interaction::Batch => 0,
                Interaction::NonStop => 1,
                Interaction::Scroll => 2,
                Interaction::ErrorStop => 3,
            },
            eq: self.eq.clone(),
            cs_names: self.cs_names.clone(),
            cs_map: self.cs_map.iter().map(|(k, v)| (k.clone(), *v)).collect(),
            fonts: self.fonts.clone(),
            font_paths: self.font_paths.clone(),
            font_id_cs: self.font_id_cs.iter().copied().collect(),
            hyph: self.hyph.clone(),
            frozen_primitive: self.frozen_primitive,
            prim_copies: self.prim_copies.iter().map(|(k, v)| (k.clone(), *v)).collect(),
            par_cs: self.par_cs,
            write_cs: self.write_cs,
        };
        let mut out = MAGIC.to_vec();
        let b = build_id();
        put_u32(&mut out, b.len() as u32);
        out.extend_from_slice(b.as_bytes());
        encode_meanings(&self.eq.meaning, &mut out)?;
        bincode::serialize_into(&mut out, &fmt).ok()?;
        Some(out)
    }

    /// TeX's `load_fmt_file`. On failure, returns a message for the terminal.
    pub fn load_fmt_file(&mut self, data: &[u8]) -> Result<(), String> {
        const BAD: &str = "(Fatal format file error; I'm stymied)";
        if !data.starts_with(MAGIC) {
            return Err(BAD.into());
        }
        if !is_current(data) {
            return Err("---! The format file was written by a different version of InstanTeX".into());
        }
        let t = std::time::Instant::now();
        let mut r = Reader { d: data, p: MAGIC.len() + 4 + build_id().len() };
        let meanings = decode_meanings(&mut r).ok_or(BAD)?;
        let fmt: Format = bincode::deserialize(&data[r.p..]).map_err(|_| BAD.to_string())?;
        if std::env::var_os("INSTANTEX_TIME").is_some() {
            eprintln!("decode {:?}", t.elapsed());
        }
        if fmt.etex && !self.etex {
            crate::etex::enter_extended_mode(self);
        }
        self.eq = fmt.eq;
        self.eq.meaning = meanings;
        self.cs_names = fmt.cs_names;
        self.cs_map = fmt.cs_map.into_iter().collect();
        self.fonts = fmt.fonts;
        self.font_paths = fmt.font_paths;
        self.font_id_cs = fmt.font_id_cs.into_iter().collect();
        self.hyph = fmt.hyph;
        self.frozen_primitive = fmt.frozen_primitive;
        self.prim_copies = fmt.prim_copies.into_iter().collect();
        self.par_cs = fmt.par_cs;
        self.write_cs = fmt.write_cs;
        self.format_ident = fmt.format_ident;
        self.interaction = match fmt.interaction {
            0 => Interaction::Batch,
            1 => Interaction::NonStop,
            2 => Interaction::Scroll,
            _ => Interaction::ErrorStop,
        };
        self.ini_version = false;
        if std::env::var_os("INSTANTEX_TIME").is_some() {
            eprintln!("install {:?}", t.elapsed());
        }
        self.fix_date_and_time();
        Ok(())
    }
}
