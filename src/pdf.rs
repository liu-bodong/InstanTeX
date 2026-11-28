//! PDF back end: walks shipped boxes the way `hlist_out`/`vlist_out` do
//! (tex.web §619–§637) and writes text, rules and embedded Type 1 fonts.

use crate::arith::{Scaled, NULL_FLAG};
use crate::files::FileFinder;
use crate::node::*;
use crate::page::ShippedPage;
use crate::tfm::Font;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::Write as IoWrite;
use std::path::PathBuf;

const SP_PER_BP: f64 = 65536.0 * 72.27 / 72.0;
const ONE_INCH: Scaled = 4736287;
/// pdfTeX's default page size when \pdfpagewidth/\pdfpageheight are zero: A4.
const A4_W: Scaled = 39158276; // 595.276bp
const A4_H: Scaled = 55380990; // 841.89bp

fn bp(s: Scaled) -> f64 {
    s as f64 / SP_PER_BP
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

struct MapEntry {
    ps_name: String,
    pfb: Option<String>,
}

fn load_map(finder: &FileFinder) -> HashMap<String, MapEntry> {
    let mut m = HashMap::new();
    let path = finder.find("pdftex.map", "", "fonts/map").or_else(|| {
        let p = PathBuf::from("/var/lib/texmf/fonts/map/pdftex/updmap/pdftex.map");
        p.is_file().then_some(p)
    });
    let Some(path) = path else { return m };
    let Ok(data) = std::fs::read_to_string(path) else { return m };
    for line in data.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('%') || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(tfm) = parts.next() else { continue };
        let mut ps_name = None;
        let mut pfb = None;
        let mut has_special = false;
        for p in parts {
            if let Some(f) = p.strip_prefix("<<").or_else(|| p.strip_prefix('<')).or_else(|| p.strip_prefix("<[")) {
                if f.ends_with(".pfb") || f.ends_with(".pfa") {
                    pfb = Some(f.to_string());
                } else if f.ends_with(".enc") {
                    has_special = true;
                }
            } else if p.starts_with('"') {
                has_special = true;
            } else if ps_name.is_none() && !p.chars().all(|c| c.is_ascii_digit()) {
                ps_name = Some(p.to_string());
            }
        }
        if has_special {
            continue; // re-encoded or transformed fonts are not supported yet
        }
        if let Some(ps) = ps_name {
            m.entry(tfm.to_string()).or_insert(MapEntry { ps_name: ps, pfb });
        }
    }
    m
}

struct Type1 {
    data: Vec<u8>,
    l1: usize,
    l2: usize,
    l3: usize,
    bbox: [i32; 4],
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

struct Writer {
    buf: Vec<u8>,
    offsets: Vec<usize>,
}

impl Writer {
    fn alloc(&mut self) -> usize {
        self.offsets.push(0);
        self.offsets.len()
    }
    fn begin(&mut self, id: usize) {
        self.offsets[id - 1] = self.buf.len();
        let _ = IoWrite::write_fmt(&mut self.buf, format_args!( "{id} 0 obj\n"));
    }
    fn obj(&mut self, id: usize, body: &str) {
        self.begin(id);
        self.buf.extend_from_slice(body.as_bytes());
        self.buf.extend_from_slice(b"\nendobj\n");
    }
    fn stream(&mut self, id: usize, dict: &str, data: &[u8], compress: bool) {
        let data = if compress { deflate(&mut flate2::Compress::new(flate2::Compression::fast(), true), data) } else { data.to_vec() };
        self.raw_stream(id, dict, &data, compress);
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

/// Per-page content-stream builder.
struct Out<'a> {
    fonts: &'a [Font],
    text: String,
    rules: String,
    cur_font: Option<usize>,
    in_tj: bool,
    /// PDF's idea of the current text x (bp), and the baseline y (bp) of the open run.
    pdf_x: f64,
    pdf_y: f64,
    used: &'a mut Vec<bool>,
    /// TeX origin in PDF coordinates (bp).
    ox: f64,
    oy: f64,
    specials: Vec<String>,
}

impl<'a> Out<'a> {
    fn x(&self, h: Scaled) -> f64 {
        self.ox + bp(h)
    }
    fn y(&self, v: Scaled) -> f64 {
        self.oy - bp(v)
    }

    fn close_tj(&mut self) {
        if self.in_tj {
            self.text.push_str(")]TJ\n");
            self.in_tj = false;
        }
    }

