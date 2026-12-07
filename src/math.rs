//! Math mode: building math lists (tex.web §1136–§1206) and turning them
//! into horizontal lists (§699–§767, Appendix G of The TeXbook).

use crate::arith::*;
use crate::cmd::*;
use crate::engine::Engine;
use crate::eqtb::{dimen, glue, int, toks, Slot, Value};
use crate::input::{EVERY_DISPLAY_TEXT, EVERY_MATH_TEXT, EVERY_VBOX_TEXT};
use crate::maincontrol::{norm_min, ADDITIONAL, EXACTLY};
use crate::node::*;
use crate::tfm::*;
use crate::token::*;

const TEXT_SIZE: usize = 0;
const SCRIPT_SIZE: usize = 16;
const SCRIPT_SCRIPT_SIZE: usize = 32;
const TOTAL_MATHSY_PARAMS: usize = 22;
const TOTAL_MATHEX_PARAMS: usize = 13;
const VAR_CODE: i32 = 0o70000;

// fields of the tail noad that scan_math can fill
pub const NUCLEUS: i32 = 1;
pub const SUPSCR: i32 = 2;
pub const SUBSCR: i32 = 3;

const ABOVE_CODE: u32 = 0;
const DELIMITED_CODE: u32 = 3;

/// Spacing between noad types (§764): row is the left type, column the right.
const MATH_SPACING: &[u8; 64] = b"02340001\
22*40001\
33**3**3\
44*04004\
00*00000\
02340001\
11*11111\
12341011";

fn cramped_style(s: u8) -> u8 {
    2 * (s / 2) + CRAMPED
}
fn sub_style(s: u8) -> u8 {
    2 * (s / 4) + SCRIPT_STYLE + CRAMPED
}
fn sup_style(s: u8) -> u8 {
    2 * (s / 4) + SCRIPT_STYLE + (s % 2)
}
fn num_style(s: u8) -> u8 {
    s + 2 - 2 * (s / 6)
}
fn denom_style(s: u8) -> u8 {
    2 * (s / 2) + CRAMPED + 2 - 2 * (s / 6)
}

/// The current style, size and math unit during mlist_to_hlist.
#[derive(Clone, Copy)]
struct M {
    style: u8,
    size: usize,
    mu: Scaled,
}

fn bx(n: &mut Node) -> &mut BoxNode {
    match n {
        Node::HList(b) | Node::VList(b) => b,
        _ => unreachable!("not a box"),
    }
}
fn bref(n: &Node) -> &BoxNode {
    match n {
        Node::HList(b) | Node::VList(b) => b,
        _ => unreachable!("not a box"),
    }
}
fn hbox(b: BoxNode) -> Node {
    Node::HList(Box::new(b))
}
fn vbox(b: BoxNode) -> Node {
    Node::VList(Box::new(b))
}
fn kern(w: Scaled) -> Node {
    Node::new_kern(w)
}
fn fraction_rule(t: Scaled) -> Node {
    Node::Rule { width: NULL_FLAG, height: t, depth: 0 }
}

/// The result of `fetch`: font, character and its char_info (null if missing).
struct Fetched {
    f: usize,
    c: u16,
    i: CharInfo,
}

impl Engine {
    // ------------------------------------------------------------------
    // Font parameters (§700–§703)

    fn fam_fnt(&self, k: usize) -> usize {
        self.eq.fam[k]
    }
    fn mathsy(&self, k: usize, size: usize) -> Scaled {
        self.fonts[self.fam_fnt(2 + size)].param(k)
    }
    fn mathex(&self, k: usize, size: usize) -> Scaled {
        self.fonts[self.fam_fnt(3 + size)].param(k)
    }
    fn math_x_height(&self, s: usize) -> Scaled {
        self.mathsy(5, s)
    }
    fn math_quad(&self, s: usize) -> Scaled {
        self.mathsy(6, s)
    }
    fn axis_height(&self, s: usize) -> Scaled {
        self.mathsy(22, s)
    }
    fn default_rule_thickness(&self, s: usize) -> Scaled {
        self.mathex(8, s)
    }

    fn set_size(&self, m: &mut M) {
        m.size = if m.style < SCRIPT_STYLE { TEXT_SIZE } else { 16 * ((m.style - TEXT_STYLE) / 2) as usize };
        let mut e = false;
        m.mu = x_over_n(self.math_quad(m.size), 18, &mut e).0;
    }

    fn new_m(&self, style: u8) -> M {
        let mut m = M { style, size: 0, mu: 0 };
        self.set_size(&mut m);
        m
    }

    // ------------------------------------------------------------------
    // Subroutines for math mode (§704–§718)

    fn overbar(&mut self, b: Node, k: Scaled, t: Scaled) -> Node {
        let list = vec![kern(t), fraction_rule(t), kern(k), b];
        vbox(self.vpack(list, 0, ADDITIONAL))
    }

    fn char_box(&self, f: usize, c: u16) -> BoxNode {
        let font = &self.fonts[f];
        BoxNode {
            width: font.char_width(c) + font.char_italic(c),
            height: font.char_height(c),
            depth: font.char_depth(c),
            list: vec![Node::Char { font: f as u16, ch: c }],
            ..BoxNode::default()
        }
    }

    fn height_plus_depth(&self, f: usize, c: u16) -> Scaled {
        self.fonts[f].char_height(c) + self.fonts[f].char_depth(c)
    }

