//! pdfTeX's font expansion (\pdffontexpand, \pdfadjustspacing) and character
//! protrusion (\pdfprotrudechars), the two features microtype relies on.
//! Ported from pdftex.web; names follow the original.

use crate::arith::*;
use crate::engine::Engine;
use crate::node::*;
use crate::tfm::{EF_CODE, LP_CODE, RP_CODE};

/// pdfTeX's `divide_scaled`: `s/m` times `10^dd`, rounded.
pub fn divide_scaled(s: Scaled, m: Scaled, dd: i32) -> Scaled {
    let sign = if (s < 0) != (m < 0) { -1 } else { 1 };
    let (s, m) = (s.unsigned_abs() as i64, m.unsigned_abs() as i64);
    if m == 0 {
        return 0;
    }
    let mut q = s / m;
    let mut r = s % m;
    for _ in 0..dd {
        q = 10 * q + (10 * r) / m;
        r = (10 * r) % m;
    }
    if 2 * r >= m {
        q += 1;
    }
    sign * q as Scaled
}

/// pdfTeX's `ext_xn_over_d`: `x*n/d`, rounded, computed in floating point.
pub fn ext_xn_over_d(x: i32, n: i32, d: i32) -> i32 {
    let mut r = (x as f64) * (n as f64) / (d as f64);
    if r > f64::EPSILON {
        r += 0.5;
    } else {
        r -= 0.5;
    }
    r as i32
}

/// Line breaking's record of the expansion limits seen in a paragraph
/// (`max_stretch_ratio`, `max_shrink_ratio`, `cur_font_step`).
#[derive(Clone, Copy, Debug)]
pub struct ExpandPars {
    pub max_stretch_ratio: i32,
    pub max_shrink_ratio: i32,
    pub cur_font_step: i32,
}

impl Default for ExpandPars {
    fn default() -> Self {
        ExpandPars { max_stretch_ratio: -1, max_shrink_ratio: -1, cur_font_step: -1 }
    }
}

/// The font and character of a character or ligature node.
pub fn char_of(n: &Node) -> Option<(usize, u16)> {
    match n {
        Node::Char { font, ch } | Node::Lig { font, ch, .. } => Some((*font as usize, *ch)),
        _ => None,
    }
}

/// pdfTeX's `cp_skipable`: nodes skipped at the margins when looking for the
/// character to protrude.
pub fn cp_skipable(n: &Node) -> bool {
    match n {
        Node::Ins { .. } | Node::Mark { .. } | Node::Adjust { .. } | Node::Penalty(_) => true,
        Node::Whatsit(w) => !matches!(w, Whatsit::PdfRefXImage { .. } | Whatsit::PdfRefXForm { .. }),
        Node::Disc { pre, post, replace } => pre.is_empty() && post.is_empty() && *replace == 0,
        Node::Math { width, .. } => *width == 0,
        Node::Kern { width, subtype, .. } => *width == 0 || *subtype == NORMAL || *subtype == 3,
        // pdfTeX tests for the shared zero glue specification.
        Node::Glue { glue, .. } => glue.is_zero(),
        Node::HList(b) => b.width == 0 && b.height == 0 && b.depth == 0 && b.list.is_empty(),
        _ => false,
    }
}

/// pdfTeX's `find_protchar_left`: the first node from `list[start]` on that is not
/// skipable, looking inside nonempty hboxes; `d` also skips discardable items first.
pub fn find_protchar_left(list: &[Node], mut start: usize, d: bool) -> Option<&Node> {
    if start >= list.len() {
        return None;
    }
    if start + 1 < list.len() && matches!(&list[start], Node::HList(b) if b.width == 0 && b.height == 0 && b.depth == 0 && b.list.is_empty()) {
        // a paragraph that starts with \parindent=0pt
        start += 1;
    } else if d {
        while start + 1 < list.len() && !(list[start].is_char() || list[start].non_discardable()) {
            start += 1;
        }
    }
    // At the outer level the search stops at the last node even if it is skipable.
    fn scan(list: &[Node], i0: usize, outer: bool) -> Option<&Node> {
        let mut i = i0;
        while i < list.len() {
            let n = &list[i];
            if let Node::HList(b) = n {
                if !b.list.is_empty() {
                    if let Some(r) = scan(&b.list, 0, false) {
                        return Some(r);
                    }
                    if outer && i + 1 == list.len() {
                        return Some(n);
                    }
                    i += 1;
                    continue;
                }
            }
            if !cp_skipable(n) || (outer && i + 1 == list.len()) {
                return Some(n);
            }
            i += 1;
        }
        None
    }
    scan(list, start, true)
}

