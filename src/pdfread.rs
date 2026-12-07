//! Reading PDF files for \pdfximage: enough of the format to find a page,
//! its boxes, contents and resources, and to copy the objects they use into
//! the output (pdfTeX's `epdf.cc`, which uses xpdf for the same job).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io::Read as _;

pub type Dict = Vec<(Vec<u8>, Obj)>;

#[derive(Clone, Debug)]
pub enum Obj {
    Null,
    Bool(bool),
    /// A number, as written.
    Num(Vec<u8>),
    /// A name, without the slash, with `#xx` escapes decoded.
    Name(Vec<u8>),
    /// A string, with escapes decoded.
    Str(Vec<u8>),
    Array(Vec<Obj>),
    Dict(Dict),
    Ref(u32, u16),
    /// A stream: its dictionary and where its (encoded) data lies in the file.
    Stream(Dict, usize, usize),
}

impl Obj {
    pub fn num(&self) -> Option<f64> {
        match self {
            Obj::Num(n) => std::str::from_utf8(n).ok()?.parse().ok(),
            _ => None,
        }
    }
    pub fn dict(&self) -> Option<&Dict> {
        match self {
            Obj::Dict(d) | Obj::Stream(d, ..) => Some(d),
            _ => None,
        }
    }
}

pub fn get<'a>(d: &'a Dict, key: &str) -> Option<&'a Obj> {
    d.iter().find(|(k, _)| k == key.as_bytes()).map(|(_, v)| v)
}

fn is_white(c: u8) -> bool {
    matches!(c, 0 | 9 | 10 | 12 | 13 | 32)
}
fn is_delim(c: u8) -> bool {
    matches!(c, b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%')
}

struct Lexer<'a> {
    s: &'a [u8],
    pos: usize,
}

#[derive(Debug, PartialEq)]
enum Tok {
    Num(Vec<u8>),
    Name(Vec<u8>),
    Str(Vec<u8>),
    Word(Vec<u8>),
    DictStart,
    DictEnd,
    ArrStart,
    ArrEnd,
    Eof,
}

impl<'a> Lexer<'a> {
    fn skip_white(&mut self) {
        while self.pos < self.s.len() {
            let c = self.s[self.pos];
            if is_white(c) {
                self.pos += 1;
            } else if c == b'%' {
                while self.pos < self.s.len() && self.s[self.pos] != b'\n' && self.s[self.pos] != b'\r' {
                    self.pos += 1;
                }
            } else {
                break;
            }
        }
    }