    /// TeX's `var_delimiter` (§706).
    fn var_delimiter(&mut self, d: &Delim, s: usize, v: Scaled) -> Node {
        let mut f = 0usize;
        let mut c = 0u16;
        let mut w: Scaled = 0;
        let mut ext = false;
        let mut large_attempt = false;
        let mut z = d.small_fam as usize;
        let mut x = d.small_char as u16;
        'found: loop {
            if z != 0 || x != 0 {
                let mut zz = z + s + 16;
                loop {
                    zz -= 16;
                    let g = self.fam_fnt(zz);
                    if g != 0 {
                        let font = &self.fonts[g];
                        let mut y = x;
                        if y >= font.bc && y <= font.ec {
                            loop {
                                let q = font.char_info(y);
                                if q.exists() {
                                    if q.tag == EXT_TAG {
                                        f = g;
                                        c = y;
                                        ext = true;
                                        break 'found;
                                    }
                                    let u = font.char_height(y) + font.char_depth(y);
                                    if u > w {
                                        f = g;
                                        c = y;
                                        w = u;
                                        if u >= v {
                                            break 'found;
                                        }
                                    }
                                    if q.tag == LIST_TAG {
                                        y = q.remainder as u16;
                                        continue;
                                    }
                                }
                                break;
                            }
                        }
                    }
                    if zz < 16 {
                        break;
                    }
                }
            }
            if large_attempt {
                break;
            }
            large_attempt = true;
            z = d.large_fam as usize;
            x = d.large_char as u16;
        }
        let mut b: Node;
        if f != 0 {
            if ext {
                // §713: build an extensible character
                let r = self.fonts[f].exten[self.fonts[f].char_info(c).remainder as usize];
                let (top, mid, bot, rep) = (r[0] as u16, r[1] as u16, r[2] as u16, r[3] as u16);
                let mut bb = BoxNode::default();
                let u = self.height_plus_depth(f, rep);
                let mut w = 0;
                bb.width = self.fonts[f].char_width(rep) + self.fonts[f].char_italic(rep);
                if bot != 0 {
                    w += self.height_plus_depth(f, bot);
                }
                if mid != 0 {
                    w += self.height_plus_depth(f, mid);
                }
                if top != 0 {
                    w += self.height_plus_depth(f, top);
                }
                let mut n = 0;
                if u > 0 {
                    while w < v {
                        w += u;
                        n += 1;
                        if mid != 0 {
                            w += u;
                        }
                    }
                }
                let stack = |e: &Engine, bb: &mut BoxNode, ch: u16| {
                    let p = e.char_box(f, ch);
                    bb.height = p.height;
                    bb.list.insert(0, hbox(p));
                };
                if bot != 0 {
                    stack(self, &mut bb, bot);
                }
                for _ in 0..n {
                    stack(self, &mut bb, rep);
                }
                if mid != 0 {
                    stack(self, &mut bb, mid);
                    for _ in 0..n {
                        stack(self, &mut bb, rep);
                    }
                }
                if top != 0 {
                    stack(self, &mut bb, top);
                }
                bb.depth = w - bb.height;
                b = vbox(bb);
            } else {
                b = hbox(self.char_box(f, c));
            }
        } else {
            b = hbox(BoxNode { width: self.eq.dimen[dimen::NULL_DELIMITER_SPACE], ..BoxNode::default() });
        }
        let bb = bx(&mut b);
        bb.shift = half(bb.height - bb.depth) - self.axis_height(s);
        b
    }

    /// TeX's `rebox` (§715).
    fn rebox(&mut self, mut b: Node, w: Scaled) -> Node {
        if bref(&b).width != w && !bref(&b).list.is_empty() {
            if matches!(b, Node::VList(_)) {
                b = hbox(self.hpack(vec![b], 0, ADDITIONAL));
            }
            let bw = bref(&b).width;
            let mut p = std::mem::take(&mut bx(&mut b).list);
            if p.len() == 1 {
                if let Node::Char { font, ch } = p[0] {
                    let v = self.fonts[font as usize].char_width(ch);
                    if v != bw {
                        p.push(kern(bw - v));
                    }
                }
            }
            let mut list = Vec::with_capacity(p.len() + 2);
            list.push(Node::new_glue(Glue::SS));
            list.extend(p);
            list.push(Node::new_glue(Glue::SS));
            hbox(self.hpack(list, w, EXACTLY))
        } else {
            bx(&mut b).width = w;
            b
        }
    }

    /// TeX's `math_glue` (§716).
    fn math_glue(&self, g: &Glue, m: Scaled) -> Glue {
        let mut e = false;
        let (mut n, mut f) = x_over_n(m, 0o200000, &mut e);
        if f < 0 {
            n -= 1;
            f += 0o200000;
        }
        let mu_mult = |x: Scaled| {
            let mut e = false;
            let r = xn_over_d(x, f, 0o200000, &mut e).0;
            nx_plus_y(n, x, r, &mut e)
        };
        Glue {
            width: mu_mult(g.width),
            stretch: if g.stretch_order == NORMAL { mu_mult(g.stretch) } else { g.stretch },
            shrink: if g.shrink_order == NORMAL { mu_mult(g.shrink) } else { g.shrink },
            stretch_order: g.stretch_order,
            shrink_order: g.shrink_order,
            own_spec: true,
        }
    }

    // ------------------------------------------------------------------
    // Typesetting math formulas (§719–§767)

    /// TeX's `clean_box` (§720).
    fn clean_box(&mut self, p: &Field, s: u8) -> Node {
        let q: Vec<Node> = match p {
            Field::MathChar { .. } => {
                let n = Noad { kind: ORD_NOAD, nucleus: p.clone(), ..Noad::default() };
                self.mlist_to_hlist(vec![Node::Noad(Box::new(n))], s, false)
            }
            Field::SubBox(b) => vec![(**b).clone()],
            Field::SubMlist(l) => self.mlist_to_hlist(l.clone(), s, false),
            _ => vec![hbox(BoxNode::default())],
        };
        let clean = q.len() == 1 && matches!(&q[0], Node::HList(b) | Node::VList(b) if b.shift == 0);
        let mut x = if clean { q.into_iter().next().unwrap() } else { hbox(self.hpack(q, 0, ADDITIONAL)) };
        // §721: simplify a trivial box
        let l = &mut bx(&mut x).list;
        if l.len() == 2 && l[0].is_char() && matches!(l[1], Node::Kern { .. }) {
            l.pop();
        }
        x
    }

    /// TeX's `fetch` (§722): unpacks a math_char field.
    fn fetch(&mut self, a: &mut Field, size: usize) -> Fetched {
        let (fam, c) = match a {
            Field::MathChar { fam, ch } | Field::MathTextChar { fam, ch } => (*fam, *ch as u16),
            _ => return Fetched { f: 0, c: 0, i: CharInfo::default() },
        };
        let f = self.fam_fnt(fam as usize + size);
        if f == 0 {
            self.print_err("");
            self.print_size(size);
            self.print_char(b' ');
            self.print_int(fam as i64);
            self.print(" is undefined (character ");
            self.print_ch(c as u32);
            self.print_char(b')');
            self.help(&[
                "Somewhere in the math formula just ended, you used the",
                "stated character from an undefined font family. For example,",
                "plain TeX doesn't allow \\it or \\sl in subscripts. Proceed,",
                "and I'll try to forget that I needed that character.",
            ]);
            self.error();
            *a = Field::Empty;
            return Fetched { f, c, i: CharInfo::default() };
        }
        let i = self.fonts[f].char_info(c);
        if !i.exists() {
            self.char_warning(f, c as u32);
            *a = Field::Empty;
            return Fetched { f, c, i: CharInfo::default() };
        }
        Fetched { f, c, i }
    }

    fn italic_of(&self, f: usize, i: CharInfo) -> Scaled {
        self.fonts[f].italic[i.italic_index as usize]
    }

    /// TeX's `mlist_to_hlist` (§726).
    pub fn mlist_to_hlist(&mut self, mut list: Vec<Node>, style: u8, penalties: bool) -> Vec<Node> {
        let saved_adjust = self.adjust_tail.take();
        let saved_pre = self.pre_adjust_tail.take();
        let mut m = self.new_m(style);
        let mut q = 0usize;
        let mut r: Option<usize> = None;
        let mut r_type = OP_NOAD;
        let mut max_h: Scaled = 0;
        let mut max_d: Scaled = 0;
        enum Next {
            CheckDim,
            DoneNoad,
        }
        while q < list.len() {
            if self.stop_requested {
                break;
            }
            let mut delta: Scaled = 0;
            let next: Next;
            // §728: first-pass processing based on the type of q
            match &mut list[q] {
                Node::Style(s) => {
                    m.style = *s;
                    self.set_size(&mut m);
                    q += 1;
                    continue;
                }
                Node::Choice(_) => {
                    let Node::Choice(c) = std::mem::replace(&mut list[q], Node::Style(m.style)) else { unreachable!() };
                    let [d, t, s, ss] = *c;
                    let chosen = match m.style / 2 {
                        0 => d,
                        1 => t,
                        2 => s,
                        _ => ss,
                    };
                    list.splice(q + 1..q + 1, chosen);
                    q += 1;
                    continue;
                }
                Node::Ins { .. } | Node::Mark { .. } | Node::Adjust { .. } | Node::Whatsit(_) | Node::Penalty(_) | Node::Disc { .. } => {
                    q += 1;
                    continue;
                }
                Node::Rule { height, depth, .. } => {
                    max_h = max_h.max(*height);
                    max_d = max_d.max(*depth);
                    q += 1;
                    continue;
                }
                Node::Glue { glue: g, subtype, .. } => {
                    if *subtype == MU_GLUE {
                        *g = self.math_glue(g, m.mu);
                        *subtype = NORMAL;
                    } else if m.size != TEXT_SIZE && *subtype == COND_MATH_GLUE
                        && matches!(list.get(q + 1), Some(Node::Glue { .. } | Node::Kern { .. })) {
                            list.remove(q + 1);
                        }
                    q += 1;
                    continue;
                }
                Node::Kern { width, subtype, .. } => {
                    if *subtype == MU_GLUE {
                        let mut e = false;
                        let (mut n, mut f) = x_over_n(m.mu, 0o200000, &mut e);
                        if f < 0 {
                            n -= 1;
                            f += 0o200000;
                        }
                        let rr = xn_over_d(*width, f, 0o200000, &mut e).0;
                        *width = nx_plus_y(n, *width, rr, &mut e);
                        *subtype = EXPLICIT;
                    }
                    q += 1;
                    continue;
                }
                Node::Fraction(_) => {
                    let Node::Fraction(mut fr) = std::mem::replace(&mut list[q], Node::Penalty(0)) else { unreachable!() };
                    self.make_fraction(&mut fr, &m);
                    list[q] = Node::Fraction(fr);
                    next = Next::CheckDim;
                }
                Node::Noad(_) => {
                    // reswitch
                    let mut kind = if let Node::Noad(n) = &list[q] { n.kind } else { 0 };
                    if kind == BIN_NOAD && matches!(r_type, BIN_NOAD | OP_NOAD | REL_NOAD | OPEN_NOAD | PUNCT_NOAD | LEFT_NOAD) {
                        kind = ORD_NOAD;
                        if let Node::Noad(n) = &mut list[q] {
                            n.kind = ORD_NOAD;
                        }
                    }
                    if matches!(kind, REL_NOAD | CLOSE_NOAD | PUNCT_NOAD | RIGHT_NOAD) && r_type == BIN_NOAD {
                        if let Some(Node::Noad(rn)) = r.map(|i| &mut list[i]) {
                            rn.kind = ORD_NOAD;
                        }
                    }
                    if kind == RIGHT_NOAD || kind == LEFT_NOAD {
                        next = Next::DoneNoad;
                    } else {
                        if kind == ORD_NOAD {
                            self.make_ord(&mut list, q, &m);
                        }
                        let Node::Noad(mut n) = std::mem::replace(&mut list[q], Node::Penalty(0)) else { unreachable!() };
                        let mut convert = true;
                        match n.kind {
                            OP_NOAD => {
                                delta = self.make_op(&mut n, &m);
                                if n.subtype == LIMITS {
                                    convert = false;
                                }
                            }
                            RADICAL_NOAD => self.make_radical(&mut n, &m),
                            OVER_NOAD => {
                                let x = self.clean_box(&n.nucleus, cramped_style(m.style));
                                let t = self.default_rule_thickness(m.size);
                                n.nucleus = Field::SubBox(Box::new(self.overbar(x, 3 * t, t)));
                            }
                            UNDER_NOAD => self.make_under(&mut n, &m),
                            ACCENT_NOAD => self.make_math_accent(&mut n, &m),
                            VCENTER_NOAD => {
                                if let Field::SubBox(v) = &mut n.nucleus {
                                    if let Node::VList(b) = &mut **v {
                                        let delta = b.height + b.depth;
                                        b.height = self.axis_height(m.size) + half(delta);
                                        b.depth = delta - b.height;
                                    } else {
                                        self.confusion("vcenter");
                                    }
                                }
                            }
                            _ => {}
                        }
                        if convert {
                            self.convert_nucleus(&mut n, delta, &m);
                        }
                        list[q] = Node::Noad(n);
                        next = Next::CheckDim;
                    }
                }
                _ => {
                    self.confusion("mlist1");
                    break;
                }
            }
            if let Next::CheckDim = next {
                let nh = match &list[q] {
                    Node::Noad(n) => n.new_hlist.clone(),
                    Node::Fraction(f) => f.new_hlist.clone(),
                    _ => Vec::new(),
                };
                let z = self.hpack(nh, 0, ADDITIONAL);
                max_h = max_h.max(z.height);
                max_d = max_d.max(z.depth);
            }
            // done_with_noad
            r = Some(q);
            r_type = match &list[q] {
                Node::Noad(n) => n.kind,
                _ => FRACTION_NOAD,
            };
            if r_type == RIGHT_NOAD {
                // e-TeX: a \middle delimiter starts a new subformula
                r_type = LEFT_NOAD;
                m.style = style;
                self.set_size(&mut m);
            }
            q += 1;
        }
        if r_type == BIN_NOAD {
            if let Some(Node::Noad(rn)) = r.map(|i| &mut list[i]) {
                rn.kind = ORD_NOAD;
            }
        }
        // §760: second pass
        let mut out: Vec<Node> = Vec::with_capacity(list.len() * 2);
        let mut r_type: u8 = 0;
        m.style = style;
        self.set_size(&mut m);
        let n = list.len();
        let kinds: Vec<Option<u8>> = list
            .iter()
            .map(|x| match x {
                Node::Noad(n) => Some(n.kind),
                Node::Penalty(_) => Some(0),
                _ => None,
            })
            .collect();
        for (i, item) in list.into_iter().enumerate() {
            let mut t = ORD_NOAD;
            let mut pen = INF_PENALTY;
            let mut is_right = false;
            let hl: Vec<Node>;
            match item {
                Node::Noad(mut no) => {
                    match no.kind {
                        OP_NOAD | OPEN_NOAD | CLOSE_NOAD | PUNCT_NOAD | INNER_NOAD => t = no.kind,
                        BIN_NOAD => {
                            t = BIN_NOAD;
                            pen = self.eq.int[int::BIN_OP_PENALTY];
                        }
                        REL_NOAD => {
                            t = REL_NOAD;
                            pen = self.eq.int[int::REL_PENALTY];
                        }
                        LEFT_NOAD | RIGHT_NOAD => {
                            is_right = no.kind == RIGHT_NOAD;
                            t = self.make_left_right(&mut no, style, max_d, max_h)
                        }
                        _ => {}
                    }
                    hl = std::mem::take(&mut no.new_hlist);
                }
                Node::Fraction(mut f) => hl = std::mem::take(&mut f.new_hlist),
                Node::Style(s) => {
                    m.style = s;
                    self.set_size(&mut m);
                    continue;
                }
                Node::Whatsit(_) | Node::Penalty(_) | Node::Rule { .. } | Node::Disc { .. } | Node::Adjust { .. } | Node::Ins { .. } | Node::Mark { .. } | Node::Glue { .. } | Node::Kern { .. } => {
                    out.push(item);
                    continue;
                }
                _ => {
                    self.confusion("mlist3");
                    break;
                }
            }
            // §766: inter-element spacing
            if r_type > 0 {
                let ch = MATH_SPACING[((r_type - ORD_NOAD) * 8 + (t - ORD_NOAD)) as usize];
                let x = match ch {
                    b'0' => 0,
                    b'1' => {
                        if m.style < SCRIPT_STYLE {
                            glue::THIN_MU_SKIP
                        } else {
                            0
                        }
                    }
                    b'2' => glue::THIN_MU_SKIP,
                    b'3' => {
                        if m.style < SCRIPT_STYLE {
                            glue::MED_MU_SKIP
                        } else {
                            0
                        }
                    }
                    b'4' => {
                        if m.style < SCRIPT_STYLE {
                            glue::THICK_MU_SKIP
                        } else {
                            0
                        }
                    }
                    _ => {
                        self.confusion("mlist4");
                        0
                    }
                };
                if x != 0 {
                    let y = self.math_glue(&self.eq.glue[x].clone(), m.mu);
                    out.push(Node::Glue { glue: y, subtype: x as u8 + 1, leader: None, src: 0 });
                }
            }
            // §767
            out.extend(hl);
            if penalties && i + 1 < n && pen < INF_PENALTY {
                let nk = kinds[i + 1];
                if nk != Some(0) && nk != Some(REL_NOAD) {
                    out.push(Node::Penalty(pen));
                }
            }
            r_type = if is_right { OPEN_NOAD } else { t };
        }
        self.adjust_tail = saved_adjust;
        self.pre_adjust_tail = saved_pre;
        out
    }

    /// §754: convert the nucleus to an hlist and attach the scripts.
    fn convert_nucleus(&mut self, n: &mut Noad, mut delta: Scaled, m: &M) {
        let p: Vec<Node> = match &n.nucleus {
            Field::MathChar { .. } | Field::MathTextChar { .. } => {
                let mut nuc = std::mem::take(&mut n.nucleus);
                let ft = self.fetch(&mut nuc, m.size);
                let text = matches!(nuc, Field::MathTextChar { .. });
                n.nucleus = nuc;
                if ft.i.exists() {
                    delta = self.italic_of(ft.f, ft.i);
                    let mut p: Vec<Node> = self.new_character(ft.f, ft.c as u32).into_iter().collect();
                    if text && self.fonts[ft.f].param(2) != 0 {
                        delta = 0;
                    }
                    if n.subscr.is_empty() && delta != 0 {
                        p.push(kern(delta));
                        delta = 0;
                    }
                    p
                } else {
                    Vec::new()
                }
            }
            Field::Empty => Vec::new(),
            Field::SubBox(b) => vec![(**b).clone()],
            Field::SubMlist(l) => {
                let hl = self.mlist_to_hlist(l.clone(), m.style, false);
                vec![hbox(self.hpack(hl, 0, ADDITIONAL))]
            }
        };
        n.new_hlist = p;
        if n.subscr.is_empty() && n.supscr.is_empty() {
            return;
        }
        self.make_scripts(n, delta, m);
    }

    /// TeX's `make_ord` (§752): ligatures and kerns between adjacent math characters.
    fn make_ord(&mut self, list: &mut Vec<Node>, q: usize, m: &M) {
        'restart: loop {
            let (fam, ch) = match &list[q] {
                Node::Noad(n) if n.subscr.is_empty() && n.supscr.is_empty() => match n.nucleus {
                    Field::MathChar { fam, ch } => (fam, ch),
                    _ => return,
                },
                _ => return,
            };
            let next_ch = match list.get(q + 1) {
                Some(Node::Noad(p)) if p.kind >= ORD_NOAD && p.kind <= PUNCT_NOAD => match p.nucleus {
                    Field::MathChar { fam: f2, ch: c2 } if f2 == fam => c2,
                    _ => return,
                },
                _ => return,
            };
            let Node::Noad(nq) = &mut list[q] else { unreachable!() };
            nq.nucleus = Field::MathTextChar { fam, ch };
            let mut nuc = std::mem::take(&mut nq.nucleus);
            let ft = self.fetch(&mut nuc, m.size);
            if let Node::Noad(nq) = &mut list[q] {
                nq.nucleus = nuc;
            }
            if ft.i.tag != LIG_TAG {
                return;
            }
            let font = &self.fonts[ft.f];
            let mut a = font.lig_kern_start(ft.i);
            loop {
                let lk = font.lig_kern[a];
                if lk.next as u16 == next_ch as u16 && lk.skip <= STOP_FLAG {
                    if lk.op >= KERN_FLAG {
                        let k = font.kern_value(lk);
                        list.insert(q + 1, kern(k));
                        return;
                    }
                    let rem = lk.rem;
                    match lk.op {
                        1 | 5 => set_field_char(list, q, rem),
                        2 | 6 => set_field_char(list, q + 1, rem),
                        3 | 7 | 11 => {
                            let nucleus = if lk.op < 11 { Field::MathChar { fam, ch: rem } } else { Field::MathTextChar { fam, ch: rem } };
                            list.insert(q + 1, Node::Noad(Box::new(Noad { kind: ORD_NOAD, nucleus, ..Noad::default() })));
                        }
                        _ => {
                            let Node::Noad(p) = list.remove(q + 1) else { unreachable!() };
                            if let Node::Noad(nq) = &mut list[q] {
                                nq.subscr = p.subscr;
                                nq.supscr = p.supscr;
                            }
                            set_field_char(list, q, rem);
                        }
                    }
                    if lk.op > 3 {
                        return;
                    }
                    if let Node::Noad(nq) = &mut list[q] {
                        if let Field::MathTextChar { fam, ch } = nq.nucleus {
                            nq.nucleus = Field::MathChar { fam, ch };
                        }
                    }
                    continue 'restart;
                }
                if lk.skip >= STOP_FLAG {
                    return;
                }
                a += lk.skip as usize + 1;
            }
        }
    }

    /// TeX's `make_op` (§749).
    fn make_op(&mut self, n: &mut Noad, m: &M) -> Scaled {
        if n.subtype == NORMAL && m.style < TEXT_STYLE {
            n.subtype = LIMITS;
        }
        let delta;
        if matches!(n.nucleus, Field::MathChar { .. }) {
            let mut ft = self.fetch(&mut n.nucleus, m.size);
            if m.style < TEXT_STYLE && ft.i.tag == LIST_TAG {
                let c = ft.i.remainder as u16;
                let i = self.fonts[ft.f].char_info(c);
                if i.exists() {
                    ft.c = c;
                    ft.i = i;
                    if let Field::MathChar { ch, .. } = &mut n.nucleus {
                        *ch = c as u8;
                    }
                }
            }
            delta = self.italic_of(ft.f, ft.i);
            let mut x = self.clean_box(&n.nucleus, m.style);
            let has_sub = !n.subscr.is_empty();
            let axis = self.axis_height(m.size);
            let b = bx(&mut x);
            if has_sub && n.subtype != LIMITS {
                b.width -= delta;
            }
            b.shift = half(b.height - b.depth) - axis;
            n.nucleus = Field::SubBox(Box::new(x));
        } else {
            delta = 0;
        }
        if n.subtype == LIMITS {
            // §750
            let x = self.clean_box(&n.supscr, sup_style(m.style));
            let y = self.clean_box(&n.nucleus, m.style);
            let z = self.clean_box(&n.subscr, sub_style(m.style));
            let mut v = BoxNode { width: bref(&y).width, ..BoxNode::default() };
            v.width = v.width.max(bref(&x).width).max(bref(&z).width);
            let mut x = self.rebox(x, v.width);
            let y = self.rebox(y, v.width);
            let mut z = self.rebox(z, v.width);
            bx(&mut x).shift = half(delta);
            bx(&mut z).shift = -half(delta);
            v.height = bref(&y).height;
            v.depth = bref(&y).depth;
            let s = m.size;
            let mut list = Vec::new();
            if n.supscr.is_empty() {
                list.push(y);
            } else {
                let xb = bref(&x);
                let shift_up = (self.mathex(11, s) - xb.depth).max(self.mathex(9, s));
                let b5 = self.mathex(13, s);
                v.height += b5 + xb.height + xb.depth + shift_up;
                list.push(kern(b5));
                list.push(x);
                list.push(kern(shift_up));
                list.push(y);
            }
            if !n.subscr.is_empty() {
                let zb = bref(&z);
                let shift_down = (self.mathex(12, s) - zb.height).max(self.mathex(10, s));
                let b5 = self.mathex(13, s);
                v.depth += b5 + zb.height + zb.depth + shift_down;
                list.push(kern(shift_down));
                list.push(z);
                list.push(kern(b5));
            }
            v.list = list;
            n.new_hlist = vec![vbox(v)];
        }
        delta
    }

    fn make_under(&mut self, n: &mut Noad, m: &M) {
        let x = self.clean_box(&n.nucleus, m.style);
        let xh = bref(&x).height;
        let t = self.default_rule_thickness(m.size);
        let mut y = self.vpack(vec![x, kern(3 * t), fraction_rule(t)], 0, ADDITIONAL);
        let delta = y.height + y.depth + t;
        y.height = xh;
        y.depth = delta - y.height;
        n.nucleus = Field::SubBox(Box::new(vbox(y)));
    }

    fn make_radical(&mut self, n: &mut Noad, m: &M) {
        let x = self.clean_box(&n.nucleus, cramped_style(m.style));
        let t = self.default_rule_thickness(m.size);
        let mut clr = if m.style < TEXT_STYLE { t + self.math_x_height(m.size).abs() / 4 } else { t + t.abs() / 4 };
        let (xh, xd) = (bref(&x).height, bref(&x).depth);
        let mut y = self.var_delimiter(&n.delim.clone(), m.size, xh + xd + clr + t);
        let delta = bref(&y).depth - (xh + xd + clr);
        if delta > 0 {
            clr += half(delta);
        }
        bx(&mut y).shift = -(xh + clr);
        let yh = bref(&y).height;
        let ob = self.overbar(x, clr, yh);
        n.nucleus = Field::SubBox(Box::new(hbox(self.hpack(vec![y, ob], 0, ADDITIONAL))));
    }

    /// TeX's `make_math_accent` (§738).
    fn make_math_accent(&mut self, n: &mut Noad, m: &M) {
        let mut acc = Field::MathChar { fam: n.accent.0, ch: n.accent.1 };
        let ft = self.fetch(&mut acc, m.size);
        if !ft.i.exists() {
            return;
        }
        let (mut i, mut c, f) = (ft.i, ft.c, ft.f);
        // §741: the amount of skew
        let mut s: Scaled = 0;
        if matches!(n.nucleus, Field::MathChar { .. }) {
            let nf = self.fetch(&mut n.nucleus, m.size);
            if nf.i.tag == LIG_TAG {
                let font = &self.fonts[nf.f];
                let mut a = font.lig_kern_start(nf.i);
                loop {
                    let lk = font.lig_kern[a];
                    if lk.next as i32 == font.skew_char {
                        if lk.op >= KERN_FLAG && lk.skip <= STOP_FLAG {
                            s = font.kern_value(lk);
                        }
                        break;
                    }
                    if lk.skip >= STOP_FLAG {
                        break;
                    }
                    a += lk.skip as usize + 1;
                }
            }
        }
        let mut x = self.clean_box(&n.nucleus, cramped_style(m.style));
        let w = bref(&x).width;
        let mut h = bref(&x).height;
        // §740: switch to a larger accent if available
        loop {
            if i.tag != LIST_TAG {
                break;
            }
            let y = i.remainder as u16;
            i = self.fonts[f].char_info(y);
            if !i.exists() {
                break;
            }
            if self.fonts[f].width[i.width_index as usize] > w {
                break;
            }
            c = y;
        }
        let xh = self.fonts[f].param(5);
        let mut delta = if h < xh { h } else { xh };
        if (!n.supscr.is_empty() || !n.subscr.is_empty()) && matches!(n.nucleus, Field::MathChar { .. }) {
            // §742: swap the scripts into box x
            let inner = Noad {
                kind: ORD_NOAD,
                nucleus: std::mem::take(&mut n.nucleus),
                supscr: std::mem::take(&mut n.supscr),
                subscr: std::mem::take(&mut n.subscr),
                ..Noad::default()
            };
            n.nucleus = Field::SubMlist(vec![Node::Noad(Box::new(inner))]);
            x = self.clean_box(&n.nucleus, m.style);
            delta = delta + bref(&x).height - h;
            h = bref(&x).height;
        }
        let mut y = self.char_box(f, c);
        y.shift = s + half(w - y.width);
        y.width = 0;
        let xw = bref(&x).width;
        let mut yv = self.vpack(vec![hbox(y), kern(-delta), x], 0, ADDITIONAL);
        yv.width = xw;
        if yv.height < h {
            yv.list.insert(0, kern(h - yv.height));
            yv.height = h;
        }
        n.nucleus = Field::SubBox(Box::new(vbox(yv)));
    }

    /// TeX's `make_fraction` (§743).
    fn make_fraction(&mut self, q: &mut Fraction, m: &M) {
        let s = m.size;
        if q.thickness == DEFAULT_CODE {
            q.thickness = self.default_rule_thickness(s);
        }
        let x = self.clean_box(&q.numerator, num_style(m.style));
        let z = self.clean_box(&q.denominator, denom_style(m.style));
        let (x, z) = if bref(&x).width < bref(&z).width {
            let w = bref(&z).width;
            (self.rebox(x, w), z)
        } else {
            let w = bref(&x).width;
            (x, self.rebox(z, w))
        };
        let (mut shift_up, mut shift_down);
        if m.style < TEXT_STYLE {
            shift_up = self.mathsy(8, s);
            shift_down = self.mathsy(11, s);
        } else {
            shift_down = self.mathsy(12, s);
            shift_up = if q.thickness != 0 { self.mathsy(9, s) } else { self.mathsy(10, s) };
        }
        let (xh, xd, xw) = (bref(&x).height, bref(&x).depth, bref(&x).width);
        let (zh, zd) = (bref(&z).height, bref(&z).depth);
        let axis = self.axis_height(s);
        let mut delta = 0;
        if q.thickness == 0 {
            let t = self.default_rule_thickness(s);
            let clr = if m.style < TEXT_STYLE { 7 * t } else { 3 * t };
            let delta = half(clr - ((shift_up - xd) - (zh - shift_down)));
            if delta > 0 {
                shift_up += delta;
                shift_down += delta;
            }
        } else {
            let clr = if m.style < TEXT_STYLE { 3 * q.thickness } else { q.thickness };
            delta = half(q.thickness);
            let delta1 = clr - ((shift_up - xd) - (axis + delta));
            let delta2 = clr - ((axis - delta) - (zh - shift_down));
            if delta1 > 0 {
                shift_up += delta1;
            }
            if delta2 > 0 {
                shift_down += delta2;
            }
        }
        let mut v = BoxNode { height: shift_up + xh, depth: zd + shift_down, width: xw, ..BoxNode::default() };
        if q.thickness == 0 {
            v.list = vec![x, kern((shift_up - xd) - (zh - shift_down)), z];
        } else {
            v.list = vec![x, kern((shift_up - xd) - (axis + delta)), fraction_rule(q.thickness), kern((axis - delta) - (zh - shift_down)), z];
        }
        let delta = if m.style < TEXT_STYLE { self.mathsy(20, s) } else { self.mathsy(21, s) };
        let l = self.var_delimiter(&q.left.clone(), s, delta);
        let r = self.var_delimiter(&q.right.clone(), s, delta);
        q.new_hlist = vec![hbox(self.hpack(vec![l, vbox(v), r], 0, ADDITIONAL))];
    }

    /// TeX's `make_scripts` (§756).
    fn make_scripts(&mut self, q: &mut Noad, delta: Scaled, m: &M) {
        let s = m.size;
        let (mut shift_up, mut shift_down);
        if q.new_hlist.first().is_some_and(|p| p.is_char()) {
            shift_up = 0;
            shift_down = 0;
        } else {
            let z = self.hpack(q.new_hlist.clone(), 0, ADDITIONAL);
            let t = if m.style < SCRIPT_STYLE { SCRIPT_SIZE } else { SCRIPT_SCRIPT_SIZE };
            shift_up = z.height - self.mathsy(18, t);
            shift_down = z.depth + self.mathsy(19, t);
        }
        let script_space = self.eq.dimen[dimen::SCRIPT_SPACE];
        let mxh = self.math_x_height(s);
        let x: Node;
        if q.supscr.is_empty() {
            // §757
            let mut xx = self.clean_box(&q.subscr, sub_style(m.style));
            let b = bx(&mut xx);
            b.width += script_space;
            if shift_down < self.mathsy(16, s) {
                shift_down = self.mathsy(16, s);
            }
            let clr = b.height - (mxh * 4).abs() / 5;
            if shift_down < clr {
                shift_down = clr;
            }
            b.shift = shift_down;
            x = xx;
        } else {
            // §758
            let mut xx = self.clean_box(&q.supscr, sup_style(m.style));
            let clr = if m.style % 2 == 1 {
                self.mathsy(15, s)
            } else if m.style < TEXT_STYLE {
                self.mathsy(13, s)
            } else {
                self.mathsy(14, s)
            };
            {
                let b = bx(&mut xx);
                b.width += script_space;
                if shift_up < clr {
                    shift_up = clr;
                }
                let clr = b.depth + mxh.abs() / 4;
                if shift_up < clr {
                    shift_up = clr;
                }
            }
            if q.subscr.is_empty() {
                bx(&mut xx).shift = -shift_up;
                x = xx;
            } else {
                // §759
                let mut y = self.clean_box(&q.subscr, sub_style(m.style));
                bx(&mut y).width += script_space;
                if shift_down < self.mathsy(17, s) {
                    shift_down = self.mathsy(17, s);
                }
                let xd = bref(&xx).depth;
                let yh = bref(&y).height;
                let mut clr = 4 * self.default_rule_thickness(s) - ((shift_up - xd) - (yh - shift_down));
                if clr > 0 {
                    shift_down += clr;
                    clr = (mxh * 4).abs() / 5 - (shift_up - xd);
                    if clr > 0 {
                        shift_up += clr;
                        shift_down -= clr;
                    }
                }
                bx(&mut xx).shift = delta;
                let k = kern((shift_up - xd) - (yh - shift_down));
                let mut v = self.vpack(vec![xx, k, y], 0, ADDITIONAL);
                v.shift = shift_down;
                x = vbox(v);
            }
        }
        q.new_hlist.push(x);
    }

    /// TeX's `make_left_right` (§762).
    fn make_left_right(&mut self, q: &mut Noad, style: u8, max_d: Scaled, max_h: Scaled) -> u8 {
        let size = if style < SCRIPT_STYLE { TEXT_SIZE } else { 16 * ((style - TEXT_STYLE) / 2) as usize };
        let mut delta2 = max_d + self.axis_height(size);
        let mut delta1 = max_h + max_d - delta2;
        if delta2 > delta1 {
            delta1 = delta2;
        }
        let mut delta = (delta1 / 500) * self.eq.int[int::DELIMITER_FACTOR];
        delta2 = delta1 + delta1 - self.eq.dimen[dimen::DELIMITER_SHORTFALL];
        if delta < delta2 {
            delta = delta2;
        }
        q.new_hlist = vec![self.var_delimiter(&q.delim.clone(), size, delta)];
        q.kind - (LEFT_NOAD - OPEN_NOAD)
    }

    // ------------------------------------------------------------------
    // Building math lists (§1136–§1206)

    fn push_math(&mut self, c: u8) {
        self.push_nest();
        self.cur_list.mode = -MMODE;
        self.cur_list.incompleat = None;
        self.new_save_level(c);
    }

    fn go_into_ordinary_math(&mut self) {
        self.push_math(MATH_SHIFT_GROUP);
        self.eq_define(Slot::Int(int::CUR_FAM), Value::Int(-1), false);
        if let Some(t) = self.eq.toks[toks::EVERY_MATH].clone() {
            self.begin_token_list(t, EVERY_MATH_TEXT);
        }
    }

    /// TeX's `init_math` (§1138).
    pub fn init_math(&mut self) {
        self.get_token();
        if self.cur_cmd == MATH_SHIFT && self.mode() > 0 {
            self.go_into_display_math();
        } else {
            self.back_input();
            self.go_into_ordinary_math();
        }
    }

    /// §1145.
    fn go_into_display_math(&mut self) {
        let w: Scaled;
        if self.cur_list.list.is_empty() {
            self.pop_nest();
            w = -MAX_DIMEN;
        } else {
            self.line_break(true);
            w = self.display_line_width();
        }
        // §1149
        let (l, s);
        let pg = self.cur_list.prev_graf;
        if let Some(shape) = self.eq.par_shape.clone() {
            let n = shape.len() as i32;
            let k = if pg + 2 >= n { n } else { pg + 2 };
            let (ind, len) = shape[(k - 1) as usize];
            s = ind;
            l = len;
        } else {
            let hi = self.eq.dimen[dimen::HANG_INDENT];
            let ha = self.eq.int[int::HANG_AFTER];
            if hi != 0 && ((ha >= 0 && pg + 2 > ha) || (pg + 1 < -ha)) {
                l = self.eq.dimen[dimen::HSIZE] - hi.abs();
                s = if hi > 0 { hi } else { 0 };
            } else {
                l = self.eq.dimen[dimen::HSIZE];
                s = 0;
            }
        }
        self.push_math(MATH_SHIFT_GROUP);
        self.cur_list.mode = MMODE;
        self.eq_define(Slot::Int(int::CUR_FAM), Value::Int(-1), false);
        self.eq_define(Slot::Dimen(dimen::PRE_DISPLAY_SIZE), Value::Int(w), false);
        self.eq_define(Slot::Dimen(dimen::DISPLAY_WIDTH), Value::Int(l), false);
        self.eq_define(Slot::Dimen(dimen::DISPLAY_INDENT), Value::Int(s), false);
        if let Some(t) = self.eq.toks[toks::EVERY_DISPLAY].clone() {
            self.begin_token_list(t, EVERY_DISPLAY_TEXT);
        }
        if self.nest.len() == 1 {
            self.build_page();
        }
    }

    /// §1146: the natural width of the last line before a display, plus two ems.
    fn display_line_width(&self) -> Scaled {
        let Some(jb) = self.just_box.as_deref() else { return -MAX_DIMEN };
        let Some(b) = jb.as_box() else { return -MAX_DIMEN };
        let mut v = b.shift + 2 * self.fonts[self.eq.cur_font].param(6);
        let mut w = -MAX_DIMEN;
        for p in &b.list {
            let (d, found) = match p {
                Node::Char { font, ch } | Node::Lig { font, ch, .. } => (self.fonts[*font as usize].char_width(*ch), true),
                Node::HList(x) | Node::VList(x) => (x.width, true),
                Node::Rule { width, .. } => (*width, true),
                Node::Kern { width, .. } | Node::Math { width, .. } | Node::MarginKern { width, .. } => (*width, false),
                Node::Whatsit(w) => (w.ref_dims().map_or(0, |d| d.0), false),
                Node::Glue { glue: g, subtype, .. } => {
                    if b.glue_sign == STRETCHING {
                        if b.glue_order == g.stretch_order && g.stretch != 0 {
                            v = MAX_DIMEN;
                        }
                    } else if b.glue_sign == SHRINKING && b.glue_order == g.shrink_order && g.shrink != 0 {
                        v = MAX_DIMEN;
                    }
                    (g.width, *subtype >= A_LEADERS)
                }
                _ => (0, false),
            };
            if found {
                if v < MAX_DIMEN {
                    v += d;
                    w = v;
                } else {
                    w = MAX_DIMEN;
                    break;
                }
            } else if v < MAX_DIMEN {
                v += d;
            }
        }
        w
    }

    /// The field of the tail noad that `which` names.
    fn tail_field(&mut self, which: i32) -> Option<&mut Field> {
        match self.cur_list.list.last_mut() {
            Some(Node::Noad(n)) => Some(match which {
                NUCLEUS => &mut n.nucleus,
                SUPSCR => &mut n.supscr,
                _ => &mut n.subscr,
            }),
            _ => None,
        }
    }

    fn get_nonblank_nonrelax(&mut self) {
        loop {
            self.get_x_token();
            if self.cur_cmd != SPACER && self.cur_cmd != RELAX {
                break;
            }
        }
    }

    /// Treat `cur_chr` as an active character (§1152).
    fn treat_as_active(&mut self) {
        self.cur_cs = self.cur_chr + ACTIVE_BASE;
        self.set_cmd_from_cs(self.cur_cs);
        self.cur_tok = Token::Cs(self.cur_cs);
        self.x_token();
        self.back_input();
    }

    fn fam_in_range(&self) -> bool {
        let f = self.eq.int[int::CUR_FAM];
        (0..16).contains(&f)
    }

    /// TeX's `scan_math` (§1151): fills a field of the tail noad.
    fn scan_math(&mut self, which: i32) {
        let c: i32;
        'restart: loop {
            self.get_nonblank_nonrelax();
            loop {
                match self.cur_cmd {
                    LETTER | OTHER_CHAR | CHAR_GIVEN => {
                        let cc = self.eq.math_code(self.cur_chr);
                        if cc == 0o100000 {
                            self.treat_as_active();
                            continue 'restart;
                        }
                        c = cc;
                    }
                    CHAR_NUM => {
                        self.scan_char_num();
                        self.cur_chr = self.cur_val as u32;
                        self.cur_cmd = CHAR_GIVEN;
                        continue;
                    }
                    MATH_CHAR_NUM => {
                        self.scan_fifteen_bit_int();
                        c = self.cur_val;
                    }
                    MATH_GIVEN => c = self.cur_chr as i32,
                    DELIM_NUM => {
                        self.scan_twenty_seven_bit_int();
                        c = self.cur_val / 0o10000;
                    }
                    _ => {
                        self.back_input();
                        self.scan_left_brace();
                        self.push_math(MATH_GROUP);
                        self.group_saved().push(which);
                        return;
                    }
                }
                break 'restart;
            }
        }
        let fam = if c >= VAR_CODE && self.fam_in_range() { self.eq.int[int::CUR_FAM] as u8 } else { ((c / 256) % 16) as u8 };
        if let Some(f) = self.tail_field(which) {
            *f = Field::MathChar { fam, ch: (c % 256) as u8 };
        }
    }

    /// TeX's `set_math_char` (§1155).
    fn set_math_char(&mut self, c: i32) {
        if c >= 0o100000 {
            self.treat_as_active();
        } else {
            let mut fam = ((c / 256) % 16) as u8;
            let kind;
            if c >= VAR_CODE {
                if self.fam_in_range() {
                    fam = self.eq.int[int::CUR_FAM] as u8;
                }
                kind = ORD_NOAD;
            } else {
                kind = ORD_NOAD + (c / 0o10000) as u8;
            }
            let n = Noad { kind, nucleus: Field::MathChar { fam, ch: (c % 256) as u8 }, ..Noad::default() };
            self.tail_append(Node::Noad(Box::new(n)));
        }
    }

    fn new_noad_tail(&mut self, kind: u8) {
        self.tail_append(Node::Noad(Box::new(Noad::new(kind))));
    }

    /// TeX's `scan_delimiter` (§1160).
    fn scan_delimiter(&mut self, r: bool) -> Delim {
        if r {
            self.scan_twenty_seven_bit_int();
        } else {
            self.get_nonblank_nonrelax();
            match self.cur_cmd {
                LETTER | OTHER_CHAR => self.cur_val = self.eq.del_code(self.cur_chr),
                DELIM_NUM => self.scan_twenty_seven_bit_int(),
                _ => self.cur_val = -1,
            }
        }
        if self.cur_val < 0 {
            self.print_err("Missing delimiter (. inserted)");
            self.help(&[
                "I was expecting to see something like `(' or `\\{' or",
                "`\\}' here. If you typed, e.g., `{' instead of `\\{', you",
                "should probably delete the `{' by typing `1' now, so that",
                "braces don't get unbalanced. Otherwise just proceed.",
                "Acceptable delimiters are characters whose \\delcode is",
                "nonnegative, or you can use `\\delimiter <delimiter code>'.",
            ]);
            self.back_error();
            self.cur_val = 0;
        }
        let v = self.cur_val;
        Delim {
            small_fam: ((v / 0o4000000) % 16) as u8,
            small_char: ((v / 0o10000) % 256) as u8,
            large_fam: ((v / 256) % 16) as u8,
            large_char: (v % 256) as u8,
        }
    }

    fn math_radical(&mut self) {
        self.new_noad_tail(RADICAL_NOAD);
        let d = self.scan_delimiter(true);
        if let Some(Node::Noad(n)) = self.cur_list.list.last_mut() {
            n.delim = d;
        }
        self.scan_math(NUCLEUS);
    }

    fn math_ac(&mut self) {
        if self.cur_cmd == ACCENT {
            self.print_err("Please use ");
            self.print_esc("mathaccent");
            self.print(" for accents in math mode");
            self.help(&["I'm changing \\accent to \\mathaccent here; wish me luck.", "(Accents are not the same in formulas as they are in text.)"]);
            self.error();
        }
        self.new_noad_tail(ACCENT_NOAD);
        self.scan_fifteen_bit_int();
        let v = self.cur_val;
        let fam = if v >= VAR_CODE && self.fam_in_range() { self.eq.int[int::CUR_FAM] as u8 } else { ((v / 256) % 16) as u8 };
        if let Some(Node::Noad(n)) = self.cur_list.list.last_mut() {
            n.accent = (fam, (v % 256) as u8);
        }
        self.scan_math(NUCLEUS);
    }

    fn math_limit_switch(&mut self) {
        if let Some(Node::Noad(n)) = self.cur_list.list.last_mut() {
            if n.kind == OP_NOAD {
                n.subtype = self.cur_chr as u8;
                return;
            }
        }
        self.print_err("Limit controls must follow a math operator");
        self.help(&["I'm ignoring this misplaced \\limits or \\nolimits command."]);
        self.error();
    }

    fn append_choices(&mut self) {
        self.tail_append(Node::Choice(Box::default()));
        self.push_math(MATH_CHOICE_GROUP);
        self.group_saved().push(0);
        self.scan_left_brace();
    }

    fn build_choices(&mut self) {
        let g = self.unsave();
        let k = g.saved[0];
        let p = self.fin_mlist(None);
        if let Some(Node::Choice(c)) = self.cur_list.list.last_mut() {
            c[k as usize] = p;
        }
        if k == 3 {
            return;
        }
        self.push_math(MATH_CHOICE_GROUP);
        self.group_saved().push(k + 1);
        self.scan_left_brace();
    }

    fn sub_sup(&mut self) {
        let which = if self.cur_cmd == SUP_MARK { SUPSCR } else { SUBSCR };
        let mut t_nonempty = false;
        let mut ok = false;
        if let Some(Node::Noad(n)) = self.cur_list.list.last() {
            if n.scripts_allowed() {
                ok = true;
                t_nonempty = !(if which == SUPSCR { &n.supscr } else { &n.subscr }).is_empty();
            }
        }
        if !ok || t_nonempty {
            self.new_noad_tail(ORD_NOAD);
            if t_nonempty {
                if self.cur_cmd == SUP_MARK {
                    self.print_err("Double superscript");
                    self.help(&["I treat `x^1^2' essentially like `x^1{}^2'."]);
                } else {
                    self.print_err("Double subscript");
                    self.help(&["I treat `x_1_2' essentially like `x_1{}_2'."]);
                }
                self.error();
            }
        }
        self.scan_math(which);
    }

    fn math_fraction(&mut self) {
        let c = self.cur_chr;
        if self.cur_list.incompleat.is_some() {
            if c >= DELIMITED_CODE {
                self.scan_delimiter(false);
                self.scan_delimiter(false);
            }
            if c % DELIMITED_CODE == ABOVE_CODE {
                self.scan_normal_dimen();
            }
            self.print_err("Ambiguous; you need another { and }");
            self.help(&[
                "I'm ignoring this fraction specification, since I don't",
                "know whether a construction like `x \\over y \\over z'",
                "means `{x \\over y} \\over z' or `x \\over {y \\over z}'.",
            ]);
            self.error();
        } else {
            let num = std::mem::take(&mut self.cur_list.list);
            self.cur_list.incompleat = Some(Box::new(Fraction { numerator: Field::SubMlist(num), ..Fraction::default() }));
            if c >= DELIMITED_CODE {
                let l = self.scan_delimiter(false);
                let r = self.scan_delimiter(false);
                if let Some(f) = self.cur_list.incompleat.as_mut() {
                    f.left = l;
                    f.right = r;
                }
            }
            let th = match c % DELIMITED_CODE {
                ABOVE_CODE => {
                    self.scan_normal_dimen();
                    self.cur_val
                }
                1 => DEFAULT_CODE,
                _ => 0,
            };
            if let Some(f) = self.cur_list.incompleat.as_mut() {
                f.thickness = th;
            }
        }
    }

    /// TeX's `fin_mlist` (§1184): pops the nest and returns the finished mlist.
    fn fin_mlist(&mut self, p: Option<Node>) -> Vec<Node> {
        let q: Vec<Node>;
        if let Some(mut f) = self.cur_list.incompleat.take() {
            f.denominator = Field::SubMlist(std::mem::take(&mut self.cur_list.list));
            match p {
                None => q = vec![Node::Fraction(f)],
                Some(p) => {
                    let Field::SubMlist(mut num) = std::mem::take(&mut f.numerator) else { unreachable!() };
                    if !matches!(num.first(), Some(Node::Noad(n)) if n.kind == LEFT_NOAD) || self.cur_list.delim_ptr.is_none() {
                        self.confusion("right");
                        return Vec::new();
                    }
                    // e-TeX: the fraction takes what follows the most recent \left or \middle
                    let d = self.cur_list.delim_ptr.unwrap() + 1;
                    let rest = num.split_off(d.min(num.len()));
                    f.numerator = Field::SubMlist(rest);
                    q = num.into_iter().chain([Node::Fraction(f), p]).collect();
                }
            }
        } else {
            if let Some(p) = p {
                self.cur_list.list.push(p);
            }
            q = std::mem::take(&mut self.cur_list.list);
        }
        self.pop_nest();
        q
    }

    fn math_left_right(&mut self) {
        let t = self.cur_chr as u8;
        if t != LEFT_NOAD && self.cur_group != MATH_LEFT_GROUP {
            if self.cur_group == MATH_SHIFT_GROUP {
                self.scan_delimiter(false);
                self.print_err("Extra ");
                if t == MIDDLE_NOAD {
                    self.print_esc("middle");
                    self.help(&["I'm ignoring a \\middle that had no matching \\left."]);
                } else {
                    self.print_esc("right");
                    self.help(&["I'm ignoring a \\right that had no matching \\left."]);
                }
                self.error();
            } else {
                self.off_save();
            }
        } else {
            let mut p = Noad::new(t);
            p.delim = self.scan_delimiter(false);
            if t == MIDDLE_NOAD {
                p.kind = RIGHT_NOAD;
                p.subtype = MIDDLE_NOAD;
            }
            if t == LEFT_NOAD {
                self.push_math(MATH_LEFT_GROUP);
                self.cur_list.list.push(Node::Noad(Box::new(p)));
                self.cur_list.delim_ptr = Some(0);
            } else if t == MIDDLE_NOAD {
                let q = self.fin_mlist(Some(Node::Noad(Box::new(p))));
                self.unsave();
                self.push_math(MATH_LEFT_GROUP);
                let d = q.len() - 1;
                self.cur_list.list = q;
                self.cur_list.delim_ptr = Some(d);
            } else {
                let q = self.fin_mlist(Some(Node::Noad(Box::new(p))));
                self.unsave();
                let n = Noad { kind: INNER_NOAD, nucleus: Field::SubMlist(q), ..Noad::default() };
                self.tail_append(Node::Noad(Box::new(n)));
            }
        }
    }

    /// §1195: are the math fonts usable? If not, the formula is flushed.
    fn check_math_fonts(&mut self) -> bool {
        let np = |e: &Engine, k: usize| e.fonts[e.fam_fnt(k)].params.len() - 1;
        if np(self, 2) < TOTAL_MATHSY_PARAMS || np(self, 2 + SCRIPT_SIZE) < TOTAL_MATHSY_PARAMS || np(self, 2 + SCRIPT_SCRIPT_SIZE) < TOTAL_MATHSY_PARAMS {
            self.print_err("Math formula deleted: Insufficient symbol fonts");
            self.help(&[
                "Sorry, but I can't typeset math unless \\textfont 2",
                "and \\scriptfont 2 and \\scriptscriptfont 2 have all",
                "the \\fontdimen values needed in math symbol fonts.",
            ]);
            self.error();
            self.flush_math();
            true
        } else if np(self, 3) < TOTAL_MATHEX_PARAMS || np(self, 3 + SCRIPT_SIZE) < TOTAL_MATHEX_PARAMS || np(self, 3 + SCRIPT_SCRIPT_SIZE) < TOTAL_MATHEX_PARAMS {
            self.print_err("Math formula deleted: Insufficient extension fonts");
            self.help(&[
                "Sorry, but I can't typeset math unless \\textfont 3",
                "and \\scriptfont 3 and \\scriptscriptfont 3 have all",
                "the \\fontdimen values needed in math extension fonts.",
            ]);
            self.error();
            self.flush_math();
            true
        } else {
            false
        }
    }

    pub fn flush_math(&mut self) {
        self.cur_list.list.clear();
        self.cur_list.incompleat = None;
    }

    pub fn check_dollar_follows(&mut self) {
        self.get_x_token();
        if self.cur_cmd != MATH_SHIFT {
            self.print_err("Display math should end with $$");
            self.help(&["The `$' that I just saw supposedly matches a previous `$$'.", "So I shall assume that you typed `$$' both times."]);
            self.back_error();
        }
    }

    /// TeX's `after_math` (§1194).
    fn after_math(&mut self) {
        let mut danger = self.check_math_fonts();
        let mut m = self.mode();
        let mut l = false;
        let mut p = self.fin_mlist(None);
        let a: Option<BoxNode>;
        if self.mode() == -m {
            self.check_dollar_follows();
            let hl = self.mlist_to_hlist(p, TEXT_STYLE, false);
            let mut ab = self.hpack(hl, 0, ADDITIONAL);
            ab.lr = DLIST;
            a = Some(ab);
            let g = self.unsave();
            if g.saved.first() == Some(&1) {
                l = true;
            }
            danger = self.check_math_fonts();
            m = self.mode();
            p = self.fin_mlist(None);
        } else {
            a = None;
        }
        if m < 0 {
            // §1196: finish math in text
            let ms = self.eq.dimen[dimen::MATH_SURROUND];
            self.tail_append(Node::Math { subtype: BEFORE, width: ms, src: 0 });
            let penalties = self.mode() > 0;
            let hl = self.mlist_to_hlist(p, TEXT_STYLE, penalties);
            self.cur_list.list.extend(hl);
            self.tail_append(Node::Math { subtype: AFTER, width: ms, src: 0 });
            self.cur_list.space_factor = 1000;
            self.unsave();
        } else {
            if a.is_none() {
                self.check_dollar_follows();
            }
            self.finish_displayed_math(p, a, l, danger);
        }
    }

    /// §1199: center the display and place the equation number.
    fn finish_displayed_math(&mut self, p: Vec<Node>, mut a: Option<BoxNode>, l: bool, danger: bool) {
        let hl = self.mlist_to_hlist(p, DISPLAY_STYLE, false);
        self.adjust_tail = Some(Vec::new());
        self.pre_adjust_tail = Some(Vec::new());
        let mut b = self.hpack(hl, 0, ADDITIONAL);
        let t = self.adjust_tail.take().unwrap_or_default();
        let pre_t = self.pre_adjust_tail.take().unwrap_or_default();
        let mut w = b.width;
        let z = self.eq.dimen[dimen::DISPLAY_WIDTH];
        let s = self.eq.dimen[dimen::DISPLAY_INDENT];
        let (mut e, q) = match &a {
            Some(ab) if !danger => (ab.width, ab.width + self.math_quad(TEXT_SIZE)),
            _ => (0, 0),
        };
        if w + q > z {
            // §1201
            let ts = self.total_shrink;
            if e != 0 && (w - ts[0] + q <= z || ts[1] != 0 || ts[2] != 0 || ts[3] != 0) {
                b = self.hpack(b.list, z - q, EXACTLY);
            } else {
                e = 0;
                if w > z {
                    b = self.hpack(b.list, z, EXACTLY);
                }
            }
            w = b.width;
        }
        // §1202
        b.lr = DLIST;
        let mut d = half(z - w);
        if e > 0 && d < 2 * e {
            d = half(z - w - e);
            if matches!(b.list.first(), Some(Node::Glue { .. })) {
                d = 0;
            }
        }
        // §1203
        self.tail_append(Node::Penalty(self.eq.int[int::PRE_DISPLAY_PENALTY]));
        let (g1, mut g2) = if d + s <= self.eq.dimen[dimen::PRE_DISPLAY_SIZE] || l {
            (glue::ABOVE_DISPLAY_SKIP, glue::BELOW_DISPLAY_SKIP)
        } else {
            (glue::ABOVE_DISPLAY_SHORT_SKIP, glue::BELOW_DISPLAY_SHORT_SKIP)
        };
        if l && e == 0 {
            let mut ab = a.take().unwrap();
            ab.shift = s;
            self.append_to_vlist(hbox(ab));
            self.tail_append(Node::Penalty(INF_PENALTY));
        } else {
            self.tail_append(Node::new_param_glue(self.eq.glue[g1], g1));
        }
        // §1204
        let mut bn = hbox(b);
        if e != 0 {
            let r = kern(z - w - e - d);
            let ab = hbox(a.take().unwrap());
            let list = if l {
                d = 0;
                vec![ab, r, bn]
            } else {
                vec![bn, r, ab]
            };
            bn = hbox(self.hpack(list, 0, ADDITIONAL));
        }
        bx(&mut bn).shift = s + d;
        self.append_to_vlist(bn);
        // §1205
        if let Some(mut ab) = a.take() {
            if e == 0 && !l {
                self.tail_append(Node::Penalty(INF_PENALTY));
                ab.shift = s + z - ab.width;
                self.append_to_vlist(hbox(ab));
                g2 = 0;
            }
        }
        self.cur_list.list.extend(t);
        self.cur_list.list.extend(pre_t);
        self.tail_append(Node::Penalty(self.eq.int[int::POST_DISPLAY_PENALTY]));
        if g2 > 0 {
            self.tail_append(Node::new_param_glue(self.eq.glue[g2], g2));
        }
        self.resume_after_display();
    }

    /// TeX's `resume_after_display` (§1200).
    pub fn resume_after_display(&mut self) {
        if self.cur_group != MATH_SHIFT_GROUP {
            self.confusion("display");
            return;
        }
        self.unsave();
        self.cur_list.prev_graf += 3;
        self.push_nest();
        self.cur_list.mode = HMODE;
        self.cur_list.space_factor = 1000;
        let lang = self.eq.int[int::LANGUAGE];
        let cur_lang = if lang <= 0 || lang > 255 { 0 } else { lang };
        self.cur_list.clang = cur_lang;
        self.cur_list.prev_graf = (norm_min(self.eq.int[int::LEFT_HYPHEN_MIN]) * 0o100 + norm_min(self.eq.int[int::RIGHT_HYPHEN_MIN])) * 0o200000 + cur_lang;
        // scan an optional space
        self.get_x_token();
        if self.cur_cmd != SPACER {
            self.back_input();
        }
        if self.nest.len() == 1 {
            self.build_page();
        }
    }

    fn start_eq_no(&mut self) {
        let c = self.cur_chr as i32;
        self.go_into_ordinary_math();
        // TeX keeps cur_chr just below the new group; we keep it with the group.
        self.group_saved().push(c);
    }
}