/// pdfTeX's `find_protchar_right`: the last node of `list[lo..=r]` that is not
/// skipable, looking inside nonempty hboxes.
pub fn find_protchar_right(list: &[Node], lo: usize, r: Option<usize>) -> Option<&Node> {
    let r = r?;
    fn scan(list: &[Node], lo: usize, r: usize, outer: bool) -> Option<&Node> {
        let mut i = r as isize;
        while i >= lo as isize {
            let n = &list[i as usize];
            if let Node::HList(b) = n {
                if !b.list.is_empty() {
                    if let Some(x) = scan(&b.list, 0, b.list.len() - 1, false) {
                        return Some(x);
                    }
                    if outer && i as usize == lo {
                        return Some(n);
                    }
                    i -= 1;
                    continue;
                }
            }
            if !cp_skipable(n) || (outer && i as usize == lo) {
                return Some(n);
            }
            i -= 1;
        }
        None
    }
    scan(list, lo, r, true)
}

impl Engine {
    /// The font whose \lpcode, \rpcode and \efcode apply to `f`: an expanded
    /// font shares them with its base font.
    pub fn code_font(&self, f: usize) -> usize {
        let b = self.fonts[f].ex.blink;
        if b != 0 {
            b
        } else {
            f
        }
    }

    pub fn pdf_code(&self, f: usize, k: usize, c: u16) -> i32 {
        self.fonts[self.code_font(f)].get_pdf_code(k, c as usize)
    }

    /// pdfTeX's `read_expand_font` (\pdffontexpand).
    pub fn read_expand_font(&mut self) {
        self.scan_font_ident();
        let f = self.cur_val as usize;
        if f == 0 {
            return self.pdf_error("font expansion", "invalid font identifier");
        }
        if self.fonts[f].ex.blink != 0 {
            return self.pdf_error("font expansion", "\\pdffontexpand cannot be used this way (the base font has been expanded)");
        }
        self.scan_optional_equals();
        self.scan_int();
        let mut stretch_limit = self.cur_val.clamp(0, 1000);
        self.scan_int();
        let mut shrink_limit = self.cur_val.clamp(0, 500);
        self.scan_int();
        let font_step = self.cur_val.clamp(0, 100);
        if font_step == 0 {
            return self.pdf_error("font expansion", "invalid step");
        }
        stretch_limit -= stretch_limit % font_step;
        shrink_limit -= shrink_limit % font_step;
        if stretch_limit == 0 && shrink_limit == 0 {
            return self.pdf_error("font expansion", "invalid limit(s)");
        }
        let mut auto_expand = false;
        if self.scan_keyword("autoexpand") {
            auto_expand = true;
            self.scan_optional_space();
        }
        let ex = self.fonts[f].ex.clone();
        if ex.ratio != 0 {
            return self.pdf_error("font expansion", "this font has been expanded by another font so it cannot be used now");
        }
        if ex.step != 0 {
            if ex.step != font_step {
                return self.pdf_error("font expansion", "font has been expanded with different expansion step");
            }
            let ratio = |k: usize| self.fonts[k].ex.ratio;
            if (ex.stretch == 0 && stretch_limit != 0) || (ex.stretch != 0 && ratio(ex.stretch) != stretch_limit) {
                return self.pdf_error("font expansion", "font has been expanded with different stretch limit");
            }
            if (ex.shrink == 0 && shrink_limit != 0) || (ex.shrink != 0 && -ratio(ex.shrink) != shrink_limit) {
                return self.pdf_error("font expansion", "font has been expanded with different shrink limit");
            }
            if ex.auto != auto_expand {
                return self.pdf_error("font expansion", "font has been expanded with different auto expansion value");
            }
        } else {
            if self.fonts_shipped.contains(&(f as u16)) && self.fonts[f].vf.is_none() {
                self.pdf_warning("font expansion", "font should be expanded before its first use", true, true);
            }
            self.set_expand_params(f, auto_expand, stretch_limit, shrink_limit, font_step);
        }
    }