    fn next(&mut self) -> Tok {
        self.skip_white();
        let s = self.s;
        let Some(&c) = s.get(self.pos) else { return Tok::Eof };
        self.pos += 1;
        match c {
            b'[' => Tok::ArrStart,
            b']' => Tok::ArrEnd,
            b'<' if s.get(self.pos) == Some(&b'<') => {
                self.pos += 1;
                Tok::DictStart
            }
            b'>' if s.get(self.pos) == Some(&b'>') => {
                self.pos += 1;
                Tok::DictEnd
            }
            b'<' => {
                let mut out = Vec::new();
                let mut hi: Option<u8> = None;
                while let Some(&c) = s.get(self.pos) {
                    self.pos += 1;
                    if c == b'>' {
                        break;
                    }
                    let Some(v) = (c as char).to_digit(16) else { continue };
                    match hi.take() {
                        Some(h) => out.push(h << 4 | v as u8),
                        None => hi = Some(v as u8),
                    }
                }
                if let Some(h) = hi {
                    out.push(h << 4);
                }
                Tok::Str(out)
            }
            b'(' => {
                let mut out = Vec::new();
                let mut depth = 1;
                while let Some(&c) = s.get(self.pos) {
                    self.pos += 1;
                    match c {
                        b'(' => {
                            depth += 1;
                            out.push(c);
                        }
                        b')' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                            out.push(c);
                        }
                        b'\\' => {
                            let Some(&e) = s.get(self.pos) else { break };
                            self.pos += 1;
                            match e {
                                b'n' => out.push(b'\n'),
                                b'r' => out.push(b'\r'),
                                b't' => out.push(b'\t'),
                                b'b' => out.push(8),
                                b'f' => out.push(12),
                                b'\r' => {
                                    if s.get(self.pos) == Some(&b'\n') {
                                        self.pos += 1;
                                    }
                                }
                                b'\n' => {}
                                b'0'..=b'7' => {
                                    let mut v = (e - b'0') as u32;
                                    for _ in 0..2 {
                                        match s.get(self.pos) {
                                            Some(&d @ b'0'..=b'7') => {
                                                v = v * 8 + (d - b'0') as u32;
                                                self.pos += 1;
                                            }
                                            _ => break,
                                        }
                                    }
                                    out.push(v as u8);
                                }
                                _ => out.push(e),
                            }
                        }
                        _ => out.push(c),
                    }
                }
                Tok::Str(out)
            }
            b'/' => {
                let mut out = Vec::new();
                while let Some(&c) = s.get(self.pos) {
                    if is_white(c) || is_delim(c) {
                        break;
                    }
                    self.pos += 1;
                    if c == b'#' && self.pos + 1 < s.len() {
                        if let Ok(v) = u8::from_str_radix(std::str::from_utf8(&s[self.pos..self.pos + 2]).unwrap_or("x"), 16) {
                            out.push(v);
                            self.pos += 2;
                            continue;
                        }
                    }
                    out.push(c);
                }
                Tok::Name(out)
            }
            _ => {
                let start = self.pos - 1;
                while let Some(&c) = s.get(self.pos) {
                    if is_white(c) || is_delim(c) {
                        break;
                    }
                    self.pos += 1;
                }
                let w = s[start..self.pos].to_vec();
                if w.first().is_some_and(|c| c.is_ascii_digit() || matches!(c, b'+' | b'-' | b'.')) {
                    Tok::Num(w)
                } else {
                    Tok::Word(w)
                }
            }
        }
    }

    fn peek(&mut self) -> Tok {
        let p = self.pos;
        let t = self.next();
        self.pos = p;
        t
    }

    /// An integer at the current position, if there is one.
    fn int(&mut self) -> Option<i64> {
        match self.next() {
            Tok::Num(n) => std::str::from_utf8(&n).ok()?.parse().ok(),
            _ => None,
        }
    }
}

fn parse_int(n: &[u8]) -> Option<i64> {
    std::str::from_utf8(n).ok()?.parse().ok()
}

/// Parses one object; `R` references are recognized after two integers.
fn parse_obj(lx: &mut Lexer, depth: usize) -> Result<Obj, String> {
    if depth > 200 {
        return Err("objects nested too deeply".into());
    }
    match lx.next() {
        Tok::Num(n) => {
            if parse_int(&n).is_some_and(|v| v >= 0) {
                let p = lx.pos;
                if let Tok::Num(g) = lx.next() {
                    if let (Some(num), Some(gen)) = (parse_int(&n), parse_int(&g)) {
                        if lx.next() == Tok::Word(b"R".to_vec()) {
                            return Ok(Obj::Ref(num as u32, gen as u16));
                        }
                    }
                }
                lx.pos = p;
            }
            Ok(Obj::Num(n))
        }
        Tok::Name(n) => Ok(Obj::Name(n)),
        Tok::Str(s) => Ok(Obj::Str(s)),
        Tok::Word(w) => match &w[..] {
            b"true" => Ok(Obj::Bool(true)),
            b"false" => Ok(Obj::Bool(false)),
            b"null" => Ok(Obj::Null),
            _ => Err(format!("unexpected '{}'", String::from_utf8_lossy(&w))),
        },
        Tok::ArrStart => {
            let mut v = Vec::new();
            loop {
                match lx.peek() {
                    Tok::ArrEnd => {
                        lx.next();
                        return Ok(Obj::Array(v));
                    }
                    Tok::Eof => return Err("unterminated array".into()),
                    _ => v.push(parse_obj(lx, depth + 1)?),
                }
            }
        }
        Tok::DictStart => {
            let mut d = Vec::new();
            loop {
                match lx.next() {
                    Tok::DictEnd => return Ok(Obj::Dict(d)),
                    Tok::Name(k) => {
                        if lx.peek() == Tok::DictEnd {
                            continue;
                        }
                        let v = parse_obj(lx, depth + 1)?;
                        d.push((k, v));
                    }
                    Tok::Eof => return Err("unterminated dictionary".into()),
                    t => return Err(format!("bad dictionary key {t:?}")),
                }
            }
        }
        t => Err(format!("unexpected {t:?}")),
    }
}

