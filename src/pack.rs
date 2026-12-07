//! Packaging: hpack, vpack and append_to_vlist (tex.web §644–§679).

use crate::arith::*;
use crate::cmd::*;
use crate::engine::Engine;
use crate::eqtb::{dimen, glue, int};
use crate::maincontrol::ADDITIONAL;
use crate::node::*;

impl Engine {
    /// TeX's `hpack` (§649). `m` is EXACTLY or ADDITIONAL.
    pub fn hpack(&mut self, mut list: Vec<Node>, w: Scaled, m: u8) -> BoxNode {
        self.last_badness = 0;
        let mut h: Scaled = 0;
        let mut d: Scaled = 0;
        let mut x: Scaled = 0;
        let mut total_stretch = [0 as Scaled; 4];
        let mut total_shrink = [0 as Scaled; 4];
        let collecting = self.adjust_tail.is_some() || self.pre_adjust_tail.is_some();
        let mut adjust: Vec<Node> = Vec::new();
        let mut pre_adjust: Vec<Node> = Vec::new();
        let mut i = 0;
        while i < list.len() {
            match &list[i] {
                Node::Char { font, ch } | Node::Lig { font, ch, .. } => {
                    let f = &self.fonts[*font as usize];
                    x += f.char_width(*ch);
                    let s = f.char_height(*ch);
                    if s > h {
                        h = s;
                    }
                    let s = f.char_depth(*ch);
                    if s > d {
                        d = s;
                    }
                }
                Node::HList(b) | Node::VList(b) => {
                    x += b.width;
                    let s = b.shift;
                    if b.height - s > h {
                        h = b.height - s;
                    }
                    if b.depth + s > d {
                        d = b.depth + s;
                    }
                }
                Node::Unset(u) => {
                    x += u.b.width;
                    if u.b.height > h {
                        h = u.b.height;
                    }
                    if u.b.depth > d {
                        d = u.b.depth;
                    }
                }
                Node::Rule { width, height, depth } => {
                    x += *width;
                    if *height > h {
                        h = *height;
                    }
                    if *depth > d {
                        d = *depth;
                    }
                }
                Node::Ins { .. } | Node::Mark { .. } | Node::Adjust { .. } if collecting => {
                    let n = list.remove(i);
                    match n {
                        Node::Adjust { list: l, pre: true } => pre_adjust.extend(l),
                        Node::Adjust { list: l, .. } => adjust.extend(l),
                        other => adjust.push(other),
                    }
                    continue;
                }
                Node::Glue { glue: g, subtype, leader, .. } => {
                    x += g.width;
                    total_stretch[g.stretch_order as usize] += g.stretch;
                    total_shrink[g.shrink_order as usize] += g.shrink;
                    if *subtype >= A_LEADERS {
                        if let Some(l) = leader {
                            let (lh, ld) = node_hd(l);
                            if lh > h {
                                h = lh;
                            }
                            if ld > d {
                                d = ld;
                            }
                        }
                    }
                }
                Node::Kern { width, .. } | Node::Math { width, .. } | Node::MarginKern { width, .. } => x += *width,
                Node::Whatsit(wt) => {
                    if let Some((ww, wh, wd)) = wt.ref_dims() {
                        x += ww;
                        h = h.max(wh);
                        d = d.max(wd);
                    }
                }
                _ => {}
            }
            i += 1;
        }
        if collecting {
            if let Some(t) = self.adjust_tail.as_mut() {
                t.extend(adjust);
            }
            if let Some(t) = self.pre_adjust_tail.as_mut() {
                t.extend(pre_adjust);
            }
        }
        self.total_stretch = total_stretch;
        self.total_shrink = total_shrink;
        let mut r = BoxNode { height: h, depth: d, ..BoxNode::default() };
        let w = if m == ADDITIONAL { x + w } else { w };
        r.width = w;
        let x = w - x;
        let mut report: Option<String> = None;
        if x == 0 {
            r.glue_sign = NORMAL;
            r.glue_order = NORMAL;
            r.glue_set = 0.0;
        } else if x > 0 {
            let o = order_of(&total_stretch);
            r.glue_order = o;
            r.glue_sign = STRETCHING;
            if total_stretch[o as usize] != 0 {
                r.glue_set = x as f64 / total_stretch[o as usize] as f64;
            } else {
                r.glue_sign = NORMAL;
                r.glue_set = 0.0;
            }
            if o == NORMAL && !list.is_empty() {
                self.last_badness = badness(x, total_stretch[0]);
                if self.last_badness > self.eq.int[int::HBADNESS] {
                    let kind = if self.last_badness > 100 { "Underfull" } else { "Loose" };
                    report = Some(format!("{kind} \\hbox (badness {}", self.last_badness));
                }
            }
        } else {
            let o = order_of(&total_shrink);
            r.glue_order = o;
            r.glue_sign = SHRINKING;
            if total_shrink[o as usize] != 0 {
                r.glue_set = (-x) as f64 / total_shrink[o as usize] as f64;
            } else {
                r.glue_sign = NORMAL;
                r.glue_set = 0.0;
            }
            if total_shrink[o as usize] < -x && o == NORMAL && !list.is_empty() {
                self.last_badness = 1_000_000;
                r.glue_set = 1.0;
                let excess = -x - total_shrink[0];
                let hfuzz = self.eq.dimen[dimen::HFUZZ];
                if excess > hfuzz || self.eq.int[int::HBADNESS] < 100 {
                    let orule = self.eq.dimen[dimen::OVERFULL_RULE];
                    if orule > 0 && excess > hfuzz {
                        list.push(Node::Rule { width: orule, height: NULL_FLAG, depth: NULL_FLAG });
                    }
                    report = Some(format!("Overfull \\hbox ({}pt too wide", scaled_str(excess)));
                }
            } else if o == NORMAL && !list.is_empty() {
                self.last_badness = badness(-x, total_shrink[0]);
                if self.last_badness > self.eq.int[int::HBADNESS] {
                    report = Some(format!("Tight \\hbox (badness {}", self.last_badness));
                }
            }
        }
        r.list = list;
        if let Some(msg) = report {
            self.print_ln();
            self.print_nl(&msg);
            if self.output_active {
                self.print(") has occurred while \\output is active");
            } else {
                if self.pack_begin_line != 0 {
                    if self.pack_begin_line > 0 {
                        self.print(") in paragraph at lines ");
                    } else {
                        self.print(") in alignment at lines ");
                    }
                    self.print_int(self.pack_begin_line.abs() as i64);
                    self.print("--");
                } else {
                    self.print(") detected at line ");
                }
                self.print_int(self.line() as i64);
            }
            self.print_ln();
            self.font_in_short_display = 0;
            self.short_display(&r.list);
            self.print_ln();
            let old = self.begin_diagnostic();
            let n = Node::HList(Box::new(r));
            self.show_box(&n);
            self.end_diagnostic(true, old);
            if let Node::HList(b) = n {
                return *b;
            }
            unreachable!()
        }
        r
    }