    fn char(&mut self, f: usize, c: u16, h: Scaled, v: Scaled) {
        let font = &self.fonts[f];
        let fs = bp(font.size);
        let (x, y) = (self.x(h), self.y(v));
        if self.cur_font != Some(f) {
            self.close_tj();
            let _ = write!(self.text, "/F{f} ");
            num(&mut self.text, fs);
            self.text.push_str(" Tf\n");
            self.cur_font = Some(f);
            self.used[f] = true;
            self.pdf_y = f64::NAN;
        }
        let adj = if fs > 0.0 { (self.pdf_x - x) * 1000.0 / fs } else { 0.0 };
        if self.in_tj && (self.pdf_y - y).abs() < 1e-6 && adj.abs() < 30000.0 {
            if adj.abs() >= 0.01 {
                self.text.push(')');
                num(&mut self.text, adj);
                self.text.push('(');
            }
        } else {
            self.close_tj();
            self.text.push_str("1 0 0 1 ");
            num(&mut self.text, x);
            self.text.push(' ');
            num(&mut self.text, y);
            self.text.push_str(" Tm [(");
            self.in_tj = true;
            self.pdf_y = y;
        }
        let b = c as u8;
        match b {
            b'(' | b')' | b'\\' => {
                self.text.push('\\');
                self.text.push(b as char);
            }
            32..=126 => self.text.push(b as char),
            _ => {
                let _ = write!(self.text, "\\{:03o}", b);
            }
        }
        // Advance by the width PDF will use (from /Widths, rounded like we write it).
        let w = font.char_width(c) as f64 / font.size.max(1) as f64 * 1000.0;
        let w = (w * 1000.0).round() / 1000.0;
        self.pdf_x = x + w * fs / 1000.0;
    }