#[derive(Clone, Copy, Debug)]
enum Loc {
    Offset(usize),
    InStream(u32, usize),
}

pub struct PdfFile<'a> {
    pub data: &'a [u8],
    xref: HashMap<u32, Loc>,
    pub trailer: Dict,
    cache: RefCell<HashMap<u32, Obj>>,
    objstm: RefCell<HashMap<u32, (Vec<u8>, Vec<(u32, usize)>)>>,
}

/// A page with the attributes it inherits.
pub struct Page {
    pub dict: Dict,
    pub media: [f64; 4],
    pub crop: Option<[f64; 4]>,
    pub boxes: HashMap<&'static str, [f64; 4]>,
    pub rotate: i64,
    pub resources: Obj,
}

impl<'a> PdfFile<'a> {
    pub fn open(data: &'a [u8]) -> Result<PdfFile<'a>, String> {
        let mut f = PdfFile { data, xref: HashMap::new(), trailer: Vec::new(), cache: RefCell::new(HashMap::new()), objstm: RefCell::new(HashMap::new()) };
        if f.read_xref().is_err() || get(&f.trailer, "Root").is_none() {
            f.xref.clear();
            f.trailer.clear();
            f.scan_objects();
        }
        if get(&f.trailer, "Root").is_none() {
            return Err("PDF file has no document catalog".into());
        }
        Ok(f)
    }

    /// The PDF version from the header, such as (1, 5).
    pub fn version(&self) -> (u32, u32) {
        let h = &self.data[..self.data.len().min(16)];
        let s = String::from_utf8_lossy(h);
        let v = s.strip_prefix("%PDF-").unwrap_or("1.4");
        let mut it = v.split(|c: char| !c.is_ascii_digit());
        (it.next().and_then(|x| x.parse().ok()).unwrap_or(1), it.next().and_then(|x| x.parse().ok()).unwrap_or(4))
    }

    fn read_xref(&mut self) -> Result<(), String> {
        let tail_start = self.data.len().saturating_sub(2048);
        let tail = &self.data[tail_start..];
        let at = tail.windows(9).rposition(|w| w == b"startxref").ok_or("no startxref")?;
        let mut lx = Lexer { s: self.data, pos: tail_start + at + 9 };
        let mut off = lx.int().ok_or("bad startxref")? as usize;
        let mut seen = HashSet::new();
        let mut first = true;
        while seen.insert(off) {
            let trailer = self.read_xref_section(off)?;
            if let Some(Obj::Num(n)) = get(&trailer, "XRefStm") {
                if let Some(o) = parse_int(n) {
                    let _ = self.read_xref_section(o as usize);
                }
            }
            let prev = get(&trailer, "Prev").and_then(|p| p.num());
            if first {
                self.trailer = trailer;
                first = false;
            }
            match prev {
                Some(p) => off = p as usize,
                None => break,
            }
        }
        Ok(())
    }

    fn read_xref_section(&mut self, off: usize) -> Result<Dict, String> {
        if off >= self.data.len() {
            return Err("xref offset out of range".into());
        }
        let mut lx = Lexer { s: self.data, pos: off };
        if lx.peek() == Tok::Word(b"xref".to_vec()) {
            lx.next();
            loop {
                match lx.peek() {
                    Tok::Word(w) if w == b"trailer" => {
                        lx.next();
                        return match parse_obj(&mut lx, 0)? {
                            Obj::Dict(d) => Ok(d),
                            _ => Err("bad trailer".into()),
                        };
                    }
                    Tok::Num(_) => {}
                    _ => return Err("bad xref table".into()),
                }
                let start = lx.int().ok_or("bad xref")? as u32;
                let count = lx.int().ok_or("bad xref")? as u32;
                for i in 0..count {
                    let o = lx.int().ok_or("bad xref entry")?;
                    let _gen = lx.int().ok_or("bad xref entry")?;
                    let kind = lx.next();
                    if kind == Tok::Word(b"n".to_vec()) && o > 0 {
                        self.xref.entry(start + i).or_insert(Loc::Offset(o as usize));
                    }
                }
            }
        }
        // An xref stream: `N G obj << /Type /XRef ... >> stream`.
        let (num, obj) = self.parse_indirect(off)?;
        let Obj::Stream(d, a, b) = obj else { return Err("xref stream expected".into()) };
        let _ = num;
        let data = self.decode(&d, &self.data[a..b])?;
        let w: Vec<usize> = match get(&d, "W") {
            Some(Obj::Array(v)) => v.iter().map(|x| x.num().unwrap_or(0.0) as usize).collect(),
            _ => return Err("xref stream without /W".into()),
        };
        if w.len() < 3 {
            return Err("bad /W".into());
        }
        let size = get(&d, "Size").and_then(|x| x.num()).unwrap_or(0.0) as u32;
        let index: Vec<u32> = match get(&d, "Index") {
            Some(Obj::Array(v)) => v.iter().map(|x| x.num().unwrap_or(0.0) as u32).collect(),
            _ => vec![0, size],
        };
        let rec = w[0] + w[1] + w[2];
        let field = |b: &[u8]| b.iter().fold(0usize, |a, &c| a << 8 | c as usize);
        let mut p = 0;
        for pair in index.chunks(2) {
            if pair.len() < 2 {
                break;
            }
            for i in 0..pair[1] {
                if p + rec > data.len() {
                    break;
                }
                let t = if w[0] == 0 { 1 } else { field(&data[p..p + w[0]]) };
                let f2 = field(&data[p + w[0]..p + w[0] + w[1]]);
                let f3 = field(&data[p + w[0] + w[1]..p + rec]);
                p += rec;
                let loc = match t {
                    1 => Loc::Offset(f2),
                    2 => Loc::InStream(f2 as u32, f3),
                    _ => continue,
                };
                self.xref.entry(pair[0] + i).or_insert(loc);
            }
        }
        Ok(d)
    }

    /// Rebuilds the cross-reference table of a damaged file by looking for
    /// `N G obj` at the start of lines, as PDF viewers do.
    fn scan_objects(&mut self) {
        let s = self.data;
        let mut i = 0;
        while i < s.len() {
            if (i == 0 || s[i - 1] == b'\n' || s[i - 1] == b'\r') && s[i].is_ascii_digit() {
                let mut lx = Lexer { s, pos: i };
                if let (Some(n), Some(_), Tok::Word(w)) = (lx.int(), lx.int(), lx.next()) {
                    if w == b"obj" && n > 0 {
                        self.xref.insert(n as u32, Loc::Offset(i));
                    }
                }
            }
            if s[i..].starts_with(b"trailer") {
                let mut lx = Lexer { s, pos: i + 7 };
                if let Ok(Obj::Dict(d)) = parse_obj(&mut lx, 0) {
                    if get(&d, "Root").is_some() {
                        self.trailer = d;
                    }
                }
            }
            i += 1;
        }
        if get(&self.trailer, "Root").is_none() {
            // Xref streams carry the trailer entries.
            let nums: Vec<u32> = self.xref.keys().copied().collect();
            for n in nums {
                if let Obj::Stream(d, ..) = self.get(n) {
                    if matches!(get(&d, "Type"), Some(Obj::Name(t)) if t == b"XRef") && get(&d, "Root").is_some() {
                        self.trailer = d;
                        break;
                    }
                }
            }
        }
    }

    /// Parses `N G obj ... endobj` at `off`.
    fn parse_indirect(&self, off: usize) -> Result<(u32, Obj), String> {
        let mut lx = Lexer { s: self.data, pos: off };
        let num = lx.int().ok_or("object number expected")? as u32;
        lx.int().ok_or("generation expected")?;
        if lx.next() != Tok::Word(b"obj".to_vec()) {
            return Err("obj expected".into());
        }
        let o = parse_obj(&mut lx, 0)?;
        let Obj::Dict(d) = o else { return Ok((num, o)) };
        if lx.peek() != Tok::Word(b"stream".to_vec()) {
            return Ok((num, Obj::Dict(d)));
        }
        lx.next();
        let s = self.data;
        let mut p = lx.pos;
        if s.get(p) == Some(&b'\r') {
            p += 1;
        }
        if s.get(p) == Some(&b'\n') {
            p += 1;
        }
        let len = match get(&d, "Length") {
            Some(Obj::Ref(n, _)) => {
                // The length is often an object of its own, written after the stream.
                if let Some(Loc::Offset(o)) = self.xref.get(n) {
                    self.parse_indirect(*o).ok().and_then(|(_, v)| v.num())
                } else {
                    None
                }
            }
            Some(o) => o.num(),
            None => None,
        };
        let end = match len {
            Some(l) if l >= 0.0 && p + l as usize <= s.len() && {
                let mut e = Lexer { s, pos: p + l as usize };
                e.next() == Tok::Word(b"endstream".to_vec())
            } => p + l as usize,
            _ => {
                let e = s[p..].windows(9).position(|w| w == b"endstream").map(|k| p + k).ok_or("unterminated stream")?;
                let mut e2 = e;
                if e2 > p && s[e2 - 1] == b'\n' {
                    e2 -= 1;
                }
                if e2 > p && s[e2 - 1] == b'\r' {
                    e2 -= 1;
                }
                e2
            }
        };
        Ok((num, Obj::Stream(d, p, end)))
    }

    /// The object numbered `n`, or null.
    pub fn get(&self, n: u32) -> Obj {
        if let Some(o) = self.cache.borrow().get(&n) {
            return o.clone();
        }
        let o = match self.xref.get(&n) {
            Some(Loc::Offset(off)) => self.parse_indirect(*off).map(|(_, o)| o).unwrap_or(Obj::Null),
            Some(Loc::InStream(s, i)) => self.from_objstm(*s, *i, n).unwrap_or(Obj::Null),
            None => Obj::Null,
        };
        self.cache.borrow_mut().insert(n, o.clone());
        o
    }

    fn from_objstm(&self, s: u32, i: usize, n: u32) -> Result<Obj, String> {
        if !self.objstm.borrow().contains_key(&s) {
            let Some(Loc::Offset(off)) = self.xref.get(&s) else { return Err("object stream missing".into()) };
            let (_, o) = self.parse_indirect(*off)?;
            let Obj::Stream(d, a, b) = o else { return Err("object stream expected".into()) };
            let data = self.decode(&d, &self.data[a..b])?;
            let count = get(&d, "N").and_then(|x| x.num()).unwrap_or(0.0) as usize;
            let first = get(&d, "First").and_then(|x| x.num()).unwrap_or(0.0) as usize;
            let mut lx = Lexer { s: &data, pos: 0 };
            let mut idx = Vec::new();
            for _ in 0..count {
                match (lx.int(), lx.int()) {
                    (Some(num), Some(o)) => idx.push((num as u32, first + o as usize)),
                    _ => break,
                }
            }
            self.objstm.borrow_mut().insert(s, (data, idx));
        }
        let map = self.objstm.borrow();
        let (data, idx) = &map[&s];
        let off = idx.get(i).filter(|(num, _)| *num == n).or_else(|| idx.iter().find(|(num, _)| *num == n)).ok_or("object not in its stream")?.1;
        let mut lx = Lexer { s: data, pos: off };
        parse_obj(&mut lx, 0)
    }

    /// Follows a reference.
    pub fn resolve(&self, o: &Obj) -> Obj {
        let mut o = o.clone();
        for _ in 0..32 {
            match o {
                Obj::Ref(n, _) => o = self.get(n),
                _ => return o,
            }
        }
        Obj::Null
    }

    /// Decodes a stream's data (FlateDecode with PNG or TIFF predictors).
    pub fn decode(&self, d: &Dict, raw: &[u8]) -> Result<Vec<u8>, String> {
        let filters: Vec<Vec<u8>> = match get(d, "Filter").map(|f| self.resolve(f)) {
            None | Some(Obj::Null) => vec![],
            Some(Obj::Name(n)) => vec![n],
            Some(Obj::Array(v)) => v.iter().filter_map(|x| if let Obj::Name(n) = self.resolve(x) { Some(n) } else { None }).collect(),
            _ => return Err("bad /Filter".into()),
        };
        let parms: Vec<Obj> = match get(d, "DecodeParms").map(|f| self.resolve(f)) {
            Some(Obj::Array(v)) => v.iter().map(|x| self.resolve(x)).collect(),
            Some(o) => vec![o],
            None => vec![],
        };
        let mut data = raw.to_vec();
        for (k, f) in filters.iter().enumerate() {
            match &f[..] {
                b"FlateDecode" | b"Fl" => {
                    let mut out = Vec::new();
                    let mut z = flate2::read::ZlibDecoder::new(&data[..]);
                    if z.read_to_end(&mut out).is_err() && out.is_empty() {
                        return Err("bad compressed data".into());
                    }
                    data = out;
                    if let Some(p) = parms.get(k).and_then(|p| p.dict().cloned()) {
                        data = unpredict(&p, data)?;
                    }
                }
                _ => return Err(format!("unsupported filter {}", String::from_utf8_lossy(f))),
            }
        }
        Ok(data)
    }

    pub fn catalog(&self) -> Dict {
        match get(&self.trailer, "Root").map(|r| self.resolve(r)) {
            Some(Obj::Dict(d)) => d,
            _ => Vec::new(),
        }
    }

    /// The pages in order, each with its inherited attributes.
    pub fn pages(&self) -> Vec<Page> {
        let mut out = Vec::new();
        let root = get(&self.catalog(), "Pages").cloned().unwrap_or(Obj::Null);
        let mut seen = HashSet::new();
        self.walk_pages(&root, &Vec::new(), &mut out, &mut seen, 0);
        out
    }

    fn walk_pages(&self, node: &Obj, inherited: &Dict, out: &mut Vec<Page>, seen: &mut HashSet<u32>, depth: usize) {
        if depth > 64 {
            return;
        }
        if let Obj::Ref(n, _) = node {
            if !seen.insert(*n) {
                return;
            }
        }
        let Some(d) = self.resolve(node).dict().cloned() else { return };
        let mut inh = inherited.clone();
        for k in ["Resources", "MediaBox", "CropBox", "Rotate"] {
            if let Some(v) = get(&d, k) {
                inh.retain(|(kk, _)| kk != k.as_bytes());
                inh.push((k.as_bytes().to_vec(), v.clone()));
            }
        }
        let is_pages = matches!(get(&d, "Type"), Some(Obj::Name(t)) if t == b"Pages") || get(&d, "Kids").is_some();
        if is_pages {
            if let Some(Obj::Array(kids)) = get(&d, "Kids").map(|k| self.resolve(k)) {
                for k in &kids {
                    self.walk_pages(k, &inh, out, seen, depth + 1);
                }
            }
            return;
        }
        let rect = |o: Option<&Obj>| -> Option<[f64; 4]> {
            let Obj::Array(v) = self.resolve(o?) else { return None };
            if v.len() != 4 {
                return None;
            }
            let n: Vec<f64> = v.iter().map(|x| self.resolve(x).num().unwrap_or(0.0)).collect();
            Some([n[0].min(n[2]), n[1].min(n[3]), n[0].max(n[2]), n[1].max(n[3])])
        };
        let media = rect(get(&inh, "MediaBox")).unwrap_or([0.0, 0.0, 612.0, 792.0]);
        let crop = rect(get(&inh, "CropBox"));
        let mut boxes = HashMap::new();
        for (k, name) in [("BleedBox", "bleedbox"), ("TrimBox", "trimbox"), ("ArtBox", "artbox")] {
            if let Some(r) = rect(get(&d, k)) {
                boxes.insert(name, r);
            }
        }
        let rotate = get(&inh, "Rotate").and_then(|r| self.resolve(r).num()).unwrap_or(0.0) as i64;
        let resources = get(&inh, "Resources").map(|r| self.resolve(r)).unwrap_or(Obj::Dict(Vec::new()));
        out.push(Page { dict: d, media, crop, boxes, rotate: rotate.rem_euclid(360), resources });
    }
}

impl Page {
    /// The box pdfTeX uses for `box` (`cropbox` unless named), clipped to the media box.
    pub fn bbox(&self, which: &str) -> [f64; 4] {
        let clip = |r: [f64; 4]| {
            let m = self.media;
            let c = [r[0].max(m[0]), r[1].max(m[1]), r[2].min(m[2]), r[3].min(m[3])];
            if c[0] < c[2] && c[1] < c[3] {
                c
            } else {
                m
            }
        };
        let crop = self.crop.map(clip).unwrap_or(self.media);
        match which {
            "mediabox" => self.media,
            "bleedbox" | "trimbox" | "artbox" => self.boxes.get(which).copied().map(clip).unwrap_or(crop),
            _ => crop,
        }
    }
}

fn unpredict(p: &Dict, data: Vec<u8>) -> Result<Vec<u8>, String> {
    let pred = get(p, "Predictor").and_then(|x| x.num()).unwrap_or(1.0) as i64;
    if pred < 10 {
        return Ok(data);
    }
    let colors = get(p, "Colors").and_then(|x| x.num()).unwrap_or(1.0) as usize;
    let bpc = get(p, "BitsPerComponent").and_then(|x| x.num()).unwrap_or(8.0) as usize;
    let cols = get(p, "Columns").and_then(|x| x.num()).unwrap_or(1.0) as usize;
    let bpp = (colors * bpc).div_ceil(8).max(1);
    let row = (colors * bpc * cols).div_ceil(8);
    let mut out = Vec::with_capacity(data.len());
    let mut prev = vec![0u8; row];
    for chunk in data.chunks(row + 1) {
        if chunk.len() < row + 1 {
            break;
        }
        let t = chunk[0];
        let mut cur = chunk[1..].to_vec();
        for i in 0..row {
            let a = if i >= bpp { cur[i - bpp] as i16 } else { 0 };
            let b = prev[i] as i16;
            let c = if i >= bpp { prev[i - bpp] as i16 } else { 0 };
            let add = match t {
                0 => 0,
                1 => a,
                2 => b,
                3 => (a + b) / 2,
                4 => {
                    let p = a + b - c;
                    let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
                    if pa <= pb && pa <= pc {
                        a
                    } else if pb <= pc {
                        b
                    } else {
                        c
                    }
                }
                _ => return Err("bad PNG predictor".into()),
            };
            cur[i] = cur[i].wrapping_add(add as u8);
        }
        out.extend_from_slice(&cur);
        prev = cur;
    }
    Ok(out)
}

/// Writes an object in PDF syntax, with references renumbered by `map`.
/// pdftoepdf.cc's `convertNumToPDF`: six decimals at most, rounded up from
/// half a millionth, without trailing zeros.
fn pdf_real(n: f64) -> String {
    const EPS: f64 = 0.5e-6;
    if n.abs() < EPS {
        return "0".into();
    }
    let mut out = String::new();
    let mut n = n;
    if n < 0.0 {
        out.push('-');
        n = -n;
    }
    n += EPS;
    let int = n.floor();
    out.push_str(&format!("{}", int as i64));
    let frac = ((n - int) * 1e6).floor() as i64;
    if frac != 0 {
        let digits = format!("{frac:06}");
        out.push('.');
        out.push_str(digits.trim_end_matches('0'));
    }
    out
}

/// Writes an object as pdftoepdf.cc's `copyObject` does.
pub fn write_obj(o: &Obj, out: &mut Vec<u8>, map: &mut dyn FnMut(u32, u16) -> usize) {
    match o {
        Obj::Null => out.extend_from_slice(b"null"),
        Obj::Bool(b) => out.extend_from_slice(if *b { b"true" } else { b"false" }),
        Obj::Num(n) => {
            let t = String::from_utf8_lossy(n);
            // Integers (that fit an int) as they are, reals rounded.
            match t.parse::<i32>() {
                Ok(i) if !t.contains('.') => out.extend_from_slice(i.to_string().as_bytes()),
                _ => match t.parse::<f64>() {
                    Ok(x) => out.extend_from_slice(pdf_real(x).as_bytes()),
                    Err(_) => out.extend_from_slice(n),
                },
            }
        }
        Obj::Name(n) => write_name(n, out),
        Obj::Str(s) => {
            if s.contains(&0) {
                out.push(b'<');
                for c in s {
                    out.extend_from_slice(format!("{c:02x}").as_bytes());
                }
                out.push(b'>');
            } else {
                out.push(b'(');
                for &c in s {
                    match c {
                        b'(' | b')' | b'\\' => out.extend_from_slice(&[b'\\', c]),
                        0..=0x1f | 0x80..=0xff => out.extend_from_slice(format!("\\{c:03o}").as_bytes()),
                        _ => out.push(c),
                    }
                }
                out.push(b')');
            }
        }
        Obj::Array(v) => {
            out.push(b'[');
            for x in v {
                if !matches!(x, Obj::Name(_)) {
                    out.push(b' ');
                }
                write_obj(x, out, map);
            }
            out.push(b']');
        }
        Obj::Dict(d) | Obj::Stream(d, ..) => write_dict(d, out, map, &[]),
        Obj::Ref(n, g) => {
            let id = map(*n, *g);
            out.extend_from_slice(format!("{id} 0 R").as_bytes());
        }
    }
}

/// pdftoepdf.cc's `copyName`.
pub fn write_name(n: &[u8], out: &mut Vec<u8>) {
    out.push(b'/');
    for &c in n {
        if c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'-' | b'+') {
            out.push(c);
        } else {
            out.extend_from_slice(format!("#{c:02X}").as_bytes());
        }
    }
}

