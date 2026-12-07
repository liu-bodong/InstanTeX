//! PDF back end: walks shipped boxes the way `hlist_out`/`vlist_out` do
//! (tex.web §619–§637) and writes text, rules and embedded Type 1 fonts.

use crate::t1subset::CharSet;
use crate::arith::{Scaled, NULL_FLAG};
use crate::files::FileFinder;
use crate::node::*;
use crate::page::ShippedPage;
use crate::tfm::Font;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::Write as IoWrite;
use std::path::{Path, PathBuf};
use std::rc::Rc;

const SP_PER_BP: f64 = 65536.0 * 72.27 / 72.0;
pub const ONE_INCH: Scaled = 4736287;
/// pdfTeX's default page size when \pdfpagewidth/\pdfpageheight are zero: A4.
pub const A4_W: Scaled = 39158276; // 595.276bp
pub const A4_H: Scaled = 55380990; // 841.89bp

fn bp(s: Scaled) -> f64 {
    s as f64 / SP_PER_BP
}

const ONE_BP: Scaled = 65782;
const ONE_HUNDRED_BP: Scaled = 6578176;
const TEN_POW: [i64; 10] = [1, 10, 100, 1000, 10_000, 100_000, 1_000_000, 10_000_000, 100_000_000, 1_000_000_000];

/// pdfTeX's `divide_scaled`: `s/m` times `10^dd`, rounded, and `scaled_out`,
/// the multiple of `m/10^dd` that stands for.
fn divide_scaled_out(s: Scaled, m: Scaled, dd: i32) -> (i32, Scaled) {
    let neg = (s < 0) != (m < 0);
    let (sa, ma) = (s.unsigned_abs() as i64, m.unsigned_abs() as i64);
    if ma == 0 {
        return (0, 0);
    }
    let (mut q, mut r) = (sa / ma, sa % ma);
    for _ in 0..dd {
        q = 10 * q + (10 * r) / ma;
        r = (10 * r) % ma;
    }
    if 2 * r >= ma {
        q += 1;
        r -= ma;
    }
    let out = (sa - r / TEN_POW[dd as usize]) as Scaled;
    if neg {
        (-(q as i32), -out)
    } else {
        (q as i32, out)
    }
}

/// pdfTeX's `pdf_print_real`: `m/10^d` without trailing zeros.
fn print_real(out: &mut String, m: i64, d: u32) {
    let mut m = m;
    if m < 0 {
        out.push('-');
        m = -m;
    }
    let p = TEN_POW[d as usize];
    let _ = write!(out, "{}", m / p);
    let f = m % p;
    if f > 0 {
        let mut digits = format!("{:0width$}", f, width = d as usize);
        while digits.ends_with('0') {
            digits.pop();
        }
        out.push('.');
        out.push_str(&digits);
    }
}

/// Writes `x` with at most three decimals, without trailing zeros.
fn num(out: &mut String, x: f64) {
    let mut m = (x * 1000.0).round() as i64;
    if m < 0 {
        out.push('-');
        m = -m;
    }
    let (int, mut frac) = (m / 1000, m % 1000);
    let _ = write!(out, "{int}");
    if frac != 0 {
        out.push('.');
        let mut digits = 3;
        while frac % 10 == 0 {
            frac /= 10;
            digits -= 1;
        }
        let _ = write!(out, "{:0width$}", frac, width = digits);
    }
}

fn format_zoom(zoom: Option<i32>) -> String {
    match zoom {
        Some(z) if z > 0 => {
            let mut s = String::new();
            num(&mut s, z as f64 / 1000.0);
            s
        }
        _ => "null".into(),
    }
}

pub struct MapEntry {
    pub ps_name: String,
    pub pfb: Option<String>,
    /// The `.enc` file that re-encodes the font, if any.
    pub enc: Option<String>,
    /// `SlantFont` and `ExtendFont`.
    pub slant: f64,
    pub extend: f64,
}

/// Where pdfTeX's font map is.
pub fn map_file_path(finder: &FileFinder) -> Option<PathBuf> {
    finder.find("pdftex.map", "", "fonts/map").or_else(|| {
        let p = PathBuf::from("/var/lib/texmf/fonts/map/pdftex/updmap/pdftex.map");
        p.is_file().then_some(p)
    })
}

/// The words of a map line; a `"..."` group is one word, without the quotes.
fn map_words(line: &str) -> Vec<(bool, String)> {
    let mut out = Vec::new();
    let mut rest = line;
    loop {
        rest = rest.trim_start();
        if rest.is_empty() {
            break;
        }
        if let Some(r) = rest.strip_prefix('"') {
            let end = r.find('"').unwrap_or(r.len());
            out.push((true, r[..end].to_string()));
            rest = r.get(end + 1..).unwrap_or("");
        } else {
            let end = rest.find(|c: char| c.is_whitespace() || c == '"').unwrap_or(rest.len());
            out.push((false, rest[..end].to_string()));
            rest = &rest[end..];
        }
    }
    out
}

/// pdftex.map, indexed by TFM name; lines are read and parsed when looked
/// up. The file is large (tens of thousands of lines, megabytes) and a
/// document uses a few of them, so the index is kept in the cache directory:
/// a fresh run then reads a few lines of the map instead of all of it.
pub struct FontMap {
    path: PathBuf,
    /// The map's text, when this process has read it (to build the index).
    text: Option<Vec<u8>>,
    /// Each line's (name hash, start), sorted: the first entry of a hash is
    /// the first line of its name (checked when looked up; names whose hashes
    /// collide are found by a scan).
    index: Vec<(u64, u32)>,
}

fn name_hash(s: &[u8]) -> u64 {
    // FNV-1a: fast for the many short names of the map.
    s.iter().fold(0xcbf29ce484222325u64, |h, &b| (h ^ b as u64).wrapping_mul(0x100000001b3))
}

/// The positions just after each `\n` in `text`, and 0.
fn line_starts(text: &[u8], mut f: impl FnMut(usize)) {
    f(0);
    let mut k = 0;
    while let Some(i) = text[k..].iter().position(|&c| c == b'\n') {
        k += i + 1;
        f(k);
    }
}

/// The TFM name of the map line that `b` starts with, if it is not blank or a comment.
fn line_name(b: &[u8]) -> Option<&[u8]> {
    let i = b.iter().position(|&c| !matches!(c, b' ' | b'\t' | b'\r'))?;
    if matches!(b[i], b'%' | b'#' | b'\n') {
        return None;
    }
    let j = b[i..].iter().position(|&c| matches!(c, b' ' | b'\t' | b'\r' | b'\n' | b'"')).map_or(b.len(), |k| i + k);
    Some(&b[i..j])
}

const MAP_INDEX_MAGIC: &[u8; 8] = b"ITXMAP1\n";

impl FontMap {
    fn empty() -> FontMap {
        FontMap { path: PathBuf::new(), text: Some(Vec::new()), index: Vec::new() }
    }

    fn build(path: PathBuf, text: Vec<u8>) -> FontMap {
        let mut index = Vec::with_capacity(text.len() / 100);
        line_starts(&text, |start| {
            if let Some(name) = line_name(&text[start..]) {
                index.push((name_hash(name), start as u32));
            }
        });
        index.sort_unstable();
        FontMap { path, text: Some(text), index }
    }

    /// The cached index: magic, the map's stamp, then the entries.
    fn index_bytes(&self, stamp: (u64, u128)) -> Vec<u8> {
        let mut out = Vec::with_capacity(32 + self.index.len() * 12);
        out.extend_from_slice(MAP_INDEX_MAGIC);
        out.extend_from_slice(&stamp.0.to_le_bytes());
        out.extend_from_slice(&stamp.1.to_le_bytes());
        for &(h, s) in &self.index {
            out.extend_from_slice(&h.to_le_bytes());
            out.extend_from_slice(&s.to_le_bytes());
        }
        out
    }

    fn from_index_bytes(path: PathBuf, d: &[u8], stamp: (u64, u128)) -> Option<FontMap> {
        let rest = d.strip_prefix(MAP_INDEX_MAGIC)?;
        if rest.len() < 24 || u64::from_le_bytes(rest[..8].try_into().ok()?) != stamp.0 || u128::from_le_bytes(rest[8..24].try_into().ok()?) != stamp.1 {
            return None;
        }
        let rest = &rest[24..];
        if rest.len() % 12 != 0 {
            return None;
        }
        let index = rest.as_chunks::<12>().0.iter().map(|c| (u64::from_le_bytes(c[..8].try_into().unwrap()), u32::from_le_bytes(c[8..].try_into().unwrap()))).collect();
        Some(FontMap { path, text: None, index })
    }

    /// The map line that starts at `start`, without its newline.
    fn line_at(&self, start: usize) -> Vec<u8> {
        let cut = |b: &[u8]| b[..b.iter().position(|&c| c == b'\n').unwrap_or(b.len())].to_vec();
        if let Some(t) = &self.text {
            return cut(t.get(start..).unwrap_or(&[]));
        }
        use std::io::{Read, Seek, SeekFrom};
        let mut out = Vec::new();
        let Ok(mut f) = std::fs::File::open(&self.path) else { return out };
        if f.seek(SeekFrom::Start(start as u64)).is_err() {
            return out;
        }
        let mut buf = [0u8; 512];
        while let Ok(n) = f.read(&mut buf) {
            if n == 0 {
                break;
            }
            if let Some(i) = buf[..n].iter().position(|&c| c == b'\n') {
                out.extend_from_slice(&buf[..i]);
                break;
            }
            out.extend_from_slice(&buf[..n]);
        }
        out
    }

    fn line(&self, tfm: &str) -> Option<Vec<u8>> {
        let tfm = tfm.as_bytes();
        let h = name_hash(tfm);
        let i = self.index.partition_point(|&(k, _)| k < h);
        let &(k, start) = self.index.get(i)?;
        if k != h {
            return None;
        }
        let line = self.line_at(start as usize);
        if line_name(&line) == Some(tfm) {
            return Some(line);
        }
        // Another name with the same hash comes first: scan the whole map.
        let text = match &self.text {
            Some(t) => std::borrow::Cow::Borrowed(t),
            None => std::borrow::Cow::Owned(std::fs::read(&self.path).ok()?),
        };
        let mut found = None;
        line_starts(&text, |s| {
            if found.is_none() && line_name(&text[s..]) == Some(tfm) {
                found = Some(s);
            }
        });
        let s = found?;
        Some(text[s..].split(|&c| c == b'\n').next().unwrap_or(&[]).to_vec())
    }

    /// The entry for a TFM name.
    pub fn get(&self, tfm: &str) -> Option<MapEntry> {
        let line = self.line(tfm)?;
        let line = String::from_utf8_lossy(&line);
        let words = map_words(line.trim());
        let mut e = MapEntry { ps_name: String::new(), pfb: None, enc: None, slant: 0.0, extend: 1.0 };
        for (quoted, p) in words.iter().skip(1) {
            if *quoted {
                // PostScript code: `0.167 SlantFont`, `1.2 ExtendFont`, `TeXBase1Encoding ReEncodeFont`.
                let toks: Vec<&str> = p.split_whitespace().collect();
                for (i, t) in toks.iter().enumerate() {
                    let arg = || i.checked_sub(1).and_then(|j| toks[j].parse::<f64>().ok());
                    match *t {
                        "SlantFont" => e.slant = arg().unwrap_or(0.0),
                        "ExtendFont" => e.extend = arg().unwrap_or(1.0),
                        _ => {}
                    }
                }
            } else if let Some(f) = p.strip_prefix("<<").or_else(|| p.strip_prefix("<[")).or_else(|| p.strip_prefix('<')) {
                if f.ends_with(".enc") {
                    e.enc = Some(f.to_string());
                } else if f.ends_with(".pfb") || f.ends_with(".pfa") {
                    e.pfb = Some(f.to_string());
                }
            } else if e.ps_name.is_empty() && !p.chars().all(|c| c.is_ascii_digit()) {
                e.ps_name = p.to_string();
            }
        }
        (!e.ps_name.is_empty()).then_some(e)
    }
}

/// The font map, read once per process (and again only if the file changes).
pub fn font_map(finder: &FileFinder) -> std::sync::Arc<FontMap> {
    use std::sync::{Arc, Mutex};
    type Cached = Option<(PathBuf, Option<(u64, u128)>, Arc<FontMap>)>;
    static CACHE: Mutex<Cached> = Mutex::new(None);
    let Some(path) = map_file_path(finder) else { return Arc::new(FontMap::empty()) };
    let stamp = crate::snapshot::file_stamp(&path);
    let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((p, st, m)) = c.as_ref() {
        if *p == path && *st == stamp {
            return m.clone();
        }
    }
    let m = Arc::new(load_font_map(&path, stamp));
    *c = Some((path, stamp, m.clone()));
    m
}

/// The map at `path`, with its index from the cache directory when that is
/// current, else built (and saved there).
fn load_font_map(path: &Path, stamp: Option<(u64, u128)>) -> FontMap {
    // One index file per map path.
    let file = stamp.and(crate::files::cache_base()).map(|d| d.join(format!("fontmap-{:016x}.idx", name_hash(path.as_os_str().as_encoded_bytes()))));
    if let (Some(f), Some(st)) = (&file, stamp) {
        if let Some(m) = std::fs::read(f).ok().and_then(|d| FontMap::from_index_bytes(path.to_path_buf(), &d, st)) {
            return m;
        }
    }
    let m = FontMap::build(path.to_path_buf(), std::fs::read(path).unwrap_or_default());
    if let (Some(f), Some(st)) = (file, stamp) {
        // Written whole under another name and renamed, so a concurrent run
        // never reads half an index.
        let tmp = f.with_extension(format!("tmp{}", std::process::id()));
        let _ = std::fs::create_dir_all(f.parent().unwrap_or(Path::new(".")));
        if std::fs::write(&tmp, m.index_bytes(st)).and_then(|_| std::fs::rename(&tmp, &f)).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }
    m
}

/// Reads a PostScript encoding vector (`/Name [ /a /b ... ] def`).
fn read_enc(data: &str) -> Vec<Option<Vec<u8>>> {
    let mut v = Vec::with_capacity(256);
    let text: String = data.lines().map(|l| l.split('%').next().unwrap_or("")).collect::<Vec<_>>().join(" ");
    if let (Some(a), Some(b)) = (text.find('['), text.rfind(']')) {
        for t in text[a + 1..b].split_whitespace() {
            if let Some(n) = t.strip_prefix('/') {
                v.push(if n == ".notdef" { None } else { Some(n.as_bytes().to_vec()) });
            }
        }
    }
    v.resize(256, None);
    v
}

struct Type1 {
    data: Vec<u8>,
    l1: usize,
    l2: usize,
    l3: usize,
    bbox: [i32; 4],
}