fn set_field_char(list: &mut [Node], i: usize, c: u8) {
    if let Node::Noad(n) = &mut list[i] {
        match &mut n.nucleus {
            Field::MathChar { ch, .. } | Field::MathTextChar { ch, .. } => *ch = c,
            _ => {}
        }
    }
}

/// Math-mode cases of main_control (§1046, §1137–§1193). Returns false if
/// the command is not a math-mode command.
pub fn math_command(e: &mut Engine) -> bool {
    match e.cur_cmd {
        LEFT_BRACE => {
            e.new_noad_tail(ORD_NOAD);
            e.back_input();
            e.scan_math(NUCLEUS);
        }
        LETTER | OTHER_CHAR | CHAR_GIVEN => {
            let c = e.eq.math_code(e.cur_chr);
            e.set_math_char(c);
        }
        CHAR_NUM => {
            e.scan_char_num();
            e.cur_chr = e.cur_val as u32;
            let c = e.eq.math_code(e.cur_chr);
            e.set_math_char(c);
        }
        MATH_CHAR_NUM => {
            e.scan_fifteen_bit_int();
            e.set_math_char(e.cur_val);
        }
        MATH_GIVEN => e.set_math_char(e.cur_chr as i32),
        DELIM_NUM => {
            e.scan_twenty_seven_bit_int();
            e.set_math_char(e.cur_val / 0o10000);
        }
        MATH_COMP => {
            e.new_noad_tail(e.cur_chr as u8);
            e.scan_math(NUCLEUS);
        }
        LIMIT_SWITCH => e.math_limit_switch(),
        RADICAL => e.math_radical(),
        ACCENT | MATH_ACCENT => e.math_ac(),
        VCENTER => {
            e.scan_spec(VCENTER_GROUP, None);
            e.normal_paragraph();
            e.push_nest();
            e.cur_list.mode = -VMODE;
            e.cur_list.prev_depth = IGNORE_DEPTH;
            if let Some(t) = e.eq.toks[toks::EVERY_VBOX].clone() {
                e.begin_token_list(t, EVERY_VBOX_TEXT);
            }
        }
        MATH_STYLE => e.tail_append(Node::Style(e.cur_chr as u8)),
        NON_SCRIPT => e.tail_append(Node::Glue { glue: Glue::ZERO, subtype: COND_MATH_GLUE, leader: None, src: 0 }),
        MATH_CHOICE => e.append_choices(),
        SUB_MARK | SUP_MARK => e.sub_sup(),
        ABOVE => e.math_fraction(),
        LEFT_RIGHT => e.math_left_right(),
        MATH_SHIFT => {
            if e.cur_group == MATH_SHIFT_GROUP {
                e.after_math();
            } else {
                e.off_save();
            }
        }
        EQ_NO => {
            if e.privileged() {
                if e.cur_group == MATH_SHIFT_GROUP {
                    e.start_eq_no();
                } else {
                    e.off_save();
                }
            }
        }
        _ => return false,
    }
    true
}

