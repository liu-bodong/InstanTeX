//! SyncTeX output (`--synctex`): the `JOB.synctex.gz` file that the
//! `synctex` tool and PDF viewers read to map between source lines and
//! places on the pages, in the format pdfTeX writes (SyncTeX version 1).
//!
//! Boxes, glue, kerns and math nodes remember where in the input they were
//! made (`src`, stamped by `Engine::tail_append`); when a page is shipped,
//! its boxes are walked and each such node becomes a record with its
//! position, in sp from the top left corner of the page.

use crate::arith::Scaled;
use crate::node::{BoxNode, Glue, Node, Whatsit, SHRINKING, STRETCHING};
use std::fmt::Write as _;
use std::io::Write as _;

/// Packs a source tag (from 1) and a line into a node's `src`.
pub fn pack(tag: u32, line: i32) -> u32 {
    (tag.min(0xFFF) << 20) | (line.clamp(0, 0xFFFFF) as u32)
}

fn unpack(src: u32) -> (u32, u32) {
    (src >> 20, src & 0xFFFFF)
}

#[derive(Clone, Debug, Default)]
pub struct SyncTex {
    /// The records of the pages shipped so far.
    content: String,
    count: usize,
}

struct Walk<'a> {
    out: &'a mut String,
    fonts: &'a [crate::tfm::Font],
    count: usize,
    /// The tag and line of the last record, used by the `x` records that
    /// follow runs of characters (pdfTeX's `synctex_current`).
    cur: u32,
}

impl Walk<'_> {
    fn rec(&mut self, kind: char, src: u32, h: Scaled, v: Scaled) {
        let src = if src == 0 { self.cur } else { src };
        self.cur = src;
        let (t, l) = unpack(src);
        let _ = write!(self.out, "{kind}{t},{l}:{h},{v}");
        self.count += 1;
    }
    fn boxed(&mut self, kind: char, b: &BoxNode, h: Scaled, v: Scaled) {
        self.rec(kind, b.src, h, v);
        let _ = writeln!(self.out, ":{},{},{}", b.width, b.height, b.depth);
    }

    fn hlist(&mut self, b: &BoxNode, mut cur_h: Scaled, base: Scaled) {
        if b.list.is_empty() {
            self.boxed('h', b, cur_h, base);
            return;
        }
        self.boxed('(', b, cur_h, base);
        let (mut cur_g, mut cur_glue) = (0 as Scaled, 0.0f64);
        let mut chars = false;
        for p in &b.list {
            let is_char = matches!(p, Node::Char { .. } | Node::Lig { .. });
            if chars && !is_char {
                self.rec('x', 0, cur_h, base);
                self.out.push('\n');
            }
            chars = is_char;
            match p {
                Node::Char { font, ch } | Node::Lig { font, ch, .. } => cur_h += self.fonts.get(*font as usize).map_or(0, |f| f.char_width(*ch)),
                Node::HList(bx) => {
                    self.hlist(bx, cur_h, base + bx.shift);
                    cur_h += bx.width;
                }
                Node::VList(bx) => {
                    self.vlist(bx, cur_h, base + bx.shift);
                    cur_h += bx.width;
                }
                Node::Rule { width, height, depth } => {
                    // pdfTeX records rules, glue and kerns where they end.
                    self.rec('r', 0, cur_h + *width, base);
                    let ht = if *height == crate::arith::NULL_FLAG { b.height } else { *height };
                    let dp = if *depth == crate::arith::NULL_FLAG { b.depth } else { *depth };
                    let _ = writeln!(self.out, ":{width},{ht},{dp}");
                    cur_h += *width;
                }
                Node::Whatsit(w) => {
                    if let Whatsit::PdfRefXForm { width, .. } | Whatsit::PdfRefXImage { width, .. } = w {
                        cur_h += *width;
                    }
                }
                Node::Glue { glue, src, .. } => {
                    cur_h += glue_step(b, glue, &mut cur_glue, &mut cur_g);
                    self.rec('g', *src, cur_h, base);
                    self.out.push('\n');
                }
                Node::Kern { width, src, subtype } => {
                    cur_h += *width;
                    // Font kerns are not recorded.
                    if *subtype != crate::node::NORMAL {
                        self.rec('k', *src, cur_h, base);
                        let _ = writeln!(self.out, ":{width}");
                    }
                }
                Node::MarginKern { width, .. } => cur_h += *width,
                Node::Math { width, src, .. } => {
                    self.rec('$', *src, cur_h, base);
                    self.out.push('\n');
                    cur_h += *width;
                }
                _ => {}
            }
        }
        if chars {
            self.rec('x', 0, cur_h, base);
            self.out.push('\n');
        }
        self.out.push_str(")\n");
    }

    fn vlist(&mut self, b: &BoxNode, cur_h: Scaled, base: Scaled) {
        if b.list.is_empty() {
            self.boxed('v', b, cur_h, base);
            return;
        }
        self.boxed('[', b, cur_h, base);
        let (mut cur_g, mut cur_glue) = (0 as Scaled, 0.0f64);
        let mut cur_v = base - b.height;
        for p in &b.list {
            match p {
                Node::HList(bx) => {
                    cur_v += bx.height;
                    self.hlist(bx, cur_h + bx.shift, cur_v);
                    cur_v += bx.depth;
                }
                Node::VList(bx) => {
                    cur_v += bx.height;
                    self.vlist(bx, cur_h + bx.shift, cur_v);
                    cur_v += bx.depth;
                }
                Node::Rule { height, depth, .. } => cur_v += *height + *depth,
                Node::Whatsit(Whatsit::PdfRefXForm { height, depth, .. } | Whatsit::PdfRefXImage { height, depth, .. }) => cur_v += *height + *depth,
                Node::Glue { glue, .. } => cur_v += glue_step(b, glue, &mut cur_glue, &mut cur_g),
                Node::Kern { width, .. } => cur_v += *width,
                _ => {}
            }
        }
        self.out.push_str("]\n");
    }
}