/// Writes a dictionary without the keys in `skip`, one entry a line.
pub fn write_dict(d: &Dict, out: &mut Vec<u8>, map: &mut dyn FnMut(u32, u16) -> usize, skip: &[&str]) {
    out.extend_from_slice(b"<<\n");
    for (k, v) in d {
        if skip.iter().any(|s| s.as_bytes() == &k[..]) {
            continue;
        }
        write_name(k, out);
        out.push(b' ');
        write_obj(v, out, map);
        out.push(b'\n');
    }
    out.extend_from_slice(b">>");
}

/// Reads what \pdfximage needs to know about page `page` (from 1) of a PDF
/// file: the number of pages, and the chosen box and rotation of the page.
/// The page count, the page's box and rotation, the PDF version, and whether
/// the page has a transparency group.
pub fn page_info(data: &[u8], page: i32, which: &str) -> Result<(i32, [f64; 4], i64, (u32, u32), bool), String> {
    let f = PdfFile::open(data)?;
    let pages = f.pages();
    if pages.is_empty() {
        return Err("PDF inclusion: no pages in the file".into());
    }
    let Some(p) = pages.get((page.max(1) - 1) as usize) else {
        return Err(format!("PDF inclusion: required page does not exist <{}>", pages.len()));
    };
    Ok((pages.len() as i32, p.bbox(which), p.rotate, f.version(), get(&p.dict, "Group").is_some()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_objects() {
        let mut lx = Lexer { s: b"<< /A 1 0 R /B [1 2.5 (a\\(b\\)) <414>] /C#20d /x >>", pos: 0 };
        let o = parse_obj(&mut lx, 0).unwrap();
        let mut out = Vec::new();
        write_obj(&o, &mut out, &mut |n, _| n as usize + 10);
        // As pdfTeX copies objects: literal strings, a space before what is
        // not a name in arrays, one dictionary entry a line.
        assert_eq!(String::from_utf8(out).unwrap(), "<<\n/A 11 0 R\n/B [ 1 2.5 (a\\(b\\)) (A@)]\n/C#20d /x\n>>");
        let mut out = Vec::new();
        let mut lx = Lexer { s: b"[/a -0.0000001 3.14159265 -2.50 007 <00ff> (\xe9)]", pos: 0 };
        write_obj(&parse_obj(&mut lx, 0).unwrap(), &mut out, &mut |n, _| n as usize);
        assert_eq!(String::from_utf8(out).unwrap(), "[/a 0 3.141593 -2.5 7 <00ff> (\\351)]");
    }
}