/// handle_right_brace for the math groups (§1085, §1168, §1174, §1186).
pub fn math_right_brace(e: &mut Engine) {
    match e.cur_group {
        MATH_GROUP => {
            let g = e.unsave();
            let which = g.saved[0];
            let mut p = e.fin_mlist(None);
            if p.len() == 1 {
                if let Node::Noad(n) = &p[0] {
                    if n.kind == ORD_NOAD {
                        if n.subscr.is_empty() && n.supscr.is_empty() {
                            let Some(Node::Noad(n)) = p.pop() else { unreachable!() };
                            if let Some(f) = e.tail_field(which) {
                                *f = n.nucleus;
                            }
                            return;
                        }
                    } else if n.kind == ACCENT_NOAD && which == NUCLEUS {
                        if let Some(Node::Noad(t)) = e.cur_list.list.last() {
                            if t.kind == ORD_NOAD {
                                e.cur_list.list.pop();
                                e.cur_list.list.push(p.pop().unwrap());
                                return;
                            }
                        }
                    }
                }
            }
            if let Some(f) = e.tail_field(which) {
                *f = Field::SubMlist(p);
            }
        }
        MATH_CHOICE_GROUP => e.build_choices(),
        VCENTER_GROUP => {
            e.end_graf();
            let g = e.unsave();
            let list = std::mem::take(&mut e.cur_list.list);
            let p = e.vpack(list, g.saved[2], g.saved[1] as u8);
            e.pop_nest();
            let n = Noad { kind: VCENTER_NOAD, nucleus: Field::SubBox(Box::new(vbox(p))), ..Noad::default() };
            e.tail_append(Node::Noad(Box::new(n)));
        }
        _ => e.confusion("rightbrace"),
    }
}

/// TeX §1076: a box in math mode becomes the nucleus of an Ord noad.
pub fn append_box_noad(e: &mut Engine, b: Node) {
    let n = Noad { kind: ORD_NOAD, nucleus: Field::SubBox(Box::new(b)), ..Noad::default() };
    e.tail_append(Node::Noad(Box::new(n)));
}