/// A Type 1 font program ready to embed: its stream dictionary entries, its
/// (compressed) data and its bounding box. Fonts are the bulk of a small
/// document's PDF, so compressed programs are kept in the cache directory.
///
/// The program is subset to the glyphs of `chars`; the result's last part is
/// the font name to use, `ps` with the subset tag.
/// `enc` is the font map's encoding (its name and glyphs), `slant` and
/// `extend` its `SlantFont` and `ExtendFont`, applied to the /FontMatrix.
/// A Type 1 font program ready to embed.
#[derive(Clone)]
struct FontProgram {
    /// Stream dictionary entries and (compressed) data.
    dict: String,
    data: Vec<u8>,
    bbox: [i32; 4],
    /// The font name to use, with the subset tag.
    name: String,
    /// The font descriptor values the font gives (`t1subset::font_keys`).
    keys: [Option<i32>; 6],
    /// The /CharSet string, empty when the font is not subset.
    charset: String,
}

fn font_program(path: &std::path::Path, compress: bool, chars: &CharSet, ps: &str, enc: Option<&(String, Vec<Option<Vec<u8>>>)>, slant: f64, extend: f64) -> Option<FontProgram> {
    let stamp = crate::snapshot::file_stamp(path)?;
    let variant = format!("{} {slant} {extend}", enc.map_or("", |e| e.0.as_str()));
    let key = format!("{}\n{}\n{:?}\n{compress}\n{:x?}\n{variant}\n", crate::fmt::build_id(), path.display(), stamp, chars.0);
    let cache = crate::files::cache_base().map(|b| {
        use std::hash::{Hash, Hasher};
        // One file per font, so that it is replaced when the glyphs change.
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (path, compress, &variant).hash(&mut h);
        b.join("fonts").join(format!("{:016x}", h.finish()))
    });
    if let Some(c) = &cache {
        if let Ok(d) = std::fs::read(c) {
            if let Some(rest) = d.strip_prefix(key.as_bytes()) {
                if let Some(nl) = rest.iter().position(|&b| b == b'\n') {
                    let head = String::from_utf8_lossy(&rest[..nl]).into_owned();
                    let mut parts = head.splitn(13, ' ');
                    let bbox = [(); 4].map(|_| parts.next().and_then(|x| x.parse().ok()).unwrap_or(0));
                    let keys = [(); 6].map(|_| parts.next().and_then(|x| x.parse().ok()));
                    if let (Some(name), Some(charset), Some(dict)) = (parts.next(), parts.next(), parts.next()) {
                        let charset = charset.strip_prefix('-').unwrap_or(charset).to_string();
                        return Some(FontProgram { dict: dict.to_string(), data: rest[nl + 1..].to_vec(), bbox, name: name.to_string(), keys, charset });
                    }
                }
            }
        }
    }
    let mut t1 = read_pfb(&std::fs::read(path).ok()?)?;
    // pdfTeX names a slanted or extended font `<name>-Slant_<1000 slant>-Extend_<1000 extend>` (writet1.c).
    let mut suffix = String::new();
    if slant != 0.0 || extend != 1.0 {
        transform_font_matrix(&mut t1, slant, extend);
        let milli = |x: f64| (x * 1000.0).round() as i32;
        if milli(slant) != 0 {
            suffix.push_str(&format!("-Slant_{}", milli(slant)));
        }
        if milli(extend) != 0 && milli(extend) != 1000 {
            suffix.push_str(&format!("-Extend_{}", milli(extend)));
        }
        rename_font(&mut t1, &suffix);
    }
    let ps = format!("{ps}{suffix}");
    let tag = crate::t1subset::subset_tag(&format!("{ps}{variant}"), chars);
    let mut keys = crate::t1subset::font_keys(&t1.data, t1.l1);
    if slant != 0.0 {
        // writet1.c's `t1_modify_italic`
        let a = keys[3].unwrap_or(0) as f32 - ((slant * 1000.0).round() as f32 * 1E-3).atan() * (180.0 / std::f32::consts::PI);
        keys[3] = Some(a.round() as i32);
    }
    let (prog, l1, l2, l3, name, charset) = match crate::t1subset::subset(&t1.data, t1.l1, t1.l2, chars, &tag, enc.map(|e| e.1.as_slice())) {
        Some(sub) => {
            let charset: String = sub.charset.iter().map(|n| format!("/{}", String::from_utf8_lossy(n))).collect();
            (sub.data, sub.l1, sub.l2, sub.l3, format!("{tag}+{ps}"), charset)
        }
        None => (t1.data, t1.l1, t1.l2, t1.l3, ps.clone(), String::new()),
    };
    let dict = format!("/Length1 {l1} /Length2 {l2} /Length3 {l3}");
    // Compressed hard: the result is cached.
    let data = if compress { deflate(&mut flate2::Compress::new(flate2::Compression::best(), true), &prog) } else { prog };
    if let Some(c) = &cache {
        let mut out = key.into_bytes();
        let k: Vec<String> = keys.iter().map(|k| k.map_or("-".into(), |v| v.to_string())).collect();
        let cs = if charset.is_empty() { "-" } else { &charset };
        out.extend_from_slice(format!("{} {} {} {} {} {name} {cs} {dict}\n", t1.bbox[0], t1.bbox[1], t1.bbox[2], t1.bbox[3], k.join(" ")).as_bytes());
        out.extend_from_slice(&data);
        if let Some(dir) = c.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = c.with_extension(format!("{}.tmp", std::process::id()));
        if std::fs::write(&tmp, &out).is_ok() {
            let _ = std::fs::rename(&tmp, c);
        }
    }
    Some(FontProgram { dict, data, bbox: t1.bbox, name, keys, charset })
}

/// Appends `suffix` to the name after /FontName in a Type 1 font's clear text.
fn rename_font(t1: &mut Type1, suffix: &str) {
    let clear = &t1.data[..t1.l1];
    let Some(k) = clear.windows(9).position(|w| w == b"/FontName") else { return };
    let Some(a) = clear[k + 9..].iter().position(|&c| c == b'/').map(|i| k + 9 + i + 1) else { return };
    let b = a + clear[a..].iter().position(|c| c.is_ascii_whitespace() || b"/[]{}()<>".contains(c)).unwrap_or(0);
    let mut data = t1.data[..b].to_vec();
    data.extend_from_slice(suffix.as_bytes());
    data.extend_from_slice(&t1.data[b..]);
    t1.l1 += suffix.len();
    t1.data = data;
}

/// Applies `SlantFont` and `ExtendFont` to a Type 1 font's /FontMatrix, as
/// pdfTeX does when it embeds a slanted or extended font.
fn transform_font_matrix(t1: &mut Type1, slant: f64, extend: f64) {
    let clear = &t1.data[..t1.l1];
    let Some(k) = clear.windows(11).position(|w| w == b"/FontMatrix") else { return };
    let Some(a) = clear[k..].iter().position(|&c| c == b'[' || c == b'{').map(|i| k + i) else { return };
    let Some(b) = clear[a..].iter().position(|&c| c == b']' || c == b'}').map(|i| a + i) else { return };
    let nums: Vec<f64> = String::from_utf8_lossy(&clear[a + 1..b]).split_whitespace().filter_map(|x| x.parse().ok()).collect();
    if nums.len() != 6 {
        return;
    }
    // [a b c d e f] * [extend 0 slant 1 0 0]
    let m = [nums[0] * extend, nums[1] * extend, nums[0] * slant + nums[2], nums[1] * slant + nums[3], nums[4], nums[5]];
    let text = format!("{} {} {} {} {} {}", m[0], m[1], m[2], m[3], m[4], m[5]);
    let mut data = t1.data[..a + 1].to_vec();
    data.extend_from_slice(text.as_bytes());
    data.extend_from_slice(&t1.data[b..]);
    t1.l1 = t1.l1 + data.len() - t1.data.len();
    t1.data = data;
}

fn read_pfb(bytes: &[u8]) -> Option<Type1> {
    let mut data = Vec::with_capacity(bytes.len());
    let mut lens = Vec::new();
    let mut i = 0;
    if bytes.first() == Some(&0x80) {
        while i + 6 <= bytes.len() && bytes[i] == 0x80 {
            let t = bytes[i + 1];
            if t == 3 {
                break;
            }
            let len = u32::from_le_bytes([bytes[i + 2], bytes[i + 3], bytes[i + 4], bytes[i + 5]]) as usize;
            let seg = bytes.get(i + 6..i + 6 + len)?;
            data.extend_from_slice(seg);
            lens.push(len);
            i += 6 + len;
        }
    } else {
        return None;
    }
    let (l1, l2, l3) = match lens.as_slice() {
        [a, b, c, ..] => (*a, *b, *c),
        [a, b] => (*a, *b, 0),
        _ => return None,
    };
    let head = String::from_utf8_lossy(&data[..l1]);
    let mut bbox = [0, -250, 1000, 750];
    if let Some(k) = head.find("/FontBBox") {
        let rest = &head[k + 9..];
        let nums: Vec<i32> = rest
            .split(|c: char| !(c.is_ascii_digit() || c == '-'))
            .filter(|s| !s.is_empty())
            .take(4)
            .filter_map(|s| s.parse().ok())
            .collect();
        if nums.len() == 4 {
            bbox = [nums[0], nums[1], nums[2], nums[3]];
        }
    }
    Some(Type1 { data, l1, l2, l3, bbox })
}

/// The character range a font's /Widths covers: the used characters only,
/// as pdfTeX writes it.
fn used_range(font: &Font, chars: &CharSet) -> (u16, u16) {
    let lo = chars.iter().next().map_or(font.bc, |c| (c as u16).max(font.bc));
    let hi = chars.iter().last().map_or(font.ec, |c| (c as u16).min(font.ec));
    if lo > hi { (font.bc, font.ec) } else { (lo, hi) }
}

/// A Type 3 font made of a PK font's bitmaps, with the glyphs in `chars`.
/// Glyph space is a thousandth of the font size, as for Type 1 fonts, so
/// /Widths are the same.
fn write_type3(w: &mut Writer, id: usize, font: &Font, glyphs: &[Option<crate::pk::Glyph>], chars: &CharSet, dpi: i32, compress: bool) {
    // glyph space units per pixel
    let px = 1000.0 * 72.0 / dpi as f64 / bp(font.size).max(1e-9);
    let mut procs = String::new();
    let mut diffs = String::new();
    let mut bbox = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for c in chars.iter() {
        let Some(g) = glyphs.get(c as usize).and_then(|g| g.as_ref()) else { continue };
        let c16 = c as u16;
        let wx = if font.char_exists(c16) { font.char_width(c16) as f64 / font.size.max(1) as f64 * 1000.0 } else { 0.0 };
        let llx = -g.hoff as f64 * px;
        let ury = (g.voff + 1) as f64 * px;
        let lly = ury - g.h as f64 * px;
        let urx = llx + g.w as f64 * px;
        let mut s = String::new();
        for v in [wx, 0.0, llx, lly, urx, ury] {
            num(&mut s, v);
            s.push(' ');
        }
        s.push_str("d1\n");
        let mut data = s.into_bytes();
        if g.w > 0 && g.h > 0 {
            let mut m = String::from("q ");
            for v in [g.w as f64 * px, 0.0, 0.0, g.h as f64 * px, llx, lly] {
                num(&mut m, v);
                m.push(' ');
            }
            let _ = write!(m, "cm\nBI /W {} /H {} /IM true /BPC 1 /D [1 0] ID ", g.w, g.h);
            data.extend_from_slice(m.as_bytes());
            data.extend_from_slice(&g.bits);
            data.extend_from_slice(b"\nEI Q");
            bbox = [bbox[0].min(llx), bbox[1].min(lly), bbox[2].max(urx), bbox[3].max(ury)];
        }
        let pid = w.alloc();
        w.stream(pid, "", &data, compress);
        let _ = write!(procs, "/a{c} {pid} 0 R ");
        let _ = write!(diffs, "{c} /a{c} ");
    }
    if bbox[0] > bbox[2] {
        bbox = [0.0; 4];
    }
    let (bc, ec) = used_range(font, chars);
    let mut widths = String::new();
    for c in bc..=ec {
        let wd = if font.char_exists(c) { font.char_width(c) as f64 / font.size.max(1) as f64 * 1000.0 } else { 0.0 };
        num(&mut widths, wd);
        widths.push(' ');
    }
    let mut bb = String::new();
    for v in bbox {
        num(&mut bb, v.round());
        bb.push(' ');
    }
    w.obj(
        id,
        &format!(
            "<< /Type /Font /Subtype /Type3 /FontMatrix [0.001 0 0 0.001 0 0] /FontBBox [{}] /Resources << >> /FirstChar {} /LastChar {} /Widths [{}] /Encoding << /Type /Encoding /Differences [{}] >> /CharProcs << {}>> >>",
            bb.trim_end(),
            bc,
            ec,
            widths.trim_end(),
            diffs.trim_end(),
            procs
        ),
    );
}

struct Writer {
    buf: Vec<u8>,
    offsets: Vec<usize>,
    /// One compressor for every stream: setting one up clears large tables.
    z: Option<flate2::Compress>,
    /// Objects waiting to go into an object stream (PDF 1.5), when used.
    pending: Option<Vec<(usize, String)>>,
    /// Where each object went: (object stream id, index), for those in one.
    in_stream: Vec<Option<(usize, usize)>>,
}

/// Marks an object that is in an object stream, in `Writer::offsets`.
const IN_STREAM: usize = usize::MAX;

impl Writer {
    fn alloc(&mut self) -> usize {
        self.offsets.push(0);
        self.offsets.len()
    }
    fn is_written(&self, id: usize) -> bool {
        id > 0 && self.offsets.get(id - 1).copied().unwrap_or(0) != 0
    }
    fn begin(&mut self, id: usize) {
        self.offsets[id - 1] = self.buf.len();
        let _ = IoWrite::write_fmt(&mut self.buf, format_args!( "{id} 0 obj\n"));
    }
    fn obj(&mut self, id: usize, body: &str) {
        if self.is_written(id) {
            return;
        }
        if let Some(p) = self.pending.as_mut() {
            self.offsets[id - 1] = IN_STREAM;
            p.push((id, body.to_string()));
            return;
        }
        self.begin(id);
        self.buf.extend_from_slice(body.as_bytes());
        self.buf.extend_from_slice(b"\nendobj\n");
    }
    fn stream(&mut self, id: usize, dict: &str, data: &[u8], compress: bool) {
        let data = if compress { deflate(self.z.get_or_insert_with(|| flate2::Compress::new(flate2::Compression::default(), true)), data) } else { data.to_vec() };
        self.raw_stream(id, dict, &data, compress);
    }
    /// Writes the pending objects into object streams of up to 100 objects,
    /// as pdfTeX does.
    fn flush_object_streams(&mut self) {
        let Some(objs) = self.pending.take() else { return };
        self.in_stream.resize(self.offsets.len() + objs.len().div_ceil(100) + 1, None);
        for chunk in objs.chunks(100) {
            let sid = self.alloc();
            let mut head = String::new();
            let mut body = String::new();
            for (i, (id, o)) in chunk.iter().enumerate() {
                let _ = write!(head, "{id} {} ", body.len());
                body.push_str(o);
                body.push('\n');
                self.in_stream[id - 1] = Some((sid, i));
            }
            let first = head.len();
            head.push_str(&body);
            self.stream(sid, &format!("/Type /ObjStm /N {} /First {first}", chunk.len()), head.as_bytes(), true);
        }
    }
    /// Writes a stream whose data is already encoded (deflated when `compressed`).
    fn raw_stream(&mut self, id: usize, dict: &str, data: &[u8], compressed: bool) {
        self.begin(id);
        let filter = if compressed { "/Filter /FlateDecode " } else { "" };
        let _ = IoWrite::write_fmt(&mut self.buf, format_args!( "<< {dict} {filter}/Length {} >>\nstream\n", data.len()));
        self.buf.extend_from_slice(data);
        self.buf.extend_from_slice(b"\nendstream\nendobj\n");
    }
}