    fn set_expand_params(&mut self, f: usize, auto: bool, stretch_limit: i32, shrink_limit: i32, step: i32) {
        self.fonts[f].ex.step = step;
        self.fonts[f].ex.auto = auto;
        if stretch_limit > 0 {
            let k = self.get_expand_font(f, stretch_limit);
            self.fonts[f].ex.stretch = k;
        }
        if shrink_limit > 0 {
            let k = self.get_expand_font(f, -shrink_limit);
            self.fonts[f].ex.shrink = k;
        }
    }

    /// pdfTeX's `get_expand_font`: font `f` expanded by `e` thousandths, made if needed.
    fn get_expand_font(&mut self, f: usize, e: i32) -> usize {
        if let Some(&k) = self.fonts[f].ex.elink.iter().find(|&&k| self.fonts[k].ex.ratio == e) {
            return k;
        }
        let k = self.load_expand_font(f, e);
        // pdfTeX links the newest expansion first.
        if k != 0 {
            self.fonts[f].ex.elink.insert(0, k);
        }
        k
    }

    /// pdfTeX's `load_expand_font`: fonts that are not auto-expanded need TFM
    /// files such as `cmr10+20`. Returns 0 if there is none.
    fn load_expand_font(&mut self, f: usize, e: i32) -> usize {
        let mut name = self.fonts[f].name.clone();
        if e > 0 {
            name.push(b'+');
        }
        name.extend_from_slice(e.to_string().as_bytes());
        let size = self.fonts[f].size;
        let k = match (1..self.fonts.len()).find(|&k| self.fonts[k].name == name && self.fonts[k].size == size) {
            Some(k) => k,
            None if self.fonts[f].ex.auto => self.auto_expand_font(f, e, name),
            None => self.read_font_info(crate::token::NULL_CS, &name, size),
        };
        if k == 0 {
            return 0;
        }
        // copy_expand_params
        let base = self.fonts[f].ex.clone();
        let ex = &mut self.fonts[k].ex;
        ex.ratio = e;
        ex.step = base.step;
        ex.auto = base.auto;
        ex.blink = f;
        k
    }

    /// pdfTeX's `auto_expand_font`: a copy of `f` with widths, italic
    /// corrections and kerns scaled by `1000+e` thousandths.
    fn auto_expand_font(&mut self, f: usize, e: i32, name: Vec<u8>) -> usize {
        let mut k = self.fonts[f].clone();
        k.name = name;
        k.used = false;
        k.pdf_codes = Default::default();
        k.ex = Default::default();
        for w in k.width.iter_mut().chain(k.italic.iter_mut()).chain(k.kern.iter_mut()) {
            *w = round_xn_over_d(*w, 1000 + e, 1000);
        }
        self.fonts.push(k);
        let p = self.font_paths[f].clone();
        self.font_paths.push(p);
        self.fonts.len() - 1
    }

    /// pdfTeX's `fix_expand_value`: the multiple of the step nearest to `e`, within the limits.
    fn fix_expand_value(&self, f: usize, e: i32) -> i32 {
        if e == 0 {
            return 0;
        }
        let ex = &self.fonts[f].ex;
        let (mut e, neg, max) = if e < 0 { (-e, true, -self.fonts[ex.shrink].ex.ratio) } else { (e, false, self.fonts[ex.stretch].ex.ratio) };
        if e > max {
            e = max;
        } else if e % ex.step > 0 {
            e = ex.step * round_xn_over_d(e, 1, ex.step);
        }
        if neg {
            -e
        } else {
            e
        }
    }

    /// pdfTeX's `expand_font`.
    fn expand_font(&mut self, f: usize, e: i32) -> usize {
        if e == 0 {
            return f;
        }
        let e = self.fix_expand_value(f, e);
        if e == 0 {
            return f;
        }
        self.get_expand_font(f, e)
    }