/// TeX's glue setting while shipping (as in `pdf.rs`).
fn glue_step(b: &BoxNode, g: &Glue, cur_glue: &mut f64, cur_g: &mut Scaled) -> Scaled {
    let vet = |x: f64| x.clamp(-1e9, 1e9);
    let mut d = g.width - *cur_g;
    if b.glue_sign == STRETCHING {
        if g.stretch_order == b.glue_order {
            *cur_glue += g.stretch as f64;
            *cur_g = vet(b.glue_set * *cur_glue).round() as Scaled;
        }
    } else if b.glue_sign == SHRINKING && g.shrink_order == b.glue_order {
        *cur_glue -= g.shrink as f64;
        *cur_g = vet(b.glue_set * *cur_glue).round() as Scaled;
    }
    d += *cur_g;
    d
}

impl SyncTex {
    /// Records page `n`, whose box has its top left corner at (`h`, `v`)
    /// (pdfTeX's 1in origin plus \hoffset and \voffset).
    pub fn sheet(&mut self, n: usize, p: &Node, h: Scaled, v: Scaled, fonts: &[crate::tfm::Font]) {
        let _ = writeln!(self.content, "{{{n}");
        let mut w = Walk { out: &mut self.content, fonts, count: 0, cur: 0 };
        match p {
            Node::HList(b) => w.hlist(b, h, v + b.height),
            Node::VList(b) => w.vlist(b, h, v + b.height),
            _ => {}
        }
        self.count += w.count;
        let _ = writeln!(self.content, "}}{n}");
    }

    /// The whole file, gzipped. `inputs` are the files read, by tag (from 1).
    pub fn finish(&self, inputs: &[String]) -> Vec<u8> {
        let mut s = String::from("SyncTeX Version:1\n");
        for (i, name) in inputs.iter().enumerate() {
            let _ = writeln!(s, "Input:{}:{name}", i + 1);
        }
        s.push_str("Output:pdf\nMagnification:1000\nUnit:1\nX Offset:0\nY Offset:0\nContent:\n");
        let _ = writeln!(s, "!{}", s.len());
        let mark = s.len();
        s.push_str(&self.content);
        let _ = writeln!(s, "!{}", s.len() - mark);
        let _ = writeln!(s, "Postamble:\nCount:{}", self.count);
        let _ = writeln!(s, "!{}", s.len() - mark);
        s.push_str("Post scriptum:\n");
        let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let _ = z.write_all(s.as_bytes());
        z.finish().unwrap_or_default()
    }
}