/// An annotation placed on a page; the rectangle is in TeX coordinates
/// (left, top, right, bottom; v grows downwards) until written.
#[derive(Clone, Debug)]
struct Annot {
    obj: Option<i32>,
    rect: [Scaled; 4],
    kind: AnnotKind,
}

#[derive(Clone, Debug)]
enum AnnotKind {
    Plain(Vec<u8>),
    Link { attr: Option<Vec<u8>>, action: Vec<u8>, user: bool },
}

/// An open \pdfstartlink: its box nesting level and the annotation that
/// currently represents it.
struct LinkRec {
    level: i32,
    annot: usize,
    width: Scaled,
    height: Scaled,
    depth: Scaled,
    attr: Option<Vec<u8>>,
    action: Vec<u8>,
    user: bool,
}

/// A destination placed on a page: its object and the text after the page reference.
struct DestOut {
    obj: i32,
    spec: String,
}

/// What rendering a page or form produces besides the content stream.
#[derive(Default)]
struct Rendered {
    /// Characters used, by font object (see `Out::share`).
    used_fonts: Vec<CharSet>,
    /// The font objects used, in order, each with the first font drawn with it.
    font_list: Vec<(usize, usize)>,
    xobjects: Vec<i32>,
    annots: Vec<(Option<i32>, String)>,
    dests: Vec<DestOut>,
    /// Article thread beads: the thread, its attributes and the bead's /Rect.
    beads: Vec<(crate::pdfext::DestId, Option<Vec<u8>>, String)>,
}

/// A bead of an article thread, in TeX coordinates.
struct Bead {
    id: crate::pdfext::DestId,
    attr: Option<Vec<u8>>,
    rect: [Scaled; 4],
}

/// The thread begun by the last \pdfstartthread (pdfTeX's `pdf_thread_wd` and so on).
struct ThreadCur {
    wd: Scaled,
    ht: Scaled,
    dp: Scaled,
    id: crate::pdfext::DestId,
    level: i32,
}

/// Content-stream builder for a page or form (pdfTeX's `pdf_hlist_out` and `pdf_vlist_out`).
struct Out<'a> {
    fonts: &'a [Font],
    #[allow(dead_code)]
    objs: &'a HashMap<i32, crate::pdfext::PdfObj>,
    /// Resource-name numbers of forms and images.
    names: &'a HashMap<i32, i32>,
    c: String,
    used: Vec<CharSet>,
    /// The font whose object each font is drawn with (`pdf_font_num`).
    share: &'a [usize],
    font_list: Vec<(usize, usize)>,
    /// TeX origin in PDF coordinates (bp), for annotations and destinations.
    ox: f64,
    oy: f64,
    /// pdfTeX's page description state (§32c): positions here are its "DVI"
    /// coordinates, `hoff + h` and `voff + v` for this writer's `h` and `v`.
    hoff: Scaled,
    voff: Scaled,
    /// `cur_page_height`, `fixed_decimal_digits` and `min_bp_val`.
    page_height: Scaled,
    digits: u32,
    min_bp_val: Scaled,
    origin_h: Scaled,
    origin_v: Scaled,
    pdf_h: Scaled,
    pdf_v: Scaled,
    tj_start_h: Scaled,
    delta_h: Scaled,
    doing_text: bool,
    doing_string: bool,
    /// The font being drawn with and its expansion (`pdf_f`), the font and
    /// size of the last `Tf`, and the text matrix's `a` less 1000.
    pdf_f: Option<(usize, i32)>,
    last_f: Option<usize>,
    last_fs: Scaled,
    cur_tm_a: i32,
    cur_s: i32,
    links: Vec<LinkRec>,
    annots: Vec<Annot>,
    dests: Vec<DestOut>,
    xobjects: Vec<i32>,
    running_links: bool,
    link_margin: Scaled,
    dest_margin: Scaled,
    thread_margin: Scaled,
    beads: Vec<Bead>,
    /// The bead that \pdfendthread finishes, and the open thread.
    last_bead: Option<usize>,
    thread: Option<ThreadCur>,
}