    pub fn vpack(&mut self, list: Vec<Node>, h: Scaled, m: u8) -> BoxNode {
        self.vpackage(list, h, m, MAX_DIMEN)
    }

    /// TeX's `vpackage` (§668).
    pub fn vpackage(&mut self, list: Vec<Node>, h: Scaled, m: u8, l: Scaled) -> BoxNode {
        self.last_badness = 0;
        let mut w: Scaled = 0;
        let mut d: Scaled = 0;
        let mut x: Scaled = 0;
        let mut total_stretch = [0 as Scaled; 4];
        let mut total_shrink = [0 as Scaled; 4];
        for p in &list {
            match p {
                Node::HList(b) | Node::VList(b) => {
                    x += d + b.height;
                    d = b.depth;
                    if b.width + b.shift > w {
                        w = b.width + b.shift;
                    }
                }
                Node::Unset(u) => {
                    x += d + u.b.height;
                    d = u.b.depth;
                    if u.b.width > w {
                        w = u.b.width;
                    }
                }
                Node::Rule { width, height, depth } => {
                    x += d + *height;
                    d = *depth;
                    if *width > w {
                        w = *width;
                    }
                }
                Node::Glue { glue: g, subtype, leader, .. } => {
                    x += d;
                    d = 0;
                    x += g.width;
                    total_stretch[g.stretch_order as usize] += g.stretch;
                    total_shrink[g.shrink_order as usize] += g.shrink;
                    if *subtype >= A_LEADERS {
                        if let Some(l) = leader {
                            let lw = node_width(l);
                            if lw > w {
                                w = lw;
                            }
                        }
                    }
                }
                Node::Kern { width, .. } => {
                    x += d + *width;
                    d = 0;
                }
                Node::Whatsit(wt) => {
                    if let Some((ww, wh, wd)) = wt.ref_dims() {
                        x += d + wh;
                        d = wd;
                        w = w.max(ww);
                    }
                }
                _ => {}
            }
        }
        self.total_stretch = total_stretch;
        self.total_shrink = total_shrink;
        let mut r = BoxNode { width: w, ..BoxNode::default() };
        if d > l {
            x += d - l;
            r.depth = if l >= 0 { l } else { 0 };
        } else {
            r.depth = d;
        }
        let h = if m == ADDITIONAL { x + h } else { h };
        r.height = h;
        let x = h - x;
        let mut report: Option<String> = None;
        if x == 0 {
            r.glue_sign = NORMAL;
            r.glue_order = NORMAL;
            r.glue_set = 0.0;
        } else if x > 0 {
            let o = order_of(&total_stretch);
            r.glue_order = o;
            r.glue_sign = STRETCHING;
            if total_stretch[o as usize] != 0 {
                r.glue_set = x as f64 / total_stretch[o as usize] as f64;
            } else {
                r.glue_sign = NORMAL;
                r.glue_set = 0.0;
            }
            if o == NORMAL && !list.is_empty() {
                self.last_badness = badness(x, total_stretch[0]);
                if self.last_badness > self.eq.int[int::VBADNESS] {
                    let kind = if self.last_badness > 100 { "Underfull" } else { "Loose" };
                    report = Some(format!("{kind} \\vbox (badness {}", self.last_badness));
                }
            }
        } else {
            let o = order_of(&total_shrink);
            r.glue_order = o;
            r.glue_sign = SHRINKING;
            if total_shrink[o as usize] != 0 {
                r.glue_set = (-x) as f64 / total_shrink[o as usize] as f64;
            } else {
                r.glue_sign = NORMAL;
                r.glue_set = 0.0;
            }
            if total_shrink[o as usize] < -x && o == NORMAL && !list.is_empty() {
                self.last_badness = 1_000_000;
                r.glue_set = 1.0;
                let excess = -x - total_shrink[0];
                if excess > self.eq.dimen[dimen::VFUZZ] || self.eq.int[int::VBADNESS] < 100 {
                    report = Some(format!("Overfull \\vbox ({}pt too high", scaled_str(excess)));
                }
            } else if o == NORMAL && !list.is_empty() {
                self.last_badness = badness(-x, total_shrink[0]);
                if self.last_badness > self.eq.int[int::VBADNESS] {
                    report = Some(format!("Tight \\vbox (badness {}", self.last_badness));
                }
            }
        }
        r.list = list;
        if let Some(msg) = report {
            self.print_ln();
            self.print_nl(&msg);
            if self.output_active {
                self.print(") has occurred while \\output is active");
            } else {
                if self.pack_begin_line != 0 {
                    self.print(") in alignment at lines ");
                    self.print_int(self.pack_begin_line.abs() as i64);
                    self.print("--");
                } else {
                    self.print(") detected at line ");
                }
                self.print_int(self.line() as i64);
                self.print_ln();
            }
            let old = self.begin_diagnostic();
            let n = Node::VList(Box::new(r));
            self.show_box(&n);
            self.end_diagnostic(true, old);
            if let Node::VList(b) = n {
                return *b;
            }
            unreachable!()
        }
        r
    }

