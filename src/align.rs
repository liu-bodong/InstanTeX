//! Alignments: \halign and \valign (tex.web §768–§812, §1130–§1131, §1206).

use crate::arith::*;
use crate::cmd::*;
use crate::engine::Engine;
use crate::eqtb::{dimen, glue, int, toks, Slot, Value};
use crate::input::{InputLevel, ALIGNING, EVERY_CR_TEXT, U_TEMPLATE, V_TEMPLATE};
use crate::maincontrol::ADDITIONAL;
use crate::node::*;
use crate::token::*;
use std::rc::Rc;

pub const SPAN_CODE: u32 = 256;
pub const CR_CODE: u32 = 257;
pub const CR_CR_CODE: u32 = 258;
const TAB_SKIP_SUBTYPE: u8 = glue::TAB_SKIP as u8 + 1;

/// One column of the preamble (TeX's alignrecord, §769).
#[derive(Clone, Debug)]
pub struct AlignRecord {
    pub width: Scaled,
    pub u_part: TokList,
    pub v_part: TokList,
    /// The command that started the column, then the character that ended it.
    pub extra_info: u32,
    /// Widths of entries that span this column and `n` more, sorted by `n` (§797).
    pub spans: Vec<(u16, Scaled)>,
}

/// The state of one alignment level (§770). The preamble is `glues[0]`,
/// `records[0]`, `glues[1]`, ..., `glues[records.len()]`.
#[derive(Clone, Debug, Default)]
pub struct AlignState {
    pub records: Vec<AlignRecord>,
    pub glues: Vec<Glue>,
    pub cur_align: Option<usize>,
    pub cur_span: usize,
    /// The tabskip glue (by index) before the record to copy when the preamble repeats.
    pub cur_loop: Option<usize>,
    /// Material migrating out of the current row (TeX's cur_head..cur_tail).
    pub adjust: Vec<Node>,
    /// pdfTeX's pre-adjustment material of the current row (cur_pre_head..cur_pre_tail).
    pub pre_adjust: Vec<Node>,
}