    /// pdfTeX's `check_expand_pars`: whether `f` takes part in expansion; errors
    /// if fonts in one paragraph disagree.
    pub fn check_expand_pars(&mut self, p: &mut ExpandPars, f: usize) -> bool {
        let ex = &self.fonts[f].ex;
        if ex.step == 0 || (ex.stretch == 0 && ex.shrink == 0) {
            return false;
        }
        let (step, st, sh) = (ex.step, ex.stretch, ex.shrink);
        if p.cur_font_step < 0 {
            p.cur_font_step = step;
        } else if p.cur_font_step != step {
            self.pdf_error("font expansion", "using fonts with different step of expansion in one paragraph is not allowed");
        }
        if st != 0 {
            let r = self.fonts[st].ex.ratio;
            if p.max_stretch_ratio < 0 {
                p.max_stretch_ratio = r;
            } else if p.max_stretch_ratio != r {
                self.pdf_error("font expansion", "using fonts with different limit of expansion in one paragraph is not allowed");
            }
        }
        if sh != 0 {
            let r = -self.fonts[sh].ex.ratio;
            if p.max_shrink_ratio < 0 {
                p.max_shrink_ratio = r;
            } else if p.max_shrink_ratio != r {
                self.pdf_error("font expansion", "using fonts with different limit of expansion in one paragraph is not allowed");
            }
        }
        true
    }

    pub fn char_stretch(&self, f: usize, c: u16) -> Scaled {
        let k = self.fonts[f].ex.stretch;
        let ef = self.pdf_code(f, EF_CODE, c);
        if k != 0 && ef > 0 {
            let dw = self.fonts[k].char_width(c) - self.fonts[f].char_width(c);
            if dw > 0 {
                return round_xn_over_d(dw, ef, 1000);
            }
        }
        0
    }

    pub fn char_shrink(&self, f: usize, c: u16) -> Scaled {
        let k = self.fonts[f].ex.shrink;
        let ef = self.pdf_code(f, EF_CODE, c);
        if k != 0 && ef > 0 {
            let dw = self.fonts[f].char_width(c) - self.fonts[k].char_width(c);
            if dw > 0 {
                return round_xn_over_d(dw, ef, 1000);
            }
        }
        0
    }

    /// pdfTeX's `kern_stretch` and `kern_shrink` for the font kern `list[i]`:
    /// how much it changes in the stretched (shrunk) font, when it sits between
    /// two characters of the same font.
    pub fn kern_stretch_shrink(&self, list: &[Node], i: usize) -> (Scaled, Scaled) {
        let Node::Kern { width, .. } = list[i] else { return (0, 0) };
        if i == 0 || i + 1 >= list.len() {
            return (0, 0);
        }
        let (Some((fl, cl)), Some((fr, cr))) = (char_of(&list[i - 1]), char_of(&list[i + 1])) else { return (0, 0) };
        if fl != fr {
            return (0, 0);
        }
        let ex = &self.fonts[fl].ex;
        let ef = self.pdf_code(fl, EF_CODE, cl);
        let st = if ex.stretch != 0 { round_xn_over_d(self.fonts[ex.stretch].get_kern(cl, cr) - width, ef, 1000) } else { 0 };
        let sh = if ex.shrink != 0 { round_xn_over_d(width - self.fonts[ex.shrink].get_kern(cl, cr), ef, 1000) } else { 0 };
        (st, sh)
    }

    /// pdfTeX's `do_subst_font` for one character: the font to use for `c` of
    /// font `f` when the line is expanded by `ratio` thousandths of the limit.
    fn subst_font(&mut self, f: usize, c: u16, ratio: i32) -> usize {
        let ef = self.pdf_code(f, EF_CODE, c);
        if ef == 0 {
            return f;
        }
        let ex = &self.fonts[f].ex;
        if ex.stretch != 0 && ratio > 0 {
            let lim = self.fonts[ex.stretch].ex.ratio;
            self.expand_font(f, ext_xn_over_d(ratio * ef, lim, 1000000))
        } else if ex.shrink != 0 && ratio < 0 {
            let lim = -self.fonts[ex.shrink].ex.ratio;
            self.expand_font(f, ext_xn_over_d(ratio * ef, lim, 1000000))
        } else {
            f
        }
    }