    /// TeX's `append_to_vlist` (§679).
    pub fn append_to_vlist(&mut self, b: Node) {
        let bh = match &b {
            Node::HList(x) | Node::VList(x) => x.height,
            Node::Unset(u) => u.b.height,
            Node::Rule { height, .. } => *height,
            _ => 0,
        };
        let bd = match &b {
            Node::HList(x) | Node::VList(x) => x.depth,
            Node::Unset(u) => u.b.depth,
            Node::Rule { depth, .. } => *depth,
            _ => 0,
        };
        if self.cur_list.prev_depth > IGNORE_DEPTH {
            let bs = self.eq.glue[glue::BASELINE_SKIP];
            let d = bs.width - self.cur_list.prev_depth - bh;
            let p = if d < self.eq.dimen[dimen::LINE_SKIP_LIMIT] {
                Node::new_param_glue(self.eq.glue[glue::LINE_SKIP], glue::LINE_SKIP)
            } else {
                Node::new_param_glue(Glue { width: d, ..bs }, glue::BASELINE_SKIP)
            };
            self.tail_append(p);
        }
        self.tail_append(b);
        self.cur_list.prev_depth = bd;
    }
}

fn order_of(t: &[Scaled; 4]) -> u8 {
    if t[3] != 0 {
        3
    } else if t[2] != 0 {
        2
    } else if t[1] != 0 {
        1
    } else {
        0
    }
}

pub fn node_hd(n: &Node) -> (Scaled, Scaled) {
    match n {
        Node::HList(b) | Node::VList(b) => (b.height, b.depth),
        Node::Rule { height, depth, .. } => (*height, *depth),
        _ => (0, 0),
    }
}

pub fn node_width(n: &Node) -> Scaled {
    match n {
        Node::HList(b) | Node::VList(b) => b.width,
        Node::Rule { width, .. } => *width,
        _ => 0,
    }
}