    fn rule(&mut self, h: Scaled, v: Scaled, wd: Scaled, ht: Scaled) {
        // (h, v) is the bottom-left corner in TeX coordinates.
        let (x, y) = (self.x(h), self.y(v));
        num(&mut self.rules, x);
        self.rules.push(' ');
        num(&mut self.rules, y);
        self.rules.push(' ');
        num(&mut self.rules, bp(wd));
        self.rules.push(' ');
        num(&mut self.rules, bp(ht));
        self.rules.push_str(" re f\n");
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
                Node::Whatsit(Whatsit::Special { toks }) => {
                    let _ = toks;
                }
                Node::Glue { glue: g, subtype, leader } => {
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
                Node::Kern { width, .. } | Node::Math { width, .. } => cur_h += *width,
                _ => {}
            }
        }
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
                Node::Glue { glue: g, subtype, leader } => {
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
    }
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

/// Content stream for one page, plus the fonts it uses.
fn render_page(pg: &ShippedPage, fonts: &[Font]) -> (Vec<u8>, Vec<bool>) {
    let (_, ph) = page_size(pg);
    let mut used = vec![false; fonts.len()];
    let mut out = Out {
        fonts,
        text: String::with_capacity(8192),
        rules: String::new(),
        cur_font: None,
        in_tj: false,
        pdf_x: 0.0,
        pdf_y: f64::NAN,
        used: &mut used,
        ox: bp(ONE_INCH + pg.h_offset),
        oy: bp(ph) - bp(ONE_INCH + pg.v_offset),
        specials: Vec::new(),
    };
    match &*pg.b {
        Node::VList(b) => out.vlist_out(b, 0, b.height),
        Node::HList(b) => out.hlist_out(b, 0, b.height),
        _ => {}
    }
    out.close_tj();
    let mut content = String::with_capacity(out.text.len() + out.rules.len() + 16);
    if !out.rules.is_empty() {
        content.push_str("0 g\n");
        content.push_str(&out.rules);
    }
    if !out.text.is_empty() {
        content.push_str("BT\n");
        content.push_str(&out.text);
        content.push_str("ET\n");
    }
    (content.into_bytes(), used)
}

struct Shared<'a>(&'a [ShippedPage]);
// SAFETY: the page trees contain `Rc` token lists (marks, \special, \write). The
// back end only reads through shared references and never clones or drops an `Rc`,
// and the owning thread is blocked in `thread::scope` while the workers run, so no
// reference count is touched concurrently.
unsafe impl Sync for Shared<'_> {}

fn render_pages(pages: &[ShippedPage], fonts: &[Font], compress: bool) -> Vec<(Vec<u8>, Vec<bool>)> {
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).min(8);
    let work = |chunk: &[ShippedPage]| -> Vec<(Vec<u8>, Vec<bool>)> {
        let mut c = flate2::Compress::new(flate2::Compression::fast(), true);
        chunk
            .iter()
            .map(|pg| {
                let (data, used) = render_page(pg, fonts);
                (if compress { deflate(&mut c, &data) } else { data }, used)
            })
            .collect()
    };
    if threads <= 1 || pages.len() < 8 {
        return work(pages);
    }
    let shared = Shared(pages);
    let per = pages.len().div_ceil(threads);
    std::thread::scope(|s| {
        let shared = &shared;
        let handles: Vec<_> = (0..threads)
            .map(|t| {
                let lo = (t * per).min(shared.0.len());
                let hi = ((t + 1) * per).min(shared.0.len());
                s.spawn(move || work(&shared.0[lo..hi]))
            })
            .collect();
        handles.into_iter().flat_map(|h| h.join().unwrap()).collect()
    })
}

/// Writes all shipped pages as a PDF document.
pub fn write_pdf(pages: &[ShippedPage], fonts: &[Font], finder: &FileFinder, compress: bool) -> Vec<u8> {
    let mut w = Writer { buf: Vec::new(), offsets: Vec::new() };
    w.buf.extend_from_slice(b"%PDF-1.5\n%\xd0\xd4\xc5\xd8\n");
    let catalog = w.alloc();
    let pages_id = w.alloc();
    let font_ids: Vec<usize> = (0..fonts.len()).map(|_| w.alloc()).collect();
    // Page content streams are independent, so build and compress them in parallel.
    let rendered = render_pages(pages, fonts, compress);
    let mut used = vec![false; fonts.len()];
    let mut page_ids = Vec::new();
    for (pg, (data, u)) in pages.iter().zip(rendered) {
        for (a, b) in used.iter_mut().zip(u) {
            *a |= b;
        }
        let (pw, ph) = page_size(pg);
        let cid = w.alloc();
        w.raw_stream(cid, "", &data, compress);
        let pid = w.alloc();
        page_ids.push((pid, cid, pw, ph));
    }
    // Fonts
    let map = load_map(finder);
    let mut file_cache: HashMap<String, (usize, [i32; 4])> = HashMap::new();
    let mut font_res = String::from("/Font << ");
    for (f, font) in fonts.iter().enumerate() {
        if !used[f] {
            continue;
        }
        let name = String::from_utf8_lossy(&font.name).to_string();
        let _ = write!(font_res, "/F{f} {} 0 R ", font_ids[f]);
        let entry = map.get(&name);
        let ps = entry.map(|e| e.ps_name.clone()).unwrap_or_else(|| name.to_uppercase());
        let mut widths = String::new();
        for c in font.bc..=font.ec {
            let wd = if font.char_exists(c) { font.char_width(c) as f64 / font.size.max(1) as f64 * 1000.0 } else { 0.0 };
            num(&mut widths, wd);
            widths.push(' ');
        }
        let mut desc_ref = String::new();
        if let Some(pfb) = entry.and_then(|e| e.pfb.clone()) {
            let cached = if let Some(c) = file_cache.get(&pfb) {
                Some(*c)
            } else if let Some(path) = finder.find(&pfb, "", "fonts/type1") {
                match std::fs::read(&path).ok().and_then(|b| read_pfb(&b)) {
                    Some(t1) => {
                        let id = w.alloc();
                        w.stream(id, &format!("/Length1 {} /Length2 {} /Length3 {}", t1.l1, t1.l2, t1.l3), &t1.data, compress);
                        file_cache.insert(pfb.clone(), (id, t1.bbox));
                        Some((id, t1.bbox))
                    }
                    None => None,
                }
            } else {
                None
            };
            if let Some((ff, bb)) = cached {
                let did = w.alloc();
                w.obj(
                    did,
                    &format!(
                        "<< /Type /FontDescriptor /FontName /{ps} /Flags 4 /FontBBox [{} {} {} {}] /ItalicAngle 0 /Ascent {} /Descent {} /CapHeight {} /StemV 80 /FontFile {ff} 0 R >>",
                        bb[0], bb[1], bb[2], bb[3], bb[3], bb[1], bb[3]
                    ),
                );
                desc_ref = format!(" /FontDescriptor {did} 0 R");
            }
        }
        w.obj(
            font_ids[f],
            &format!("<< /Type /Font /Subtype /Type1 /BaseFont /{ps} /FirstChar {} /LastChar {} /Widths [{}]{desc_ref} >>", font.bc, font.ec, widths.trim_end()),
        );
    }
    for (f, used) in used.iter().enumerate() {
        if !used {
            // Unused allocated ids still need an object so the xref stays valid.
            w.obj(font_ids[f], "null");
        }
    }
    font_res.push_str(">>");
    let kids: Vec<String> = page_ids.iter().map(|(p, ..)| format!("{p} 0 R")).collect();
    for (pid, cid, pw, ph) in &page_ids {
        let mut mb = String::new();
        mb.push_str("[0 0 ");
        num(&mut mb, bp(*pw));
        mb.push(' ');
        num(&mut mb, bp(*ph));
        mb.push(']');
        w.obj(*pid, &format!("<< /Type /Page /Parent {pages_id} 0 R /MediaBox {mb} /Resources << {font_res} /ProcSet [/PDF /Text] >> /Contents {cid} 0 R >>"));
    }
    w.obj(pages_id, &format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids.join(" "), page_ids.len()));
    w.obj(catalog, &format!("<< /Type /Catalog /Pages {pages_id} 0 R >>"));
    let xref = w.buf.len();
    let _ = IoWrite::write_fmt(&mut w.buf, format_args!( "xref\n0 {}\n0000000000 65535 f \n", w.offsets.len() + 1));
    for o in &w.offsets {
        let _ = IoWrite::write_fmt(&mut w.buf, format_args!( "{:010} 00000 n \n", o));
    }
    let _ = IoWrite::write_fmt(&mut w.buf, format_args!( "trailer\n<< /Size {} /Root {catalog} 0 R /Info << /Producer (InstanTeX) >> >>\nstartxref\n{xref}\n%%EOF\n", w.offsets.len() + 1));
    w.buf
}