    /// pdfTeX's `do_subst_font`.
    pub fn do_subst_font(&mut self, n: &mut Node, ratio: i32) {
        match n {
            Node::Char { font, ch } | Node::Lig { font, ch, .. } => {
                *font = self.subst_font(*font as usize, *ch, ratio) as u16;
            }
            Node::Disc { pre, post, .. } => {
                for m in pre.iter_mut().chain(post.iter_mut()) {
                    if matches!(m, Node::Char { .. } | Node::Lig { .. }) {
                        self.do_subst_font(m, ratio);
                    }
                }
            }
            _ => {}
        }
    }

    /// pdfTeX's `char_pw`: how far the character of `n` protrudes into the
    /// left (`left`) or right margin.
    pub fn char_pw(&self, n: Option<&Node>, left: bool) -> Scaled {
        let Some((f, c)) = n.and_then(char_of) else { return 0 };
        let code = self.pdf_code(f, if left { LP_CODE } else { RP_CODE }, c);
        if code == 0 {
            return 0;
        }
        round_xn_over_d(self.fonts[f].param(6), code, 1000)
    }

    /// pdfTeX's `new_margin_kern`.
    pub fn new_margin_kern(&self, w: Scaled, n: &Node, left: bool) -> Node {
        let (f, c) = char_of(n).unwrap_or((0, 0));
        Node::MarginKern { width: w, left, font: f as u16, ch: c }
    }

    /// pdfTeX's `hpack` with `cal_expand_ratio`: packs a line of a paragraph,
    /// first choosing how much to expand its fonts.
    pub fn hpack_expand(&mut self, mut list: Vec<Node>, w: Scaled) -> BoxNode {
        let mut x: Scaled = 0;
        let mut stretch = [0 as Scaled; 4];
        let mut shrink = [0 as Scaled; 4];
        let (mut font_stretch, mut font_shrink) = (0, 0);
        for (i, n) in list.iter().enumerate() {
            match n {
                Node::Char { font, ch } | Node::Lig { font, ch, .. } => {
                    let f = *font as usize;
                    font_stretch += self.char_stretch(f, *ch);
                    font_shrink += self.char_shrink(f, *ch);
                    x += self.fonts[f].char_width(*ch);
                }
                Node::HList(b) | Node::VList(b) => x += b.width,
                Node::Unset(u) => x += u.b.width,
                Node::Rule { width, .. } | Node::Math { width, .. } | Node::MarginKern { width, .. } => x += *width,
                Node::Kern { width, subtype, .. } => {
                    if *subtype == NORMAL {
                        let (st, sh) = self.kern_stretch_shrink(&list, i);
                        font_stretch += st;
                        font_shrink += sh;
                    }
                    x += *width;
                }
                Node::Glue { glue: g, .. } => {
                    x += g.width;
                    stretch[g.stretch_order as usize] += g.stretch;
                    shrink[g.shrink_order as usize] += g.shrink;
                }
                Node::Whatsit(wt) => {
                    if let Some((ww, _, _)) = wt.ref_dims() {
                        x += ww;
                    }
                }
                _ => {}
            }
        }
        // Margin kerns of auto-expanded fonts do not change with expansion.
        let excess = w - x;
        let order = |t: &[Scaled; 4]| (1..4).rev().find(|&o| t[o] != 0).unwrap_or(0);
        let mut ratio = 0;
        if excess > 0 && order(&stretch) == 0 && font_stretch > 0 {
            ratio = divide_scaled(excess, font_stretch, 3);
        } else if excess < 0 && order(&shrink) == 0 && font_shrink > 0 {
            ratio = divide_scaled(excess, font_shrink, 3);
        }
        if ratio != 0 {
            let ratio = ratio.clamp(-1000, 1000);
            for n in list.iter_mut() {
                if matches!(n, Node::Char { .. } | Node::Lig { .. } | Node::Disc { .. }) {
                    self.do_subst_font(n, ratio);
                }
            }
        }
        self.hpack(list, w, crate::maincontrol::EXACTLY)
    }
}