impl<'a> Out<'a> {
    /// A writer for a page or form `height` tall whose box starts `hoff` right
    /// of and `voff` below its top left corner. Text moves the origin to
    /// `page_height` (for forms, the height of the page they were shipped after).
    fn new(fonts: &'a [Font], st: &'a crate::pdfext::PdfState, share: &'a [usize], hoff: Scaled, voff: Scaled, height: Scaled, page_height: Scaled) -> Out<'a> {
        let digits = st.decimal_digits.unwrap_or(3) as u32;
        Out {
            fonts,
            objs: &st.objs,
            names: &st.xobj_names,
            c: String::with_capacity(8192),
            used: vec![CharSet::default(); fonts.len()],
            share,
            font_list: Vec::new(),
            ox: bp(hoff),
            oy: bp(height) - bp(voff),
            hoff,
            voff,
            page_height,
            digits,
            min_bp_val: divide_scaled_out(ONE_HUNDRED_BP, TEN_POW[digits as usize + 2] as Scaled, 0).0,
            origin_h: 0,
            origin_v: height,
            pdf_h: 0,
            pdf_v: height,
            tj_start_h: 0,
            delta_h: 0,
            doing_text: false,
            doing_string: false,
            pdf_f: None,
            last_f: None,
            last_fs: 0,
            cur_tm_a: 0,
            cur_s: -1,
            links: Vec::new(),
            annots: Vec::new(),
            dests: Vec::new(),
            xobjects: Vec::new(),
            running_links: true,
            link_margin: 0,
            dest_margin: 0,
            thread_margin: 0,
            beads: Vec::new(),
            last_bead: None,
            thread: None,
        }
    }

    fn x(&self, h: Scaled) -> f64 {
        self.ox + bp(h)
    }
    fn y(&self, v: Scaled) -> f64 {
        self.oy - bp(v)
    }

    /// pdfTeX's `pdf_print_bp`.
    fn print_bp(&mut self, s: Scaled) {
        let d = self.digits;
        print_real(&mut self.c, divide_scaled_out(s, ONE_HUNDRED_BP, d as i32 + 2).0 as i64, d);
    }

    /// Like `print_bp`, returning the scaled value printed (`scaled_out`).
    fn print_bp_out(&mut self, s: Scaled) -> Scaled {
        let d = self.digits;
        let (q, out) = divide_scaled_out(s, ONE_HUNDRED_BP, d as i32 + 2);
        print_real(&mut self.c, q as i64, d);
        out
    }

    /// `pdf_print_nl`: a newline unless one was just written.
    fn print_nl(&mut self) {
        if !self.c.ends_with('\n') {
            self.c.push('\n');
        }
    }

    /// `pdf_set_origin`: moves the origin to (`h`, `v`) for good.
    fn set_origin(&mut self, h: Scaled, v: Scaled) {
        if (h - self.origin_h).abs() >= self.min_bp_val || (v - self.origin_v).abs() >= self.min_bp_val {
            self.c.push_str("1 0 0 1 ");
            self.origin_h += self.print_bp_out(h - self.origin_h);
            self.c.push(' ');
            self.origin_v -= self.print_bp_out(self.origin_v - v);
            self.c.push_str(" cm\n");
        }
        self.pdf_h = self.origin_h;
        self.tj_start_h = self.pdf_h;
        self.pdf_v = self.origin_v;
    }

    /// `pdf_set_origin_temp`: moves the origin inside a `q`...`Q` group.
    fn set_origin_temp(&mut self, h: Scaled, v: Scaled) {
        if (h - self.origin_h).abs() >= self.min_bp_val || (v - self.origin_v).abs() >= self.min_bp_val {
            self.c.push_str("1 0 0 1 ");
            self.print_bp(h - self.origin_h);
            self.c.push(' ');
            self.print_bp(self.origin_v - v);
            self.c.push_str(" cm\n");
        }
    }

    fn end_string(&mut self) {
        if self.doing_string {
            self.c.push_str(")]TJ");
            self.doing_string = false;
        }
    }

    fn end_string_nl(&mut self) {
        if self.doing_string {
            self.c.push_str(")]TJ\n");
            self.doing_string = false;
        }
    }

    fn end_text(&mut self) {
        if self.doing_text {
            self.end_string_nl();
            self.c.push_str("ET\n");
            self.doing_text = false;
        }
    }

    fn begin_text(&mut self) {
        self.set_origin(0, self.page_height);
        self.c.push_str("BT\n");
        self.doing_text = true;
        self.pdf_f = None;
        self.last_f = None;
        self.last_fs = 0;
        self.doing_string = false;
        self.cur_tm_a = 0;
    }

    /// `pdf_font_size[f]`: the size in sp, rounded to what `Tf` prints.
    fn font_size(&self, f: usize) -> Scaled {
        divide_scaled_out(self.fonts[f].size, ONE_HUNDRED_BP, 6).1
    }

    /// `pdf_set_font` (which leaves `pdf_f` alone in pdfTeX 1.40.25).
    fn set_font(&mut self, f: usize) {
        let k = self.share[f];
        if !self.font_list.iter().any(|&(x, _)| x == k) {
            self.font_list.push((k, f));
        }
        let size = self.fonts[f].size;
        if self.last_f == Some(k) && self.last_fs == size {
            return;
        }
        let _ = write!(self.c, "/F{k} ");
        print_real(&mut self.c, divide_scaled_out(size, ONE_HUNDRED_BP, 6).0 as i64, 4);
        self.c.push_str(" Tf");
        self.last_f = Some(k);
        self.last_fs = size;
    }

    /// `pdf_set_textmatrix`, for the character of `f` expanded by `e` at (`h`, `v`).
    fn set_textmatrix(&mut self, dv: i32, dv_out: Scaled, f: usize, e: i32, h: Scaled, v: Scaled) {
        self.c.push(' ');
        let new_a = if self.pdf_f == Some((f, e)) { self.cur_tm_a } else { e };
        if new_a != 0 || self.cur_tm_a != 0 {
            print_real(&mut self.c, 1000 + new_a as i64, 3);
            self.c.push_str(" 0 0 1 ");
            self.pdf_h = self.origin_h + self.print_bp_out(h - self.origin_h);
            self.c.push(' ');
            self.pdf_v = self.origin_v - self.print_bp_out(self.origin_v - v);
            self.c.push_str(" Tm");
            self.cur_tm_a = new_a;
        } else {
            self.pdf_h = self.tj_start_h + self.print_bp_out(h - self.tj_start_h);
            self.c.push(' ');
            print_real(&mut self.c, dv as i64, self.digits);
            self.pdf_v -= dv_out;
            self.c.push_str(" Td");
        }
        self.tj_start_h = self.pdf_h;
        self.delta_h = 0;
    }

    /// `pdf_begin_string` of pdfTeX 1.40.25, for a character of `f` expanded
    /// by `e` at (`h`, `v`).
    fn begin_string(&mut self, f: usize, e: i32, h: Scaled, v: Scaled) {
        if !self.doing_text {
            self.begin_text();
        }
        if self.pdf_f != Some((f, e)) {
            self.end_string();
            self.set_font(f);
        }
        let fs = self.font_size(f);
        let (s, s_out) = if self.cur_tm_a == 0 {
            divide_scaled_out(h - (self.tj_start_h + self.delta_h), fs, 3)
        } else {
            let a = self.cur_tm_a;
            let s = divide_scaled_out(crate::arith::round_xn_over_d(h - (self.tj_start_h + self.delta_h), 1000, 1000 + a), fs, 3).0;
            let mut s_out = 0;
            if s.abs() < 0o100000 {
                s_out = crate::arith::round_xn_over_d(crate::arith::round_xn_over_d(fs, s.abs(), 1000), 1000 + a, 1000);
                if s < 0 {
                    s_out = -s_out;
                }
            }
            (s, s_out)
        };
        let (dv, dv_out) = if (v - self.pdf_v).abs() >= self.min_bp_val { divide_scaled_out(self.pdf_v - v, ONE_HUNDRED_BP, self.digits as i32 + 2) } else { (0, 0) };
        let mut s = s;
        if self.pdf_f != Some((f, e)) || dv != 0 || s.abs() >= 0o100000 {
            self.end_string();
            self.set_textmatrix(dv, dv_out, f, e, h, v);
            self.pdf_f = Some((f, e));
            s = 0;
        }
        if !self.doing_string {
            self.c.push_str(" [");
            if s == 0 {
                self.c.push('(');
            }
        }
        if s != 0 {
            if self.doing_string {
                self.c.push(')');
            }
            let _ = write!(self.c, "{}", -s);
            self.c.push('(');
            self.delta_h += s_out;
        }
        self.doing_string = true;
    }

    /// `adv_char_width`, for a character `w` wide.
    fn adv_char_width(&mut self, f: usize, w: Scaled) {
        let fs = self.font_size(f);
        if self.cur_tm_a == 0 {
            self.delta_h += divide_scaled_out(w, fs, 4).1;
        } else {
            let a = self.cur_tm_a;
            let s = divide_scaled_out(crate::arith::round_xn_over_d(w, 1000, 1000 + a), fs, 4).0;
            let mut s_out = crate::arith::round_xn_over_d(crate::arith::round_xn_over_d(fs, s.abs(), 10000), 1000 + a, 1000);
            if s < 0 {
                s_out = -s_out;
            }
            self.delta_h += s_out;
        }
    }

    fn char(&mut self, f: usize, c: u16, h: Scaled, v: Scaled) {
        // A font made by font expansion is drawn with its base font, scaled horizontally.
        let ex = &self.fonts[f].ex;
        if ex.blink != 0 {
            return self.char_e(ex.blink, c, h, v, ex.ratio);
        }
        self.char_e(f, c, h, v, 0)
    }

    /// Draws `c` of `f` expanded by `e` thousandths.
    fn char_e(&mut self, f: usize, c: u16, h: Scaled, v: Scaled, e: i32) {
        if let Some((base, shift)) = self.fonts[f].letterspace {
            return self.char_e(base, c, h + shift, v, e);
        }
        let fonts = self.fonts;
        if let Some(vf) = &fonts[f].vf {
            // pdfTeX expands the fonts a virtual font uses, but not its movements.
            let width = |g: usize, ch: u16| fonts.get(g).map_or(0, |x| crate::arith::round_xn_over_d(x.char_width(ch), 1000 + e, 1000));
            let mut ops = Vec::new();
            crate::vf::run(vf, c, fonts[f].size, h, v, &width, &mut |op| ops.push(op));
            for op in ops {
                match op {
                    crate::vf::Op::Char { font, c, h, v } => {
                        // A virtual font may use another virtual font, but not itself.
                        if font != f {
                            self.char_e(font, c, h, v, e);
                        }
                    }
                    crate::vf::Op::Rule { h, v, w, ht } => self.rule(h, v, w, ht),
                }
            }
            return;
        }
        self.used[self.share[f]].insert(c as u8);
        let (dh, dv) = (self.hoff + h, self.voff + v);
        self.begin_string(f, e, dh, dv);
        // `pdf_print_char`
        let b = c as u8;
        if b <= 32 || b == b'\\' || b == b'(' || b == b')' || b > 127 {
            let _ = write!(self.c, "\\{:03o}", b);
        } else {
            self.c.push(b as char);
        }
        let w = self.fonts[f].char_width(c);
        let w = if e != 0 { crate::arith::round_xn_over_d(w, 1000 + e, 1000) } else { w };
        self.adv_char_width(f, w);
    }

    /// `pdf_set_rule`: (h, v) is the bottom-left corner in TeX coordinates.
    fn rule(&mut self, h: Scaled, v: Scaled, w: Scaled, ht: Scaled) {
        let (x, y) = (self.hoff + h, self.voff + v);
        self.end_text();
        self.c.push_str("q\n");
        // `y - (h + 1)/2` with Pascal's real division, truncated to scaled by
        // web2c's C: one sp lower than integer division when `h` is even.
        let half = |a: Scaled, b: Scaled| ((2 * a as i64 + b as i64) / 2) as Scaled;
        if ht <= ONE_BP {
            self.set_origin_temp(x, half(y, -(ht + 1)));
            self.c.push_str("[]0 d 0 J ");
            self.print_bp(ht);
            self.c.push_str(" w 0 0 m ");
            self.print_bp(w);
            self.c.push_str(" 0 l S\n");
        } else if w <= ONE_BP {
            self.set_origin_temp(half(x, w + 1), y);
            self.c.push_str("[]0 d 0 J ");
            self.print_bp(w);
            self.c.push_str(" w 0 0 m 0 ");
            self.print_bp(ht);
            self.c.push_str(" l S\n");
        } else {
            self.set_origin_temp(x, y);
            self.c.push_str("0 0 ");
            self.print_bp(w);
            self.c.push(' ');
            self.print_bp(ht);
            self.c.push_str(" re f\n");
        }
        self.c.push_str("Q\n");
    }

    /// pdfTeX's `literal`: `s` in one of the three modes, at (h, v).
    fn literal(&mut self, mode: u8, s: &[u8], h: Scaled, v: Scaled) {
        match mode {
            SET_ORIGIN => {
                self.end_text();
                self.set_origin(self.hoff + h, self.voff + v);
            }
            DIRECT_PAGE => self.end_text(),
            _ => self.end_string_nl(),
        }
        self.c.push_str(&String::from_utf8_lossy(s));
        self.print_nl();
    }

    /// `out_form` and `out_image`: the XObject's lower left corner at (h, v).
    fn place_xobject(&mut self, name: &str, n: i32, h: Scaled, v: Scaled, sx: Option<(Scaled, Scaled)>) {
        self.end_text();
        self.c.push_str("q\n");
        let x = self.hoff + h - self.origin_h;
        let y = self.origin_v - (self.voff + v);
        let pdf_page = match self.objs.get(&n) {
            Some(crate::pdfext::PdfObj::XImage(im)) => match im.data {
                crate::image::ImageData::Pdf { rotate, .. } => Some((im.bbox, rotate)),
                _ => None,
            },
            _ => None,
        };
        let xn = crate::microtype::ext_xn_over_d;
        match (sx, pdf_page) {
            // A PDF page is a form in its own units: scaled by the ratio of
            // sizes and moved by its box's origin.
            (Some((w, ht)), Some((bb, rotate))) => {
                let (mut iw, mut ih) = (bb[2] - bb[0], bb[3] - bb[1]);
                if rotate == 90 || rotate == 270 {
                    std::mem::swap(&mut iw, &mut ih);
                }
                let (iw, ih) = (iw.max(1), ih.max(1));
                print_real(&mut self.c, xn(w, 1_000_000, iw) as i64, 6);
                self.c.push_str(" 0 0 ");
                print_real(&mut self.c, xn(ht, 1_000_000, ih) as i64, 6);
                self.c.push(' ');
                self.print_bp(x - xn(w, bb[0], iw));
                self.c.push(' ');
                self.print_bp(y - xn(ht, bb[1], ih));
            }
            // Bitmaps are unit squares.
            (Some((w, ht)), None) => {
                print_real(&mut self.c, xn(w, 1_000_000, ONE_HUNDRED_BP) as i64, 4);
                self.c.push_str(" 0 0 ");
                print_real(&mut self.c, xn(ht, 1_000_000, ONE_HUNDRED_BP) as i64, 4);
                self.c.push(' ');
                self.print_bp(x);
                self.c.push(' ');
                self.print_bp(y);
            }
            (None, _) => {
                self.c.push_str("1 0 0 1 ");
                self.print_bp(x);
                self.c.push(' ');
                self.print_bp(y);
            }
        }
        let k = self.names.get(&n).copied().unwrap_or(n);
        let _ = write!(self.c, " cm\n/{name}{k} Do\nQ\n");
        if !self.xobjects.contains(&n) {
            self.xobjects.push(n);
        }
    }

    /// `set_rect_dimens`.
    fn rect(&self, b: &BoxNode, x: Scaled, y: Scaled, h: Scaled, v: Scaled, w: Scaled, ht: Scaled, dp: Scaled, margin: Scaled) -> [Scaled; 4] {
        let left = h;
        let right = if w == NULL_FLAG { x + b.width } else { h + w };
        let top = if ht == NULL_FLAG { y - b.height } else { v - ht };
        let bottom = if dp == NULL_FLAG { y + b.depth } else { v + dp };
        [left - margin, top - margin, right + margin, bottom + margin]
    }

    /// pdfTeX's whatsit output in `pdf_hlist_out`/`pdf_vlist_out`; `(x, y)` is
    /// the enclosing box's left edge and baseline.
    fn whatsit(&mut self, w: &Whatsit, b: &BoxNode, x: Scaled, y: Scaled, h: Scaled, v: Scaled) {
        match w {
            Whatsit::PdfLiteral { mode, data, .. } => self.literal(*mode, data.bytes(), h, v),
            Whatsit::PdfSetMatrix { data } => {
                let mut m = String::from_utf8_lossy(data.bytes()).trim().to_string();
                m.push_str(" 0 0 cm");
                self.literal(SET_ORIGIN, m.as_bytes(), h, v);
            }
            Whatsit::PdfSave => self.literal(SET_ORIGIN, b"q", h, v),
            Whatsit::PdfRestore => self.literal(SET_ORIGIN, b"Q", h, v),
            Whatsit::PdfRefXForm { n, depth, .. } => self.place_xobject("Fm", *n, h, v + *depth, None),
            Whatsit::PdfRefXImage { n, width, height, depth } => self.place_xobject("Im", *n, h, v + *depth, Some((*width, *height + *depth))),
            Whatsit::PdfAnnot { n, width, height, depth, data } => {
                let r = self.rect(b, x, y, h, v, *width, *height, *depth, 0);
                self.annots.push(Annot { obj: Some(*n), rect: r, kind: AnnotKind::Plain(data.bytes().to_vec()) });
            }
            Whatsit::PdfStartLink { n, width, height, depth, attr, action, user, .. } => {
                let r = self.rect(b, x, y, h, v, *width, *height, *depth, self.link_margin);
                let kind = AnnotKind::Link { attr: attr.as_ref().map(|a| a.bytes().to_vec()), action: action.bytes().to_vec(), user: *user };
                self.annots.push(Annot { obj: Some(*n), rect: r, kind });
                self.links.push(LinkRec {
                    level: self.cur_s,
                    annot: self.annots.len() - 1,
                    width: *width,
                    height: *height,
                    depth: *depth,
                    attr: attr.as_ref().map(|a| a.bytes().to_vec()),
                    action: action.bytes().to_vec(),
                    user: *user,
                });
            }
            Whatsit::PdfThread { start, width, height, depth, attr, id } => {
                if *start {
                    self.thread = Some(ThreadCur { wd: *width, ht: *height, dp: *depth, id: id.clone(), level: self.cur_s });
                }
                let rect = self.rect(b, x, y, h, v, *width, *height, *depth, self.thread_margin);
                self.beads.push(Bead { id: id.clone(), attr: attr.as_ref().map(|a| a.bytes().to_vec()), rect });
                self.last_bead = Some(self.beads.len() - 1);
            }
            Whatsit::PdfEndThread => {
                // pdfTeX's `end_thread`: a bead of running depth ends here.
                if let (Some(t), Some(i)) = (&self.thread, self.last_bead) {
                    if t.dp == NULL_FLAG {
                        self.beads[i].rect[3] = v + self.thread_margin;
                    }
                }
                self.last_bead = None;
            }
            Whatsit::PdfEndLink => {
                if let Some(l) = self.links.pop() {
                    if l.width == NULL_FLAG {
                        self.annots[l.annot].rect[2] = h + self.link_margin;
                    }
                }
            }
            Whatsit::PdfDest { n, kind, zoom, width, height, depth, .. } => {
                let px = |o: &Self, h: Scaled| {
                    let mut t = String::new();
                    num(&mut t, o.x(h));
                    t
                };
                let py = |o: &Self, v: Scaled| {
                    let mut t = String::new();
                    num(&mut t, o.y(v));
                    t
                };
                let spec = match *kind {
                    PDF_DEST_XYZ => {
                        format!("/XYZ {} {} {}", px(self, h), py(self, v), format_zoom(*zoom))
                    }
                    PDF_DEST_FIT => "/Fit".into(),
                    PDF_DEST_FITH => format!("/FitH {}", py(self, v)),
                    PDF_DEST_FITV => format!("/FitV {}", px(self, h)),
                    PDF_DEST_FITB => "/FitB".into(),
                    PDF_DEST_FITBH => format!("/FitBH {}", py(self, v)),
                    PDF_DEST_FITBV => format!("/FitBV {}", px(self, h)),
                    _ => {
                        let r = self.rect(b, x, y, h, v, *width, *height, *depth, self.dest_margin);
                        format!("/FitR {} {} {} {}", px(self, r[0]), py(self, r[3]), px(self, r[2]), py(self, r[1]))
                    }
                };
                self.dests.push(DestOut { obj: *n, spec });
            }
            Whatsit::PdfSimple { code } => match *code {
                crate::cmd::PDF_RUNNING_LINK_OFF_CODE => self.running_links = false,
                crate::cmd::PDF_RUNNING_LINK_ON_CODE => self.running_links = true,
                _ => {}
            },
            _ => {}
        }
    }

    fn glue_amount(b: &BoxNode, g: &Glue, cur_glue: &mut f64, cur_g: &mut Scaled) {
        if b.glue_sign == STRETCHING {
            if g.stretch_order == b.glue_order {
                *cur_glue += g.stretch as f64;
                *cur_g = vet(b.glue_set * *cur_glue).round() as Scaled;
            }
        } else if b.glue_sign == SHRINKING && g.shrink_order == b.glue_order {
            *cur_glue -= g.shrink as f64;
            *cur_g = vet(b.glue_set * *cur_glue).round() as Scaled;
        }
    }

    fn hlist_out(&mut self, b: &BoxNode, mut cur_h: Scaled, cur_v: Scaled) {
        let mut cur_g: Scaled = 0;
        let mut cur_glue = 0.0f64;
        let base_line = cur_v;
        let left_edge = cur_h;
        self.cur_s += 1;
        // §"Create link annotations for the current hbox if needed"
        if self.running_links {
            for i in 0..self.links.len() {
                if self.links[i].level == self.cur_s {
                    let l = &self.links[i];
                    let r = self.rect(b, left_edge, base_line, cur_h, base_line, l.width, l.height, l.depth, self.link_margin);
                    let kind = AnnotKind::Link { attr: l.attr.clone(), action: l.action.clone(), user: l.user };
                    self.annots.push(Annot { obj: None, rect: r, kind });
                    self.links[i].annot = self.annots.len() - 1;
                }
            }
        }
        for p in &b.list {
            match p {
                Node::Char { font, ch } | Node::Lig { font, ch, .. } => {
                    let f = *font as usize;
                    self.char(f, *ch, cur_h, base_line);
                    cur_h += self.fonts[f].char_width(*ch);
                }
                Node::HList(bx) | Node::VList(bx) => {
                    if bx.list.is_empty() {
                        cur_h += bx.width;
                    } else {
                        let v = base_line + bx.shift;
                        if matches!(p, Node::VList(_)) {
                            self.vlist_out(bx, cur_h, v);
                        } else {
                            self.hlist_out(bx, cur_h, v);
                        }
                        cur_h += bx.width;
                    }
                }
                Node::Rule { width, height, depth } => {
                    cur_h += self.hrule(b, *width, *height, *depth, cur_h, base_line);
                }
                Node::Whatsit(w) => {
                    self.whatsit(w, b, left_edge, base_line, cur_h, base_line);
                    if let Whatsit::PdfRefXForm { width, .. } | Whatsit::PdfRefXImage { width, .. } = w {
                        cur_h += *width;
                    }
                }
                Node::Glue { glue: g, subtype, leader, .. } => {
                    let mut rule_wd = g.width - cur_g;
                    Self::glue_amount(b, g, &mut cur_glue, &mut cur_g);
                    rule_wd += cur_g;
                    if *subtype >= A_LEADERS {
                        if let Some(lb) = leader {
                            match &**lb {
                                Node::Rule { height, depth, .. } => {
                                    cur_h += self.hrule(b, rule_wd, *height, *depth, cur_h, base_line);
                                    continue;
                                }
                                Node::HList(lbx) | Node::VList(lbx) => {
                                    let leader_wd = lbx.width;
                                    if leader_wd > 0 && rule_wd > 0 {
                                        let rule_wd = rule_wd + 10;
                                        let edge = cur_h + rule_wd;
                                        let mut lx = 0;
                                        if *subtype == A_LEADERS {
                                            let save_h = cur_h;
                                            cur_h = left_edge + leader_wd * ((cur_h - left_edge) / leader_wd);
                                            if cur_h < save_h {
                                                cur_h += leader_wd;
                                            }
                                        } else {
                                            let lq = rule_wd / leader_wd;
                                            let lr = rule_wd % leader_wd;
                                            if *subtype == C_LEADERS {
                                                cur_h += lr / 2;
                                            } else {
                                                lx = lr / (lq + 1);
                                                cur_h += (lr - (lq - 1) * lx) / 2;
                                            }
                                        }
                                        while cur_h + leader_wd <= edge {
                                            let v = base_line + lbx.shift;
                                            if matches!(**lb, Node::VList(_)) {
                                                self.vlist_out(lbx, cur_h, v);
                                            } else {
                                                self.hlist_out(lbx, cur_h, v);
                                            }
                                            cur_h += leader_wd + lx;
                                        }
                                        cur_h = edge - 10;
                                        continue;
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    cur_h += rule_wd;
                }
                Node::Kern { width, .. } | Node::Math { width, .. } | Node::MarginKern { width, .. } => cur_h += *width,
                _ => {}
            }
        }
        self.cur_s -= 1;
    }

    /// Outputs a rule in an hlist; returns the width to move past.
    fn hrule(&mut self, this: &BoxNode, wd: Scaled, ht: Scaled, dp: Scaled, cur_h: Scaled, base_line: Scaled) -> Scaled {
        let ht = if ht == NULL_FLAG { this.height } else { ht };
        let dp = if dp == NULL_FLAG { this.depth } else { dp };
        let t = ht + dp;
        if t > 0 && wd > 0 {
            self.rule(cur_h, base_line + dp, wd, t);
        }
        wd
    }

    fn vlist_out(&mut self, b: &BoxNode, cur_h: Scaled, cur_v: Scaled) {
        let mut cur_g: Scaled = 0;
        let mut cur_glue = 0.0f64;
        let left_edge = cur_h;
        let mut cur_v = cur_v - b.height;
        let top_edge = cur_v;
        self.cur_s += 1;
        // A thread begun in an earlier box at this level continues here.
        if let (Some(_), Some(t)) = (self.last_bead, &self.thread) {
            if t.dp == NULL_FLAG && t.level == self.cur_s {
                let (id, wd, ht, dp) = (t.id.clone(), t.wd, t.ht, t.dp);
                let rect = self.rect(b, left_edge, top_edge + b.height, left_edge, top_edge, wd, ht, dp, self.thread_margin);
                self.beads.push(Bead { id, attr: None, rect });
                self.last_bead = Some(self.beads.len() - 1);
            }
        }
        for p in &b.list {
            match p {
                Node::HList(bx) | Node::VList(bx) => {
                    if bx.list.is_empty() {
                        cur_v += bx.height + bx.depth;
                    } else {
                        cur_v += bx.height;
                        let h = left_edge + bx.shift;
                        if matches!(p, Node::VList(_)) {
                            self.vlist_out(bx, h, cur_v);
                        } else {
                            self.hlist_out(bx, h, cur_v);
                        }
                        cur_v += bx.depth;
                    }
                }
                Node::Rule { width, height, depth } => {
                    let wd = if *width == NULL_FLAG { b.width } else { *width };
                    let t = *height + *depth;
                    cur_v += t;
                    if t > 0 && wd > 0 {
                        self.rule(left_edge, cur_v, wd, t);
                    }
                }
                Node::Whatsit(w) => {
                    if let Whatsit::PdfRefXForm { height, depth, .. } | Whatsit::PdfRefXImage { height, depth, .. } = w {
                        cur_v += *height;
                        self.whatsit(w, b, left_edge, top_edge + b.height, left_edge, cur_v);
                        cur_v += *depth;
                    } else {
                        self.whatsit(w, b, left_edge, top_edge + b.height, left_edge, cur_v);
                    }
                }
                Node::Glue { glue: g, subtype, leader, .. } => {
                    let mut rule_ht = g.width - cur_g;
                    Self::glue_amount(b, g, &mut cur_glue, &mut cur_g);
                    rule_ht += cur_g;
                    if *subtype >= A_LEADERS {
                        if let Some(lb) = leader {
                            match &**lb {
                                Node::Rule { width, .. } => {
                                    let wd = if *width == NULL_FLAG { b.width } else { *width };
                                    cur_v += rule_ht;
                                    if rule_ht > 0 && wd > 0 {
                                        self.rule(left_edge, cur_v, wd, rule_ht);
                                    }
                                    continue;
                                }
                                Node::HList(lbx) | Node::VList(lbx) => {
                                    let leader_ht = lbx.height + lbx.depth;
                                    if leader_ht > 0 && rule_ht > 0 {
                                        let rule_ht = rule_ht + 10;
                                        let edge = cur_v + rule_ht;
                                        let mut lx = 0;
                                        if *subtype == A_LEADERS {
                                            let save_v = cur_v;
                                            cur_v = top_edge + leader_ht * ((cur_v - top_edge) / leader_ht);
                                            if cur_v < save_v {
                                                cur_v += leader_ht;
                                            }
                                        } else {
                                            let lq = rule_ht / leader_ht;
                                            let lr = rule_ht % leader_ht;
                                            if *subtype == C_LEADERS {
                                                cur_v += lr / 2;
                                            } else {
                                                lx = lr / (lq + 1);
                                                cur_v += (lr - (lq - 1) * lx) / 2;
                                            }
                                        }
                                        while cur_v + leader_ht <= edge {
                                            let h = left_edge + lbx.shift;
                                            let v = cur_v + lbx.height;
                                            if matches!(**lb, Node::VList(_)) {
                                                self.vlist_out(lbx, h, v);
                                            } else {
                                                self.hlist_out(lbx, h, v);
                                            }
                                            cur_v = v - lbx.height + leader_ht + lx;
                                        }
                                        cur_v = edge - 10;
                                        continue;
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    cur_v += rule_ht;
                }
                Node::Kern { width, .. } => cur_v += *width,
                _ => {}
            }
        }
        self.cur_s -= 1;
    }

    /// A rectangle in TeX coordinates as a PDF array.
    fn pdf_rect(&self, r: &[Scaled; 4]) -> String {
        let mut s = String::from("[");
        num(&mut s, self.x(r[0]));
        s.push(' ');
        num(&mut s, self.y(r[3]));
        s.push(' ');
        num(&mut s, self.x(r[2]));
        s.push(' ');
        num(&mut s, self.y(r[1]));
        s.push(']');
        s
    }

    /// Finishes the stream and the annotation dictionaries.
    fn finish(mut self) -> (String, Rendered) {
        self.end_text();
        let mut annots = Vec::new();
        for a in &self.annots {
            let mut d = String::from("<< /Type /Annot\n");
            let rect = format!("/Rect {}\n", self.pdf_rect(&a.rect));
            match &a.kind {
                AnnotKind::Plain(data) => {
                    d.push_str(&String::from_utf8_lossy(data));
                    d.push('\n');
                    d.push_str(&rect);
                }
                AnnotKind::Link { attr, action, user } => {
                    if !user {
                        d.push_str("/Subtype /Link\n");
                    }
                    if let Some(at) = attr {
                        d.push_str(&String::from_utf8_lossy(at));
                        d.push('\n');
                    }
                    d.push_str(&rect);
                    if !user {
                        d.push_str("/A ");
                    }
                    d.push_str(&String::from_utf8_lossy(action));
                    d.push('\n');
                }
            }
            d.push_str(">>");
            annots.push((a.obj, d));
        }
        let beads = self.beads.iter().map(|bd| (bd.id.clone(), bd.attr.clone(), self.pdf_rect(&bd.rect))).collect();
        let r = Rendered { used_fonts: self.used, font_list: self.font_list, xobjects: self.xobjects, annots, dests: self.dests, beads };
        (self.c, r)
    }
}

/// pdfTeX's "Output article threads": each thread with its ring of beads, and
/// a stand-in for each thread an action names that no page has. Returns the
/// object number of the /Threads array, or 0 when there are no threads.
fn write_threads(
    w: &mut Writer,
    st: &crate::pdfext::PdfState,
    beads: Vec<(crate::pdfext::DestId, Option<Vec<u8>>, usize, String)>,
    page_ids: &[(usize, usize, Scaled, Scaled, Vec<usize>, Vec<i32>, Vec<(usize, usize)>)],
    warnings: &mut Vec<String>,
) -> usize {
    use crate::pdfext::DestId;
    let mut order: Vec<DestId> = Vec::new();
    let mut by: HashMap<DestId, Vec<(Option<Vec<u8>>, usize, String)>> = HashMap::new();
    for (id, attr, pid, rect) in beads {
        if !by.contains_key(&id) {
            order.push(id.clone());
        }
        by.entry(id).or_default().push((attr, pid, rect));
    }
    let mut named: Vec<(&DestId, &i32)> = st.threads.iter().filter(|(id, _)| !by.contains_key(*id)).collect();
    named.sort_by_key(|(_, n)| **n);
    if order.is_empty() && named.is_empty() {
        return 0;
    }
    let title = |id: &DestId| match id {
        DestId::Num(n) => n.to_string(),
        DestId::Name(s) => String::from_utf8_lossy(s).into_owned(),
    };
    let mut list = Vec::new();
    for id in &order {
        let t = match st.threads.get(id) {
            Some(&n) => n as usize,
            None => w.alloc(),
        };
        let bs = &by[id];
        let ids: Vec<usize> = bs.iter().map(|_| w.alloc()).collect();
        let last_attr = bs.iter().rev().find_map(|b| b.0.clone());
        let info = match last_attr {
            Some(a) => String::from_utf8_lossy(&a).into_owned(),
            None => format!("/I << /Title ({}) >>", title(id)),
        };
        w.obj(t, &format!("<< {info} /F {} 0 R >>", ids[0]));
        let n = ids.len();
        for (i, (_, pid, rect)) in bs.iter().enumerate() {
            let head = if i == 0 { format!("/T {t} 0 R ") } else { String::new() };
            w.obj(ids[i], &format!("<< {head}/V {} 0 R /N {} 0 R /P {pid} 0 R /R {rect} >>", ids[(i + n - 1) % n], ids[(i + 1) % n]));
        }
        list.push(t);
    }
    // Threads that an action names but no page has (pdfTeX's `pdf_fix_thread`).
    if let Some(&(pid, _, pw, ph, ..)) = page_ids.first() {
        for (id, &t) in named {
            let shown = match id {
                DestId::Num(n) => format!("num{n}"),
                DestId::Name(s) => format!("name{{{}}}", String::from_utf8_lossy(s)),
            };
            warnings.push(format!("pdfTeX warning (thread): destination {shown} has been referenced but does not exist, replaced by a fixed one"));
            let a = w.alloc();
            let mut r = String::from("[0 0 ");
            num(&mut r, bp(pw));
            r.push(' ');
            num(&mut r, bp(ph));
            r.push(']');
            w.obj(a, &format!("<< /T {t} 0 R /V {a} 0 R /N {a} 0 R /P {pid} 0 R /R {r} >>"));
            w.obj(t as usize, &format!("<< /I << /Title ({}) >> /F {a} 0 R >>", title(id)));
            list.push(t as usize);
        }
    }
    let arr = w.alloc();
    let refs: Vec<String> = list.iter().map(|t| format!("{t} 0 R")).collect();
    w.obj(arr, &format!("[{}]", refs.join(" ")));
    arr
}

fn vet(x: f64) -> f64 {
    x.clamp(-1e9, 1e9)
}

fn page_size(pg: &ShippedPage) -> (Scaled, Scaled) {
    (if pg.page_width > 0 { pg.page_width } else { A4_W }, if pg.page_height > 0 { pg.page_height } else { A4_H })
}

fn deflate(c: &mut flate2::Compress, data: &[u8]) -> Vec<u8> {
    c.reset();
    let mut out = Vec::with_capacity(data.len() / 2 + 64);
    loop {
        let before_in = c.total_in() as usize;
        let st = c.compress_vec(&data[before_in..], &mut out, flate2::FlushCompress::Finish);
        match st {
            Ok(flate2::Status::StreamEnd) => break,
            Ok(_) => out.reserve(out.capacity().max(4096)),
            Err(_) => break,
        }
    }
    out
}

/// Document data the back end needs from the engine.
pub struct DocInfo<'a> {
    pub pdf: &'a crate::pdfext::PdfState,
    pub pages_attr: Vec<u8>,
    pub link_margin: Scaled,
    pub dest_margin: Scaled,
    pub thread_margin: Scaled,
    /// `\pdfgentounicode` at the end of the run: write ToUnicode CMaps.
    pub gen_tounicode: bool,
    pub compress: bool,
    /// `\pdfpkresolution` and `\pdfpkmode`, for METAFONT fonts.
    pub pk_resolution: i32,
    pub pk_mode: String,
    /// What pdfTeX's warnings call the program.
    pub invocation_name: &'static str,
}

/// Content stream for one page, plus what else it produced.
fn render_page(pg: &ShippedPage, fonts: &[Font], share: &[usize], doc: &DocInfo) -> (Vec<u8>, Rendered) {
    let (_, ph) = page_size(pg);
    let mut out = Out::new(fonts, doc.pdf, share, pg.h_offset, pg.v_offset, ph, ph);
    out.link_margin = doc.link_margin;
    out.dest_margin = doc.dest_margin;
    out.thread_margin = doc.thread_margin;
    if let Some(p) = &pg.pdf {
        if p.mag != 1000 && p.mag > 0 {
            print_real(&mut out.c, p.mag as i64, 3);
            out.c.push_str(" 0 0 ");
            print_real(&mut out.c, p.mag as i64, 3);
            out.c.push_str(" 0 0 cm\n");
        }
        for (_, s) in &p.start_literals {
            out.c.push_str(&String::from_utf8_lossy(s));
            out.c.push('\n');
        }
    }
    match &*pg.b {
        Node::VList(b) => out.vlist_out(b, 0, b.height),
        Node::HList(b) => out.hlist_out(b, 0, b.height),
        _ => {}
    }
    let (c, r) = out.finish();
    (c.into_bytes(), r)
}

struct Shared<'a>(&'a [Rc<ShippedPage>]);
// SAFETY: the page trees contain `Rc` token lists (marks, \special, \write). The
// back end only reads through shared references and never clones or drops an `Rc`,
// and the owning thread is blocked in `thread::scope` while the workers run, so no
// reference count is touched concurrently.
unsafe impl Sync for Shared<'_> {}
struct SharedDoc<'a, 'b>(&'a DocInfo<'b>);
// SAFETY: as above; the document state is only read.
unsafe impl Sync for SharedDoc<'_, '_> {}

fn render_pages(pages: &[Rc<ShippedPage>], fonts: &[Font], share: &[usize], doc: &DocInfo) -> Vec<(Vec<u8>, Rendered)> {
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).min(8);
    let compress = doc.compress;
    let work = |chunk: &[Rc<ShippedPage>], doc: &DocInfo| -> Vec<(Vec<u8>, Rendered)> {
        let mut c = flate2::Compress::new(flate2::Compression::default(), true);
        chunk
            .iter()
            .map(|pg| {
                let (data, r) = render_page(pg, fonts, share, doc);
                (if compress { deflate(&mut c, &data) } else { data }, r)
            })
            .collect()
    };
    if threads <= 1 || pages.len() < 8 {
        return work(pages, doc);
    }
    let shared = Shared(pages);
    let sdoc = SharedDoc(doc);
    let per = pages.len().div_ceil(threads);
    std::thread::scope(|s| {
        let shared = &shared;
        let sdoc = &sdoc;
        let work = &work;
        let handles: Vec<_> = (0..threads)
            .map(|t| {
                let lo = (t * per).min(shared.0.len());
                let hi = ((t + 1) * per).min(shared.0.len());
                s.spawn(move || work(&shared.0[lo..hi], sdoc.0))
            })
            .collect();
        handles.into_iter().flat_map(|h| h.join().unwrap()).collect()
    })
}

fn has(s: &[u8], key: &str) -> bool {
    s.windows(key.len()).any(|w| w == key.as_bytes())
}

/// What writing the PDF produced besides its bytes.
pub struct PdfResult {
    pub data: Vec<u8>,
    /// The font files embedded, in order, which pdfTeX lists in the log as `<file>`.
    pub files: Vec<String>,
    /// A warning for each font that could not be embedded, so that the log says
    /// the PDF does not look as it should, and pdfTeX's warnings from the end of the run.
    pub warnings: Vec<String>,
    /// A hash of each page's appearance (its content stream, size, fonts and
    /// images), so a viewer can redraw only the pages that changed.
    pub page_hashes: Vec<u64>,
}

/// Writes all shipped pages as a PDF document.
pub fn write_pdf(pages: &[Rc<ShippedPage>], fonts: &[Font], finder: &FileFinder, doc: &DocInfo) -> PdfResult {
    let mut warnings = Vec::new();
    let mut files = Vec::new();
    // Virtual fonts bring the real fonts they draw with.
    let with_vf = crate::vf::attach(fonts, finder);
    let fonts: &[Font] = with_vf.as_deref().unwrap_or(fonts);
    let st = doc.pdf;
    let compress = doc.compress;
    let mut w = Writer { buf: Vec::new(), offsets: vec![0; st.obj_count.max(0) as usize], z: None, pending: compress.then(Vec::new), in_stream: Vec::new() };
    w.buf.extend_from_slice(b"%PDF-1.5\n%\xd0\xd4\xc5\xd8\n");
    let catalog = w.alloc();
    let pages_id = w.alloc();
    // Fonts
    let font_map = font_map(finder);
    let map: HashMap<String, MapEntry> = fonts.iter().filter_map(|f| {
        let name = String::from_utf8_lossy(&f.name).into_owned();
        let e = font_map.get(&name)?;
        Some((name, e))
    }).collect();
    // pdfTeX's `pdf_init_font`: Type 1 fonts loaded at several sizes share one
    // font object, here the first one loaded.
    let share: Vec<usize> = {
        let mut first: HashMap<&[u8], usize> = HashMap::new();
        fonts.iter().enumerate().map(|(f, font)| {
            let scalable = map.get(String::from_utf8_lossy(&font.name).as_ref()).is_some_and(|e| e.pfb.is_some());
            if scalable { *first.entry(&font.name[..]).or_insert(f) } else { f }
        }).collect()
    };
    let font_ids: Vec<usize> = (0..fonts.len()).map(|f| st.font_objs.get(&f).map_or_else(|| w.alloc(), |&n| n as usize)).collect();
    // Page content streams are independent, so build and compress them in parallel.
    let rendered = render_pages(pages, fonts, &share, doc);
    // The font whose size each shared font object's /Widths use: the first drawn.
    let mut width_font: HashMap<usize, usize> = HashMap::new();
    let mut used = vec![CharSet::default(); fonts.len()];
    let mut page_ids = Vec::new();
    let mut page_hashes = Vec::with_capacity(pages.len());
    let mut all_beads = Vec::new();
    let mut all_dests: Vec<(i32, String)> = Vec::new();
    for (pg, (data, r)) in pages.iter().zip(rendered) {
        for (a, b) in used.iter_mut().zip(&r.used_fonts) {
            a.union(b);
        }
        for &(k, f) in &r.font_list {
            width_font.entry(k).or_insert(f);
        }
        let (pw, ph) = page_size(pg);
        page_hashes.push({
            use std::hash::{Hash, Hasher};
            let mut h = crate::fxhash::FxHasher::default();
            (&data, pw, ph, &r.font_list, &r.xobjects).hash(&mut h);
            h.finish()
        });
        let cid = w.alloc();
        w.raw_stream(cid, "", &data, compress);
        let pid = match &pg.pdf {
            Some(p) if p.obj > 0 => p.obj as usize,
            _ => w.alloc(),
        };
        let mut annot_ids = Vec::new();
        for (obj, body) in r.annots {
            let id = match obj {
                Some(n) if n > 0 && !w.is_written(n as usize) => n as usize,
                _ => w.alloc(),
            };
            w.obj(id, &body);
            annot_ids.push(id);
        }
        for d in r.dests {
            all_dests.push((d.obj, format!("[{pid} 0 R {}]", d.spec)));
        }
        for (id, attr, rect) in r.beads {
            all_beads.push((id, attr, pid, rect));
        }
        page_ids.push((pid, cid, pw, ph, annot_ids, r.xobjects, r.font_list));
    }
    // Forms render like pages, each with its own resources.
    let mut form_streams = Vec::new();
    let mut objnums: Vec<&i32> = st.objs.keys().collect();
    objnums.sort();
    for &n in &objnums {
        if let Some(crate::pdfext::PdfObj::XForm { b, width, height, depth, .. }) = st.objs.get(n) {
            let fh = *height + *depth;
            let mut out = Out::new(fonts, st, &share, 0, 0, fh, st.form_page_height.get(n).copied().unwrap_or(fh));
            match &**b {
                Node::VList(bx) => out.vlist_out(bx, 0, bx.height),
                Node::HList(bx) => out.hlist_out(bx, 0, bx.height),
                _ => {}
            }
            let (c, r) = out.finish();
            for (a, b) in used.iter_mut().zip(&r.used_fonts) {
                a.union(b);
            }
            for &(k, f) in &r.font_list {
                width_font.entry(k).or_insert(f);
            }
            // PDF Form XObjects cannot carry /Annots or page-bound destinations,
            // but emit any pre-allocated annotation objects so \pdflastannot
            // references remain valid; destinations fall back below.
            for (obj, body) in r.annots {
                if let Some(id) = obj.filter(|&id| id > 0).map(|id| id as usize) {
                    if id <= w.offsets.len() && !w.is_written(id) {
                        w.obj(id, &body);
                    }
                }
            }
            form_streams.push((*n, *width, *height + *depth, c, r.xobjects, r.font_list));
        }
    }
    // Encoding vectors from the map's .enc files.
    let mut encodings: HashMap<String, Option<(String, Vec<Option<Vec<u8>>>)>> = HashMap::new();
    for e in map.values() {
        if let Some(enc) = &e.enc {
            encodings.entry(enc.clone()).or_insert_with(|| {
                let path = finder.find(enc, "", "fonts/enc")?;
                Some((enc.clone(), read_enc(&std::fs::read_to_string(path).ok()?)))
            });
        }
    }
    // A font file is embedded once for each way it is used (encoding, slant,
    // extension), subset to the characters of every font that uses it so.
    let variant = |e: &MapEntry| format!("{}|{}|{}|{}", e.pfb.as_deref().unwrap_or(""), e.enc.as_deref().unwrap_or(""), e.slant, e.extend);
    let mut file_chars: HashMap<String, CharSet> = HashMap::new();
    for (f, font) in fonts.iter().enumerate() {
        if let Some(e) = map.get(String::from_utf8_lossy(&font.name).as_ref()).filter(|e| e.pfb.is_some()) {
            file_chars.entry(variant(e)).or_default().union(&used[f]);
        }
    }
    let mut file_cache: HashMap<String, (usize, FontProgram)> = HashMap::new();
    let mut enc_objs: HashMap<(String, CharSet), usize> = HashMap::new();
    let mut tounicode_objs: HashMap<(String, Option<String>), usize> = HashMap::new();
    let mut builtin_names: HashMap<String, Option<Vec<Option<Vec<u8>>>>> = HashMap::new();
    let gen_tounicode = doc.gen_tounicode && !st.glyph_to_unicode.is_empty();
    if doc.gen_tounicode && st.glyph_to_unicode.is_empty() {
        warnings.push(format!("pdfTeX warning: {}: no GlyphToUnicode entry has been inserted yet!", doc.invocation_name));
    }
    for (f, font) in fonts.iter().enumerate() {
        if used[f].is_empty() {
            continue;
        }
        let name = String::from_utf8_lossy(&font.name).to_string();
        let entry = map.get(&name);
        let mut ps = entry.map(|e| e.ps_name.clone()).unwrap_or_else(|| name.to_uppercase());
        let (bc, ec) = used_range(font, &used[f]);
        // writefont.c's `create_charwidth_array`: tenths of a thousandth of the size.
        let wf = &fonts[width_font.get(&f).copied().unwrap_or(f)];
        let fs = divide_scaled_out(wf.size, ONE_HUNDRED_BP, 6).1;
        let mut widths = String::new();
        for c in bc..=ec {
            let wd = if wf.char_exists(c) { divide_scaled_out(wf.char_width(c), fs, 4).0 } else { 0 };
            print_real(&mut widths, wd as i64, 1);
            widths.push(' ');
        }
        let mut desc_ref = String::new();
        if entry.is_none() {
            // Not in the map: a bitmap font from METAFONT, as pdfTeX does.
            let res = if doc.pk_resolution > 0 { doc.pk_resolution } else { 600 };
            let mode = if doc.pk_mode.is_empty() { "ljfour" } else { &doc.pk_mode };
            let dpi = (res as f64 * font.size as f64 / font.dsize.max(1) as f64).round() as i32;
            let pk = crate::pk::find_pk(finder, &name, dpi, res, mode);
            let glyphs = pk.as_ref().and_then(|p| std::fs::read(p).ok()).and_then(|d| crate::pk::parse(&d));
            if let Some(glyphs) = glyphs {
                if let Some(p) = pk {
                    files.push((name.clone(), p.display().to_string()));
                }
                write_type3(&mut w, font_ids[f], font, &glyphs, &used[f], dpi, compress);
                continue;
            }
            warnings.push(format!("font {name} could not be found or embedded"));
        }
        let enc = entry.and_then(|e| e.enc.as_ref()).and_then(|n| encodings.get(n)).and_then(|e| e.as_ref());
        if let Some(e) = entry.filter(|e| e.pfb.is_some()) {
            let pfb = e.pfb.clone().unwrap_or_default();
            let key = variant(e);
            let cached = if let Some(c) = file_cache.get(&key) {
                Some(c.clone())
            } else if let Some(path) = finder.find(&pfb, "", "fonts/type1") {
                let chars = file_chars.get(&key).copied().unwrap_or_default();
                match font_program(&path, compress, &chars, &ps, enc, e.slant, e.extend) {
                    Some(fp) => {
                        files.push((name.clone(), path.display().to_string()));
                        let id = w.alloc();
                        w.raw_stream(id, &fp.dict, &fp.data, compress);
                        file_cache.insert(key.clone(), (id, fp.clone()));
                        Some((id, fp))
                    }
                    None => None,
                }
            } else {
                None
            };
            if let Some((ff, fp)) = cached {
                ps = fp.name.clone();
                // writefont.c's `preset_fontmetrics` from the TFM, then the
                // values the font file gives.
                let fs = divide_scaled_out(wf.size, ONE_HUNDRED_BP, 6).1;
                let th = |x: Scaled| divide_scaled_out(x, fs, 3).0;
                let ch = |c: u8, d: bool| if wf.char_exists(c as u16) { if d { wf.char_depth(c as u16) } else { wf.char_height(c as u16) } } else { 0 };
                let italic = -((wf.param(1) as f64 / 65536.0).atan() * (180.0 / std::f64::consts::PI));
                let preset = [th(ch(b'h', false)), th(ch(b'H', false)), (-th(ch(b'y', true))).min(0), th(italic as Scaled), th(if wf.char_exists(b'.' as u16) { wf.char_width(b'.' as u16) / 3 } else { 0 }), th(wf.param(5))];
                let v: Vec<i32> = (0..6).map(|i| fp.keys[i].unwrap_or(preset[i])).collect();
                let bb = fp.bbox;
                let charset = if fp.charset.is_empty() { String::new() } else { format!(" /CharSet ({})", fp.charset) };
                let did = w.alloc();
                w.obj(
                    did,
                    &format!(
                        "<< /Type /FontDescriptor /FontName /{ps} /Flags 4 /FontBBox [{} {} {} {}] /Ascent {} /CapHeight {} /Descent {} /ItalicAngle {} /StemV {} /XHeight {}{charset} /FontFile {ff} 0 R >>",
                        bb[0], bb[1], bb[2], bb[3], v[0], v[1], v[2], v[3], v[4], v[5]
                    ),
                );
                desc_ref = format!(" /FontDescriptor {did} 0 R");
            }
        }
        if let Some((enc_name, glyphs)) = enc {
            // The characters used, named by the encoding, as pdfTeX writes them.
            let id = *enc_objs.entry((enc_name.clone(), used[f])).or_insert_with(|| {
                let mut d = String::from("<< /Type /Encoding /Differences [");
                let mut prev: Option<u8> = None;
                for c in used[f].iter() {
                    if prev.is_none_or(|p| p as u16 + 1 != c as u16) {
                        let _ = write!(d, " {c}");
                    }
                    let n = glyphs[c as usize].as_deref().unwrap_or(b".notdef");
                    let mut nm = Vec::new();
                    crate::pdfread::write_name(n, &mut nm);
                    d.push_str(&String::from_utf8_lossy(&nm));
                    prev = Some(c);
                }
                d.push_str("] >>");
                let id = w.alloc();
                w.obj(id, &d);
                id
            });
            let _ = write!(desc_ref, " /Encoding {id} 0 R");
        }
        // pdfTeX's ToUnicode CMap (writefont.c), for an embedded Type 1 font:
        // from its encoding file, or else from the font's built-in encoding.
        if gen_tounicode && !desc_ref.is_empty() {
            let pfb = entry.and_then(|e| e.pfb.clone()).unwrap_or_default();
            let names = match enc {
                Some((enc_name, glyphs)) => Some((glyphs.clone(), Some(enc_name.clone()))),
                None if !st.nobuiltin_tounicode.contains(&f) => builtin_names
                    .entry(pfb.clone())
                    .or_insert_with(|| {
                        let path = finder.find(&pfb, "", "fonts/type1")?;
                        let t1 = read_pfb(&std::fs::read(path).ok()?)?;
                        Some(crate::t1subset::builtin_encoding(&t1.data[..t1.l1]))
                    })
                    .clone()
                    .map(|n| (n, None)),
                None => None,
            };
            if let Some((names, enc_name)) = names {
                let key = (name.clone(), enc_name.clone());
                let id = *tounicode_objs.entry(key).or_insert_with(|| {
                    let c = crate::tounicode::cmap(&names, &name, enc_name.as_deref(), &st.glyph_to_unicode);
                    let id = w.alloc();
                    w.stream(id, "", c.as_bytes(), compress);
                    id
                });
                let _ = write!(desc_ref, " /ToUnicode {id} 0 R");
            }
        }
        w.obj(
            font_ids[f],
            &format!("<< /Type /Font /Subtype /Type1 /BaseFont /{ps} /FirstChar {bc} /LastChar {ec} /Widths [{}]{desc_ref} >>", widths.trim_end()),
        );
    }
    for (f, used) in used.iter().enumerate() {
        if used.is_empty() {
            // Unused allocated ids still need an object so the xref stays valid.
            w.obj(font_ids[f], "null");
        }
    }
    // A page's or form's fonts, in the order it first used them.
    let font_res = |list: &[(usize, usize)]| -> String {
        if list.is_empty() {
            return String::new();
        }
        let mut s = String::from("/Font << ");
        for &(k, _) in list {
            let _ = write!(s, "/F{k} {} 0 R ", font_ids[k]);
        }
        s.push_str(">> ");
        s
    };
    let xobj_res = |list: &[i32]| -> String {
        if list.is_empty() {
            return String::new();
        }
        let mut s = String::from(" /XObject << ");
        for n in list {
            let name = if matches!(st.objs.get(n), Some(crate::pdfext::PdfObj::XImage(_))) { "Im" } else { "Fm" };
            let k = st.xobj_names.get(n).copied().unwrap_or(*n);
            let _ = write!(s, "/{name}{k} {n} 0 R ");
        }
        s.push_str(">>");
        s
    };
    // Forms
    for (n, wd, ht, c, xo, fl) in form_streams {
        let Some(crate::pdfext::PdfObj::XForm { attr, resources, .. }) = st.objs.get(&n) else { continue };
        let mut d = String::from("/Type /XObject /Subtype /Form ");
        if let Some(a) = attr {
            d.push_str(&String::from_utf8_lossy(a));
            d.push(' ');
        }
        d.push_str("/BBox [0 0 ");
        num(&mut d, bp(wd));
        d.push(' ');
        num(&mut d, bp(ht));
        d.push_str("] /FormType 1 /Matrix [1 0 0 1 0 0] /Resources << ");
        if let Some(r) = resources {
            d.push_str(&String::from_utf8_lossy(r));
            d.push(' ');
        }
        d.push_str(&font_res(&fl));
        d.push_str(&xobj_res(&xo));
        d.push_str(" /ProcSet [/PDF /Text /ImageB /ImageC /ImageI] >>");
        w.stream(n as usize, &d, c.as_bytes(), compress);
    }
    // Other objects made by primitives
    let mut pdf_copies = HashMap::new();
    for &n in &objnums {
        let id = *n as usize;
        match st.objs.get(n) {
            Some(crate::pdfext::PdfObj::Raw { stream, attr, file, data }) => {
                let content = if *file {
                    let name = String::from_utf8_lossy(data).into_owned();
                    finder.find(&name, "", "").and_then(|p| std::fs::read(p).ok()).unwrap_or_default()
                } else {
                    data.clone()
                };
                if *stream {
                    let a = attr.as_ref().map(|a| String::from_utf8_lossy(a).into_owned()).unwrap_or_default();
                    w.stream(id, &a, &content, compress);
                } else {
                    w.begin(id);
                    w.buf.extend_from_slice(&content);
                    w.buf.extend_from_slice(b"\nendobj\n");
                }
            }
            Some(crate::pdfext::PdfObj::Body(b)) => {
                w.begin(id);
                w.buf.extend_from_slice(b);
                w.buf.extend_from_slice(b"\nendobj\n");
            }
            Some(crate::pdfext::PdfObj::XImage(im)) => write_image(&mut w, id, im, &mut pdf_copies),
            _ => {}
        }
    }
    // Outlines
    let mut outlines_root = 0;
    if st.first_outline != 0 {
        outlines_root = w.alloc();
        let mut last_top = st.first_outline;
        let mut top_count = 1;
        while let Some(crate::pdfext::PdfObj::Outline(o)) = st.objs.get(&last_top) {
            if o.next == 0 {
                break;
            }
            last_top = o.next;
            top_count += 1;
        }
        for &n in &objnums {
            if let Some(crate::pdfext::PdfObj::Outline(o)) = st.objs.get(n) {
                let mut d = format!("<< /Title {} 0 R /A {} 0 R ", o.title, o.action);
                if let Some(a) = &o.attr {
                    d.push_str(&String::from_utf8_lossy(a));
                    d.push(' ');
                }
                if o.count != 0 {
                    let _ = write!(d, "/Count {} ", o.count);
                    if o.first != 0 {
                        let mut last = o.first;
                        while let Some(crate::pdfext::PdfObj::Outline(x)) = st.objs.get(&last) {
                            if x.next == 0 {
                                break;
                            }
                            last = x.next;
                        }
                        let _ = write!(d, "/First {} 0 R /Last {} 0 R ", o.first, if o.last != 0 { o.last } else { last });
                    }
                }
                let parent = if o.parent != 0 { o.parent as usize } else { outlines_root };
                let _ = write!(d, "/Parent {parent} 0 R ");
                if o.prev != 0 {
                    let _ = write!(d, "/Prev {} 0 R ", o.prev);
                }
                if o.next != 0 {
                    let _ = write!(d, "/Next {} 0 R ", o.next);
                }
                d.push_str(">>");
                w.obj(*n as usize, &d);
            }
        }
        w.obj(outlines_root, &format!("<< /Type /Outlines /First {} 0 R /Last {last_top} 0 R /Count {top_count} >>", st.first_outline));
    }
    // Destinations: placed ones, then any that were referenced but never placed.
    let first_page = page_ids.first().map(|p| p.0).unwrap_or(0);
    let mut placed = std::collections::HashSet::new();
    let named: HashMap<i32, &Vec<u8>> = st.dests.iter().filter_map(|(k, v)| if let crate::pdfext::DestId::Name(s) = k { Some((*v, s)) } else { None }).collect();
    for (n, spec) in &all_dests {
        if !placed.insert(*n) {
            continue;
        }
        if named.contains_key(n) {
            w.obj(*n as usize, &format!("<< /D {spec} >>"));
        } else {
            w.obj(*n as usize, spec);
        }
    }
    for n in st.dests.values() {
        if !placed.contains(n) {
            if first_page == 0 {
                w.obj(*n as usize, "null");
            } else {
                let spec = format!("[{first_page} 0 R /Fit]");
                if named.contains_key(n) {
                    w.obj(*n as usize, &format!("<< /D {spec} >>"));
                } else {
                    w.obj(*n as usize, &spec);
                }
            }
        }
    }
    let mut names_obj = 0;
    if !named.is_empty() || !st.names.is_empty() {
        let mut d = String::from("<< ");
        if !named.is_empty() {
            let mut list: Vec<(&Vec<u8>, i32)> = named.iter().map(|(n, s)| (*s, *n)).collect();
            list.sort();
            let tree = w.alloc();
            let mut t = String::from("<< /Limits [");
            t.push_str(&String::from_utf8_lossy(&crate::pdfext::pdf_str(list[0].0)));
            t.push(' ');
            t.push_str(&String::from_utf8_lossy(&crate::pdfext::pdf_str(list[list.len() - 1].0)));
            t.push_str("] /Names [");
            for (s, n) in &list {
                t.push_str(&String::from_utf8_lossy(&crate::pdfext::pdf_str(s)));
                let _ = write!(t, " {n} 0 R ");
            }
            t.push_str("] >>");
            let root = w.alloc();
            w.obj(tree, &t);
            w.obj(root, &format!("<< /Kids [{tree} 0 R] >>"));
            let _ = write!(d, "/Dests {root} 0 R ");
        }
        d.push_str(&String::from_utf8_lossy(&st.names));
        d.push_str(" >>");
        names_obj = w.alloc();
        w.obj(names_obj, &d);
    }
    let kids: Vec<String> = page_ids.iter().map(|(p, ..)| format!("{p} 0 R")).collect();
    for (pg, (pid, cid, pw, ph, annots, xo, fl)) in pages.iter().zip(&page_ids) {
        let mut d = format!("<< /Type /Page /Contents {cid} 0 R /Resources << ");
        let (attr, res) = match &pg.pdf {
            Some(p) => (&p.page_attr[..], &p.page_resources[..]),
            None => (&[][..], &[][..]),
        };
        if !res.is_empty() {
            d.push_str(&String::from_utf8_lossy(res));
            d.push(' ');
        }
        d.push_str(&font_res(fl));
        d.push_str(&xobj_res(xo));
        d.push_str(" /ProcSet [/PDF /Text /ImageB /ImageC /ImageI] >> ");
        if !has(attr, "/MediaBox") {
            d.push_str("/MediaBox [0 0 ");
            num(&mut d, bp(*pw));
            d.push(' ');
            num(&mut d, bp(*ph));
            d.push_str("] ");
        }
        if !attr.is_empty() {
            d.push_str(&String::from_utf8_lossy(attr));
            d.push(' ');
        }
        let _ = write!(d, "/Parent {pages_id} 0 R ");
        if !annots.is_empty() {
            d.push_str("/Annots [");
            for a in annots {
                let _ = write!(d, "{a} 0 R ");
            }
            d.push_str("] ");
        }
        d.push_str(">>");
        w.obj(*pid, &d);
    }
    let mut pd = format!("<< /Type /Pages /Kids [{}] /Count {} ", kids.join(" "), page_ids.len());
    if !doc.pages_attr.is_empty() {
        pd.push_str(&String::from_utf8_lossy(&doc.pages_attr));
        pd.push(' ');
    }
    pd.push_str(">>");
    w.obj(pages_id, &pd);
    let threads_obj = write_threads(&mut w, st, all_beads, &page_ids, &mut warnings);
    let mut cat = format!("<< /Type /Catalog /Pages {pages_id} 0 R ");
    if threads_obj != 0 {
        let _ = write!(cat, "/Threads {threads_obj} 0 R ");
    }
    if outlines_root != 0 {
        let _ = write!(cat, "/Outlines {outlines_root} 0 R ");
    }
    if names_obj != 0 {
        let _ = write!(cat, "/Names {names_obj} 0 R ");
    }
    if !st.catalog.is_empty() {
        cat.push_str(&String::from_utf8_lossy(&st.catalog));
        cat.push(' ');
    }
    if st.catalog_openaction != 0 {
        let _ = write!(cat, "/OpenAction {} 0 R ", st.catalog_openaction);
    }
    cat.push_str(">>");
    w.obj(catalog, &cat);
    // Info
    let info = w.alloc();
    let mut inf = String::from("<< ");
    inf.push_str(&String::from_utf8_lossy(&st.info));
    if !has(&st.info, "/Producer") {
        inf.push_str(" /Producer (InstanTeX)");
    }
    if !has(&st.info, "/Creator") {
        inf.push_str(" /Creator (TeX)");
    }
    inf.push_str(" >>");
    w.obj(info, &inf);
    // Reserved object numbers that were never filled
    for i in 0..w.offsets.len() {
        if w.offsets[i] == 0 {
            w.obj(i + 1, "null");
        }
    }
    let stms = w.pending.is_some();
    w.flush_object_streams();
    let xref_id = if stms { Some(w.alloc()) } else { None };
    let xref = w.buf.len();
    let mut tr = format!("/Size {} /Root {catalog} 0 R /Info {info} 0 R ", w.offsets.len() + 1);
    if !st.trailer_id.is_empty() {
        let _ = write!(tr, "/ID {} ", String::from_utf8_lossy(&st.trailer_id));
    }
    if !st.trailer.is_empty() {
        tr.push_str(&String::from_utf8_lossy(&st.trailer));
        tr.push(' ');
    }
    if let Some(xid) = xref_id {
        // A cross-reference stream: type, offset or object stream, index.
        w.offsets[xid - 1] = xref;
        let mut rows = vec![0u8, 0, 0, 0, 0, 255, 255];
        for (i, &o) in w.offsets.iter().enumerate() {
            match w.in_stream.get(i).copied().flatten() {
                Some((sid, k)) if o == IN_STREAM => {
                    rows.push(2);
                    rows.extend_from_slice(&(sid as u32).to_be_bytes());
                    rows.extend_from_slice(&(k as u16).to_be_bytes());
                }
                _ => {
                    rows.push(1);
                    rows.extend_from_slice(&(o as u32).to_be_bytes());
                    rows.extend_from_slice(&[0, 0]);
                }
            }
        }
        w.stream(xid, &format!("/Type /XRef /W [1 4 2] {tr}"), &rows, true);
        let _ = write!(w.buf, "startxref\n{xref}\n%%EOF\n");
    } else {
        let _ = IoWrite::write_fmt(&mut w.buf, format_args!("xref\n0 {}\n0000000000 65535 f \n", w.offsets.len() + 1));
        for o in &w.offsets {
            let _ = IoWrite::write_fmt(&mut w.buf, format_args!("{:010} 00000 n \n", o));
        }
        let _ = write!(tr, ">>\nstartxref\n{xref}\n%%EOF\n");
        w.buf.extend_from_slice(b"trailer\n<< ");
        w.buf.extend_from_slice(tr.as_bytes());
    }
    let mut seen = std::collections::HashSet::new();
    warnings.retain(|warning| seen.insert(warning.clone()));
    // pdfTeX writes fonts in the order of their names.
    files.sort();
    let files = files.into_iter().map(|(_, f)| f).collect();
    PdfResult { data: w.buf, files, warnings, page_hashes }
}

/// Objects already copied from included PDF files: (file, object) to id.
type PdfCopies = HashMap<(usize, u32), usize>;

fn write_image(w: &mut Writer, id: usize, im: &crate::image::Image, copies: &mut PdfCopies) {
    let attr = im.attr.as_ref().map(|a| format!("{} ", String::from_utf8_lossy(a))).unwrap_or_default();
    match &im.data {
        crate::image::ImageData::Pdf { data, page, bbox, rotate, .. } => {
            if write_pdf_page(w, id, data, *page, *bbox, *rotate, &attr, copies).is_err() {
                // The file was read when \pdfximage ran; draw nothing if it is unusable now.
                w.stream(id, "/Type /XObject /Subtype /Form /BBox [0 0 1 1]", b"", false);
            }
        }
        crate::image::ImageData::Jpeg { data, components } => {
            let cs = match components {
                1 => "/DeviceGray",
                4 => "/DeviceCMYK",
                _ => "/DeviceRGB",
            };
            let decode = if *components == 4 { "/Decode [1 0 1 0 1 0 1 0] " } else { "" };
            let d = format!("/Type /XObject /Subtype /Image {attr}/Width {} /Height {} /BitsPerComponent 8 /ColorSpace {cs} {decode}/Filter /DCTDecode", im.px_width, im.px_height);
            w.begin(id);
            let _ = IoWrite::write_fmt(&mut w.buf, format_args!("<< {d} /Length {} >>\nstream\n", data.len()));
            w.buf.extend_from_slice(data);
            w.buf.extend_from_slice(b"\nendstream\nendobj\n");
        }
        crate::image::ImageData::Png { data, colorspace, bpc, colors, predictor, smask, .. } => {
            let mut d = format!("/Type /XObject /Subtype /Image {attr}/Width {} /Height {} /BitsPerComponent {bpc} /ColorSpace {colorspace} ", im.px_width, im.px_height);
            if *predictor {
                let _ = write!(d, "/DecodeParms << /Predictor 15 /Colors {colors} /BitsPerComponent {bpc} /Columns {} >> ", im.px_width);
            }
            if let Some(sm) = smask {
                let sid = w.alloc();
                let sd = format!("/Type /XObject /Subtype /Image /Width {} /Height {} /BitsPerComponent {bpc} /ColorSpace /DeviceGray", im.px_width, im.px_height);
                w.raw_stream(sid, &sd, sm, true);
                let _ = write!(d, "/SMask {sid} 0 R ");
            }
            w.raw_stream(id, d.trim_end(), data, true);
        }
    }
}

/// A number for a PDF dictionary: up to 6 decimals, without trailing zeros.
/// `%.8f` without trailing zeros (pdftoepdf.cc's `stripzeros`).
fn fnum(x: f64) -> String {
    let s = format!("{x:.8}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.to_string() }
}

/// Embeds page `page` of a PDF file as form XObject `id`, as pdfTeX's
/// `write_epdf` does: its contents, with the resources they use copied over,
/// in the page's box, with a matrix only for a rotated page.
#[allow(clippy::too_many_arguments)]
fn write_pdf_page(w: &mut Writer, id: usize, data: &std::rc::Rc<Vec<u8>>, page: i32, bbox: [f64; 4], rotate: i64, attr: &str, copies: &mut PdfCopies) -> Result<(), String> {
    use crate::pdfread::{get, write_dict, write_obj, Obj, PdfFile};
    let f = PdfFile::open(data)?;
    let pages = f.pages();
    let p = pages.get(page as usize - 1).ok_or("no such page")?;
    // Objects are shared by every inclusion of the same file, as in pdfTeX.
    let file_key = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        data.hash(&mut h);
        h.finish() as usize
    };
    let mut queue: Vec<(u32, usize)> = Vec::new();
    let mut map = |n: u32, _g: u16, w: &mut Writer, queue: &mut Vec<(u32, usize)>| -> usize {
        *copies.entry((file_key, n)).or_insert_with(|| {
            let id = w.alloc();
            queue.push((n, id));
            id
        })
    };
    let [x1, y1, x2, y2] = bbox;
    let f8 = fnum;
    let m = match rotate {
        90 => Some([0.0, -1.0, 1.0, 0.0, x1 - y1, y1 + x2]),
        180 => Some([-1.0, 0.0, 0.0, -1.0, x1 + x2, y1 + y2]),
        270 => Some([0.0, 1.0, -1.0, 0.0, x1 + y2, y1 - x1]),
        _ => None,
    };
    let mut dict: Vec<u8> = Vec::new();
    let _ = write!(dict, "/Type /XObject /Subtype /Form {attr}/FormType 1 ");
    if let Some(m) = m {
        let _ = write!(dict, "/Matrix [{}] ", m.iter().map(|x| f8(*x)).collect::<Vec<_>>().join(" "));
    }
    let _ = write!(dict, "/BBox [{} {} {} {}] /Resources ", f8(x1), f8(y1), f8(x2), f8(y2));
    write_obj(&p.resources, &mut dict, &mut |n, g| map(n, g, w, &mut queue));
    if let Some(g) = get(&p.dict, "Group") {
        dict.extend_from_slice(b" /Group ");
        write_obj(g, &mut dict, &mut |n, gg| map(n, gg, w, &mut queue));
    }
    // The contents: one stream is copied as it is; several are decoded and joined.
    let contents = get(&p.dict, "Contents").map(|c| f.resolve(c)).unwrap_or(Obj::Null);
    let streams: Vec<Obj> = match contents {
        Obj::Array(v) => v.iter().map(|x| f.resolve(x)).collect(),
        o @ Obj::Stream(..) => vec![o],
        _ => vec![],
    };
    let mut body: Vec<u8> = Vec::new();
    if let [Obj::Stream(d, a, b)] = &streams[..] {
        let raw = &data[*a..*b];
        for k in ["Filter", "DecodeParms"] {
            if let Some(v) = get(d, k) {
                body.push(b' ');
                crate::pdfread::write_name(k.as_bytes(), &mut body);
                body.push(b' ');
                write_obj(&f.resolve(v), &mut body, &mut |n, g| map(n, g, w, &mut queue));
            }
        }
        w.begin(id);
        w.buf.extend_from_slice(b"<< ");
        w.buf.extend_from_slice(&dict);
        w.buf.extend_from_slice(&body);
        let _ = IoWrite::write_fmt(&mut w.buf, format_args!(" /Length {} >>\nstream\n", raw.len()));
        w.buf.extend_from_slice(raw);
        w.buf.extend_from_slice(b"\nendstream\nendobj\n");
    } else {
        let mut content = Vec::new();
        for s in &streams {
            if let Obj::Stream(d, a, b) = s {
                content.extend_from_slice(&f.decode(d, &data[*a..*b])?);
                content.push(b'\n');
            }
        }
        let z = deflate(w.z.get_or_insert_with(|| flate2::Compress::new(flate2::Compression::default(), true)), &content);
        w.raw_stream(id, &String::from_utf8_lossy(&dict), &z, true);
    }
    // The objects the page's resources refer to, and the ones they refer to.
    while let Some((n, nid)) = queue.pop() {
        let o = f.get(n);
        let mut out = Vec::new();
        match &o {
            // A page reached from the resources (an annotation's /P, say) is not copied.
            Obj::Dict(d) if matches!(get(d, "Type"), Some(Obj::Name(t)) if t == b"Page" || t == b"Pages") => out.extend_from_slice(b"null"),
            Obj::Stream(d, a, b) => {
                let raw = data[*a..*b].to_vec();
                write_dict(d, &mut out, &mut |n, g| map(n, g, w, &mut queue), &["Length"]);
                out.truncate(out.len() - 2);
                let _ = write!(out, "/Length {} >>\nstream\n", raw.len());
                w.begin(nid);
                w.buf.extend_from_slice(&out);
                w.buf.extend_from_slice(&raw);
                w.buf.extend_from_slice(b"\nendstream\nendobj\n");
                continue;
            }
            _ => write_obj(&o, &mut out, &mut |n, g| map(n, g, w, &mut queue)),
        }
        // Everything written by `write_obj` is ASCII.
        w.obj(nid, &String::from_utf8_lossy(&out));
    }
    Ok(())
}

// ----------------------------------------------------------------------
// Shipping-time traversal

#[derive(Clone, Copy)]
struct GlueSet {
    sign: u8,
    order: u8,
    set: f64,
}

fn glue_step(b: GlueSet, g: &Glue, cur_glue: &mut f64, cur_g: &mut Scaled) -> Scaled {
    let mut d = g.width - *cur_g;
    if b.sign == STRETCHING {
        if g.stretch_order == b.order {
            *cur_glue += g.stretch as f64;
            *cur_g = vet(b.set * *cur_glue).round() as Scaled;
        }
    } else if b.sign == SHRINKING && g.shrink_order == b.order {
        *cur_glue -= g.shrink as f64;
        *cur_g = vet(b.set * *cur_glue).round() as Scaled;
    }
    d += *cur_g;
    d
}

/// What `walk_whatsits` meets: a whatsit with its position, or a character
/// of a font.
pub enum Visit<'a> {
    Whatsit(&'a mut Whatsit, Scaled, Scaled),
    /// A character, whose width the visitor returns.
    Char(u16, u16),
}

/// Visits the whatsits of a box being shipped, in the order `hlist_out` and
/// `vlist_out` meet them, with the position (h, v) where each is output, in
/// sp, for the box placed with its reference point at (h0, v0) (`v0` is the
/// baseline of an hbox and the top of a vbox plus its height, as in TeX).
/// Leader boxes are visited once. Characters are reported too, so that what
/// pdfTeX prints when a font is first used comes in order; the visitor
/// returns their widths (and 0 for whatsits).
pub fn walk_whatsits(n: &mut Node, h0: Scaled, v0: Scaled, f: &mut dyn FnMut(Visit) -> Scaled) {
    match n {
        Node::HList(b) => walk_h(b, h0, v0, f),
        Node::VList(b) => walk_v(b, h0, v0, f),
        _ => {}
    }
}

fn walk_h(b: &mut BoxNode, mut cur_h: Scaled, base_line: Scaled, f: &mut dyn FnMut(Visit) -> Scaled) {
    let (mut cur_g, mut cur_glue) = (0 as Scaled, 0.0f64);
    let gs = GlueSet { sign: b.glue_sign, order: b.glue_order, set: b.glue_set };
    for p in b.list.iter_mut() {
        match p {
            Node::HList(bx) => {
                if !bx.list.is_empty() {
                    let v = base_line + bx.shift;
                    walk_h(bx, cur_h, v, f);
                }
                cur_h += bx.width;
            }
            Node::VList(bx) => {
                if !bx.list.is_empty() {
                    let v = base_line + bx.shift;
                    walk_v(bx, cur_h, v, f);
                }
                cur_h += bx.width;
            }
            Node::Char { font, ch } | Node::Lig { font, ch, .. } => cur_h += f(Visit::Char(*font, *ch)),
            Node::Rule { width, .. } => cur_h += *width,
            Node::Whatsit(w) => {
                f(Visit::Whatsit(w, cur_h, base_line));
                if let Whatsit::PdfRefXForm { width, .. } | Whatsit::PdfRefXImage { width, .. } = w {
                    cur_h += *width;
                }
            }
            Node::Glue { glue: g, leader, .. } => {
                let d = glue_step(gs, g, &mut cur_glue, &mut cur_g);
                if let Some(l) = leader {
                    walk_whatsits(l, cur_h, base_line, f);
                }
                cur_h += d;
            }
            Node::Kern { width, .. } | Node::Math { width, .. } | Node::MarginKern { width, .. } => cur_h += *width,
            _ => {}
        }
    }
}

fn walk_v(b: &mut BoxNode, cur_h: Scaled, cur_v: Scaled, f: &mut dyn FnMut(Visit) -> Scaled) {
    let (mut cur_g, mut cur_glue) = (0 as Scaled, 0.0f64);
    let gs = GlueSet { sign: b.glue_sign, order: b.glue_order, set: b.glue_set };
    let left_edge = cur_h;
    let mut cur_v = cur_v - b.height;
    for p in b.list.iter_mut() {
        match p {
            Node::HList(bx) => {
                if bx.list.is_empty() {
                    cur_v += bx.height + bx.depth;
                } else {
                    cur_v += bx.height;
                    walk_h(bx, left_edge + bx.shift, cur_v, f);
                    cur_v += bx.depth;
                }
            }
            Node::VList(bx) => {
                if bx.list.is_empty() {
                    cur_v += bx.height + bx.depth;
                } else {
                    cur_v += bx.height;
                    walk_v(bx, left_edge + bx.shift, cur_v, f);
                    cur_v += bx.depth;
                }
            }
            Node::Rule { height, depth, .. } => cur_v += *height + *depth,
            Node::Whatsit(w) => {
                if let Whatsit::PdfRefXForm { height, depth, .. } | Whatsit::PdfRefXImage { height, depth, .. } = w {
                    let (ht, dp) = (*height, *depth);
                    cur_v += ht;
                    f(Visit::Whatsit(w, left_edge, cur_v));
                    cur_v += dp;
                } else {
                    f(Visit::Whatsit(w, left_edge, cur_v));
                }
            }
            Node::Glue { glue: g, leader, .. } => {
                let d = glue_step(gs, g, &mut cur_glue, &mut cur_g);
                if let Some(l) = leader {
                    walk_whatsits(l, left_edge, cur_v, f);
                }
                cur_v += d;
            }
            Node::Kern { width, .. } => cur_v += *width,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn font_map_index_reads_lines_from_the_file() {
        let dir = std::env::temp_dir().join(format!("itx-map-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.map");
        let text = b"% comment\ncmr10 CMR10 <cmr10.pfb\n\n  ptmr8r Times-Roman \"TeXBase1Encoding ReEncodeFont\" <8r.enc <utmr8a.pfb\nptmro8r Times-Roman \".167 SlantFont TeXBase1Encoding ReEncodeFont\" <8r.enc <utmr8a.pfb\ncmr10 Second <second.pfb";
        std::fs::write(&path, text).unwrap();
        let stamp = crate::snapshot::file_stamp(&path).unwrap();
        let built = super::FontMap::build(path.clone(), text.to_vec());
        let bytes = built.index_bytes(stamp);
        // A changed map makes the saved index stale.
        assert!(super::FontMap::from_index_bytes(path.clone(), &bytes, (stamp.0 + 1, stamp.1)).is_none());
        let cached = super::FontMap::from_index_bytes(path.clone(), &bytes, stamp).unwrap();
        for m in [&built, &cached] {
            let e = m.get("cmr10").unwrap();
            assert_eq!((e.ps_name.as_str(), e.pfb.as_deref()), ("CMR10", Some("cmr10.pfb")));
            let e = m.get("ptmro8r").unwrap();
            assert_eq!((e.enc.as_deref(), e.slant), (Some("8r.enc"), 0.167));
            assert_eq!(m.get("ptmr8r").unwrap().ps_name, "Times-Roman");
            assert!(m.get("cmr1").is_none() && m.get("comment").is_none());
        }
        // When another name with the same hash comes first, a scan finds the line:
        // give ptmr8r cmr10's hash and drop cmr10's own first entry.
        let mut m = super::FontMap::from_index_bytes(path.clone(), &bytes, stamp).unwrap();
        let h = super::name_hash(b"cmr10");
        m.index.iter_mut().filter(|e| e.0 == super::name_hash(b"ptmr8r")).for_each(|e| e.0 = h);
        m.index.retain(|e| e.0 != h || e.1 != 10);
        m.index.sort_unstable();
        assert_eq!(m.get("cmr10").unwrap().ps_name, "CMR10");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    use super::format_zoom;

    #[test]
    fn format_zoom_handles_zero_negative_and_fractional() {
        assert_eq!(format_zoom(None), "null");
        assert_eq!(format_zoom(Some(0)), "null");
        assert_eq!(format_zoom(Some(-1500)), "null");
        assert_eq!(format_zoom(Some(1000)), "1");
        assert_eq!(format_zoom(Some(1050)), "1.05");
        assert_eq!(format_zoom(Some(5)), "0.005");
        assert_eq!(format_zoom(Some(1250)), "1.25");
    }
}