fn glue_node(g: Glue) -> Node {
    Node::Glue { glue: g, subtype: TAB_SKIP_SUBTYPE, leader: None, src: 0 }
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

impl Engine {
    fn al(&mut self) -> &mut AlignState {
        self.align.as_mut().expect("no alignment")
    }

    fn push_alignment(&mut self) {
        let cur = self.align.take();
        self.align_stack.push((cur, self.align_state));
        self.align = Some(AlignState::default());
    }

    fn pop_alignment(&mut self) {
        let (a, s) = self.align_stack.pop().expect("pop_alignment");
        self.align = a;
        self.align_state = s;
    }

    /// TeX's `get_preamble_token` (§782).
    fn get_preamble_token(&mut self) {
        loop {
            self.get_token();
            while self.cur_chr == SPAN_CODE && self.cur_cmd == TAB_MARK {
                self.get_token();
                if self.cur_cmd > MAX_COMMAND {
                    self.expand();
                    self.get_token();
                }
            }
            if self.cur_cmd == ENDV {
                self.fatal_error("(interwoven alignment preambles are not allowed)");
                return;
            }
            if self.cur_cmd == ASSIGN_GLUE && self.cur_chr as usize == glue::TAB_SKIP {
                self.scan_optional_equals();
                self.scan_glue(GLUE_VAL);
                let global = self.eq.int[int::GLOBAL_DEFS] > 0;
                self.eq_define(Slot::Glue(glue::TAB_SKIP), Value::Glue(self.cur_glue), global);
                continue;
            }
            return;
        }
    }
}

/// TeX's `init_align` (§774).
pub fn init_align(e: &mut Engine) {
    let save_cs_ptr = e.cur_cs;
    e.push_alignment();
    e.align_state = -1_000_000;
    // §776
    if e.mode() == MMODE && (!e.cur_list.list.is_empty() || e.cur_list.incompleat.is_some()) {
        e.print_err("Improper ");
        e.print_esc("halign");
        e.print(" inside $$'s");
        e.help(&[
            "Displays can use special alignments (like \\eqalignno)",
            "only if nothing but the alignment itself is between $$'s.",
            "So I've deleted the formulas that preceded this alignment.",
        ]);
        e.error();
        e.flush_math();
    }
    e.push_nest();
    // §775
    if e.mode() == MMODE {
        e.cur_list.mode = -VMODE;
        let n = e.nest.len();
        e.cur_list.prev_depth = e.nest[n - 2].prev_depth;
    } else if e.mode() > 0 {
        e.cur_list.mode = -e.mode();
    }
    e.scan_spec(ALIGN_GROUP, None);
    // §777: scan the preamble
    e.scanner_status = ALIGNING;
    e.warning_index = save_cs_ptr;
    e.align_state = -1_000_000;
    loop {
        let g = e.eq.glue[glue::TAB_SKIP];
        e.al().glues.push(g);
        if e.cur_cmd == CAR_RET || e.stop_requested {
            break;
        }
        // §783: the u template
        e.scan_buf.clear();
        loop {
            e.get_preamble_token();
            if e.stop_requested {
                return;
            }
            if e.cur_cmd == MAC_PARAM {
                break;
            }
            if e.cur_cmd <= CAR_RET && e.cur_cmd >= TAB_MARK && e.align_state == -1_000_000 {
                if e.scan_buf.is_empty() && e.al().cur_loop.is_none() && e.cur_cmd == TAB_MARK {
                    let k = e.al().glues.len() - 1;
                    e.al().cur_loop = Some(k);
                } else {
                    e.print_err("Missing # inserted in alignment preamble");
                    e.help(&[
                        "There should be exactly one # between &'s, when an",
                        "\\halign or \\valign is being set up. In this case you had",
                        "none, so I've put one in; maybe that will work.",
                    ]);
                    e.back_error();
                    break;
                }
            } else if e.cur_cmd != SPACER || !e.scan_buf.is_empty() {
                e.scan_buf.push(e.cur_tok);
            }
        }
        let u = std::mem::take(&mut e.scan_buf);
        // §784: the v template
        loop {
            e.get_preamble_token();
            if e.stop_requested {
                return;
            }
            if e.cur_cmd <= CAR_RET && e.cur_cmd >= TAB_MARK && e.align_state == -1_000_000 {
                break;
            }
            if e.cur_cmd == MAC_PARAM {
                e.print_err("Only one # is allowed per tab");
                e.help(&[
                    "There should be exactly one # between &'s, when an",
                    "\\halign or \\valign is being set up. In this case you had",
                    "more than one, so I'm ignoring all but the first.",
                ]);
                e.error();
                continue;
            }
            e.scan_buf.push(e.cur_tok);
        }
        let mut v = std::mem::take(&mut e.scan_buf);
        v.push(Token::Cs(FROZEN_END_TEMPLATE));
        e.al().records.push(AlignRecord { width: NULL_FLAG, u_part: Rc::from(u), v_part: Rc::from(v), extra_info: 0, spans: Vec::new() });
    }
    e.scanner_status = crate::input::NORMAL;
    e.new_save_level(ALIGN_GROUP);
    if let Some(t) = e.eq.toks[toks::EVERY_CR].clone() {
        e.begin_token_list(t, EVERY_CR_TEXT);
    }
    align_peek(e);
}

/// TeX's `align_peek` (§785).
pub fn align_peek(e: &mut Engine) {
    loop {
        e.align_state = 1_000_000;
        e.get_nonblank_x_or_protected();
        if e.stop_requested {
            return;
        }
        if e.cur_cmd == NO_ALIGN {
            e.scan_left_brace();
            e.new_save_level(NO_ALIGN_GROUP);
            if e.mode() == -VMODE {
                e.normal_paragraph();
            }
        } else if e.cur_cmd == RIGHT_BRACE {
            fin_align(e);
        } else if e.cur_cmd == CAR_RET && e.cur_chr == CR_CR_CODE {
            continue;
        } else {
            init_row(e);
            init_col(e);
        }
        return;
    }
}

/// TeX's `init_row` (§786).
fn init_row(e: &mut Engine) {
    e.push_nest();
    e.cur_list.mode = (-HMODE - VMODE) - e.mode();
    if e.mode() == -HMODE {
        e.cur_list.space_factor = 0;
    } else {
        e.cur_list.prev_depth = 0;
    }
    let g = e.al().glues[0];
    e.tail_append(glue_node(g));
    e.al().cur_align = Some(0);
    e.al().adjust.clear();
    e.al().pre_adjust.clear();
    init_span(e, 0);
}

/// TeX's `init_span` (§787).
fn init_span(e: &mut Engine, p: usize) {
    e.push_nest();
    if e.mode() == -HMODE {
        e.cur_list.space_factor = 1000;
    } else {
        e.cur_list.prev_depth = IGNORE_DEPTH;
        e.normal_paragraph();
    }
    e.al().cur_span = p;
}

/// TeX's `init_col` (§788).
fn init_col(e: &mut Engine) {
    let c = e.al().cur_align.unwrap();
    let cmd = e.cur_cmd as u32;
    e.al().records[c].extra_info = cmd;
    if e.cur_cmd == OMIT {
        e.align_state = 0;
    } else {
        e.back_input();
        let u = e.al().records[c].u_part.clone();
        e.begin_token_list(u, U_TEMPLATE);
    }
}

/// §789: called by the scanner when a column's text ends.
pub fn insert_v_template(e: &mut Engine) {
    let ca = e.align.as_ref().and_then(|a| a.cur_align);
    let Some(c) = ca.filter(|_| e.scanner_status != ALIGNING) else {
        e.fatal_error("(interwoven alignment preambles are not allowed)");
        return;
    };
    let cmd = e.al().records[c].extra_info;
    e.al().records[c].extra_info = e.cur_chr;
    if cmd == OMIT as u32 {
        e.begin_token_list(Rc::from(vec![Token::Cs(FROZEN_END_TEMPLATE)]), V_TEMPLATE);
    } else {
        let v = e.al().records[c].v_part.clone();
        e.begin_token_list(v, V_TEMPLATE);
    }
    e.align_state = 1_000_000;
}

/// TeX's `fin_col` (§791). Returns true if the row has ended too.
fn fin_col(e: &mut Engine) -> bool {
    let Some(c) = e.align.as_ref().and_then(|a| a.cur_align) else {
        e.confusion("endv");
        return false;
    };
    if e.align_state < 500_000 {
        e.fatal_error("(interwoven alignment preambles are not allowed)");
        return false;
    }
    let p = c + 1;
    // §792
    if p >= e.al().records.len() && e.al().records[c].extra_info < CR_CODE {
        if let Some(g) = e.al().cur_loop {
            // §793: lengthen the preamble periodically
            let a = e.al();
            let (u, v) = (a.records[g].u_part.clone(), a.records[g].v_part.clone());
            a.records.push(AlignRecord { width: NULL_FLAG, u_part: u, v_part: v, extra_info: 0, spans: Vec::new() });
            let ng = a.glues[g + 1];
            a.glues.push(ng);
            a.cur_loop = Some(g + 1);
        } else {
            e.print_err("Extra alignment tab has been changed to ");
            e.print_esc("cr");
            e.help(&[
                "You have given more \\span or & marks than there were",
                "in the preamble to the \\halign or \\valign now in progress.",
                "So I'll assume that you meant to type \\cr instead.",
            ]);
            e.al().records[c].extra_info = CR_CODE;
            e.error();
        }
    }
    if e.al().records[c].extra_info != SPAN_CODE {
        e.unsave();
        e.new_save_level(ALIGN_GROUP);
        // §796: package an unset box for the current column
        let list = std::mem::take(&mut e.cur_list.list);
        let (mut u, w);
        if e.mode() == -HMODE {
            e.adjust_tail = Some(std::mem::take(&mut e.al().adjust));
            e.pre_adjust_tail = Some(std::mem::take(&mut e.al().pre_adjust));
            u = e.hpack(list, 0, ADDITIONAL);
            w = u.width;
            let adj = e.adjust_tail.take().unwrap_or_default();
            e.al().adjust = adj;
            e.al().pre_adjust = e.pre_adjust_tail.take().unwrap_or_default();
        } else {
            u = e.vpackage(list, 0, ADDITIONAL, 0);
            w = u.height;
        }
        let mut n: u16 = 0;
        let cs = e.al().cur_span;
        if cs != c {
            // §798
            n = (c - cs) as u16;
            if n > 255 {
                e.confusion("256 spans");
            }
            let spans = &mut e.al().records[cs].spans;
            match spans.binary_search_by_key(&n, |s| s.0) {
                Ok(j) => {
                    if spans[j].1 < w {
                        spans[j].1 = w;
                    }
                }
                Err(j) => spans.insert(j, (n, w)),
            }
        } else if w > e.al().records[c].width {
            e.al().records[c].width = w;
        }
        let ts = e.total_stretch;
        let tsh = e.total_shrink;
        let so = order_of(&ts);
        let sho = order_of(&tsh);
        u.glue_order = so;
        u.glue_sign = sho;
        u.glue_set = 0.0;
        u.shift = 0;
        let unset = Node::Unset(Box::new(Unset { b: u, span: n as u8, stretch: ts[so as usize], shrink: tsh[sho as usize] }));
        e.pop_nest();
        e.tail_append(unset);
        // §795
        let g = e.al().glues[c + 1];
        e.tail_append(glue_node(g));
        if e.al().records[c].extra_info >= CR_CODE {
            return true;
        }
        init_span(e, p);
    }
    e.align_state = 1_000_000;
    e.get_nonblank_x_or_protected();
    e.al().cur_align = Some(p);
    init_col(e);
    false
}

/// TeX's `fin_row` (§799).
fn fin_row(e: &mut Engine) {
    let list = std::mem::take(&mut e.cur_list.list);
    if e.mode() == -HMODE {
        let p = e.hpack(list, 0, ADDITIONAL);
        e.pop_nest();
        let pre = std::mem::take(&mut e.al().pre_adjust);
        e.cur_list.list.extend(pre);
        e.append_to_vlist(Node::Unset(Box::new(Unset { b: p, ..Unset::default() })));
        let adj = std::mem::take(&mut e.al().adjust);
        e.cur_list.list.extend(adj);
    } else {
        let p = e.vpack(list, 0, ADDITIONAL);
        e.pop_nest();
        e.tail_append(Node::Unset(Box::new(Unset { b: p, ..Unset::default() })));
        e.cur_list.space_factor = 1000;
    }
    if let Some(t) = e.eq.toks[toks::EVERY_CR].clone() {
        e.begin_token_list(t, EVERY_CR_TEXT);
    }
    align_peek(e);
}

/// TeX's `do_endv` (§1131).
pub fn do_endv(e: &mut Engine) {
    let mut ok = false;
    for lvl in e.input.iter().rev() {
        match lvl {
            InputLevel::Toks { list, pos, kind, .. } => {
                let exhausted = *pos >= list.len();
                if *kind != V_TEMPLATE && exhausted {
                    continue;
                }
                ok = *kind == V_TEMPLATE && exhausted;
                break;
            }
            _ => break,
        }
    }
    if !ok {
        e.fatal_error("(interwoven alignment preambles are not allowed)");
        return;
    }
    if e.cur_group == ALIGN_GROUP {
        e.end_graf();
        if fin_col(e) {
            fin_row(e);
        }
    } else {
        e.off_save();
    }
}

/// TeX's `fin_align` (§800).
fn fin_align(e: &mut Engine) {
    if e.cur_group != ALIGN_GROUP {
        e.confusion("align1");
        return;
    }
    e.unsave();
    if e.cur_group != ALIGN_GROUP {
        e.confusion("align0");
        return;
    }
    let g = e.unsave();
    let (spec, dim) = (g.saved[1] as u8, g.saved[2]);
    let in_display = e.nest.last().map(|n| n.mode) == Some(MMODE);
    let o = if in_display { e.eq.dimen[dimen::DISPLAY_INDENT] } else { 0 };
    // §801: column widths
    let mut a = e.align.take().unwrap();
    let nrec = a.records.len();
    for i in 0..nrec {
        if a.records[i].width == NULL_FLAG {
            a.records[i].width = 0;
            a.glues[i + 1] = Glue::ZERO;
        }
        if !a.records[i].spans.is_empty() {
            // §803
            let t = a.records[i].width + a.glues[i + 1].width;
            let spans = std::mem::take(&mut a.records[i].spans);
            for (k, mut w) in spans {
                w -= t;
                let k2 = k - 1;
                if k2 == 0 {
                    if w > a.records[i + 1].width {
                        a.records[i + 1].width = w;
                    }
                } else {
                    let sp = &mut a.records[i + 1].spans;
                    match sp.binary_search_by_key(&k2, |s| s.0) {
                        Ok(j) => {
                            if w > sp[j].1 {
                                sp[j].1 = w;
                            }
                        }
                        Err(j) => sp.insert(j, (k2, w)),
                    }
                }
            }
        }
    }
    // §804: package the preamble to find the tabskip amounts
    let mut pre: Vec<Node> = Vec::with_capacity(2 * nrec + 1);
    let valign = e.mode() != -VMODE;
    for i in 0..nrec {
        pre.push(glue_node(a.glues[i]));
        let w = a.records[i].width;
        let b = if valign { BoxNode { height: w, ..BoxNode::default() } } else { BoxNode { width: w, ..BoxNode::default() } };
        pre.push(Node::Unset(Box::new(Unset { b, ..Unset::default() })));
    }
    pre.push(glue_node(a.glues[nrec]));
    e.align = Some(a);
    e.pack_begin_line = -e.cur_list.mode_line;
    let mut p;
    if !valign {
        let rule_save = e.eq.dimen[dimen::OVERFULL_RULE];
        e.eq.dimen[dimen::OVERFULL_RULE] = 0;
        p = e.hpack(pre, dim, spec);
        e.eq.dimen[dimen::OVERFULL_RULE] = rule_save;
    } else {
        p = e.vpack(pre, dim, spec);
        for n in p.list.iter_mut() {
            if let Node::Unset(u) = n {
                u.b.width = u.b.height;
                u.b.height = 0;
            }
        }
    }
    e.pack_begin_line = 0;
    // §805: set the glue in all the unset boxes of the current list
    let list = std::mem::take(&mut e.cur_list.list);
    let mut out = Vec::with_capacity(list.len());
    for q in list {
        match q {
            Node::Unset(row) => out.push(set_row(&p, *row, o, valign, in_display)),
            Node::Rule { mut width, mut height, mut depth } => {
                // §806
                if width == NULL_FLAG {
                    width = p.width;
                }
                if height == NULL_FLAG {
                    height = p.height;
                }
                if depth == NULL_FLAG {
                    depth = p.depth;
                }
                let r = Node::Rule { width, height, depth };
                if o != 0 {
                    let mut b = e.hpack(vec![r], 0, ADDITIONAL);
                    b.shift = o;
                    out.push(Node::HList(Box::new(b)));
                } else {
                    out.push(r);
                }
            }
            other => out.push(other),
        }
    }
    e.pop_alignment();
    // §812: insert the current list into its environment
    let (pd, sf, cl) = (e.cur_list.prev_depth, e.cur_list.space_factor, e.cur_list.clang);
    e.pop_nest();
    if e.mode() == MMODE {
        // §1206: finish an alignment in a display
        e.do_assignments();
        if e.cur_cmd != MATH_SHIFT {
            e.print_err("Missing $$ inserted");
            e.help(&["Displays can use special alignments (like \\eqalignno)", "only if nothing but the alignment itself is between $$'s."]);
            e.back_error();
        } else {
            e.check_dollar_follows();
        }
        e.pop_nest();
        e.tail_append(Node::Penalty(e.eq.int[int::PRE_DISPLAY_PENALTY]));
        e.tail_append(Node::new_param_glue(e.eq.glue[glue::ABOVE_DISPLAY_SKIP], glue::ABOVE_DISPLAY_SKIP));
        e.cur_list.list.extend(out);
        e.tail_append(Node::Penalty(e.eq.int[int::POST_DISPLAY_PENALTY]));
        e.tail_append(Node::new_param_glue(e.eq.glue[glue::BELOW_DISPLAY_SKIP], glue::BELOW_DISPLAY_SKIP));
        e.cur_list.prev_depth = pd;
        e.resume_after_display();
    } else {
        e.cur_list.prev_depth = pd;
        e.cur_list.space_factor = sf;
        e.cur_list.clang = cl;
        e.cur_list.list.extend(out);
        if e.mode() == VMODE {
            e.build_page();
        }
    }
}

/// §807–§810: turns an unset row into a box whose columns line up with `p`.
fn set_row(p: &BoxNode, row: Unset, o: Scaled, valign: bool, in_display: bool) -> Node {
    let mut q = row.b;
    if !valign {
        q.width = p.width;
        if in_display {
            q.lr = DLIST;
        }
    } else {
        q.height = p.height;
    }
    q.glue_order = p.glue_order;
    q.glue_sign = p.glue_sign;
    q.glue_set = p.glue_set;
    q.shift = o;
    let proto = &p.list;
    let old = std::mem::take(&mut q.list);
    let mut out = Vec::with_capacity(old.len());
    let mut si = 1usize;
    for item in old {
        let Node::Unset(r) = item else {
            out.push(item);
            continue;
        };
        let r = *r;
        // §808
        let pw = |k: usize| match &proto[k] {
            Node::Unset(u) => u.b.width,
            _ => 0,
        };
        let mut n = r.span;
        let mut t = pw(si);
        let w = t;
        let mut extra: Vec<Node> = Vec::new();
        let mut s = si;
        while n > 0 {
            n -= 1;
            // §809
            s += 1;
            let v = match &proto[s] {
                Node::Glue { glue, .. } => *glue,
                _ => Glue::ZERO,
            };
            extra.push(glue_node(v));
            t += v.width;
            if p.glue_sign == STRETCHING {
                if v.stretch_order == p.glue_order {
                    t += (p.glue_set * v.stretch as f64).round() as Scaled;
                }
            } else if p.glue_sign == SHRINKING && v.shrink_order == p.glue_order {
                t -= (p.glue_set * v.shrink as f64).round() as Scaled;
            }
            s += 1;
            let ws = pw(s);
            if !valign {
                extra.push(Node::HList(Box::new(BoxNode { width: ws, ..BoxNode::default() })));
            } else {
                extra.push(Node::VList(Box::new(BoxNode { height: ws, ..BoxNode::default() })));
            }
            t += ws;
        }
        let mut b = r.b;
        let (stretch, shrink) = (r.stretch, r.shrink);
        let nat = if !valign { b.width } else { b.height };
        if !valign {
            b.height = q.height;
            b.depth = q.depth;
        } else {
            b.width = q.width;
        }
        // §810/§811
        if t == nat {
            b.glue_sign = NORMAL;
            b.glue_order = NORMAL;
            b.glue_set = 0.0;
        } else if t > nat {
            b.glue_sign = STRETCHING;
            b.glue_set = if stretch == 0 { 0.0 } else { (t - nat) as f64 / stretch as f64 };
        } else {
            b.glue_order = b.glue_sign;
            b.glue_sign = SHRINKING;
            b.glue_set = if shrink == 0 {
                0.0
            } else if b.glue_order == NORMAL && nat - t > shrink {
                1.0
            } else {
                (nat - t) as f64 / shrink as f64
            };
        }
        if !valign {
            b.width = w;
        } else {
            b.height = w;
        }
        b.shift = 0;
        out.push(if !valign { Node::HList(Box::new(b)) } else { Node::VList(Box::new(b)) });
        out.extend(extra);
        si = s + 2;
    }
    q.list = out;
    if !valign {
        Node::HList(Box::new(q))
    } else {
        Node::VList(Box::new(q))
    }
}
