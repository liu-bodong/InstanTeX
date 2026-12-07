//! Breaking vertical lists into pages, the page builder and \shipout
//! (tex.web §967–§1028, §638–§640).

use crate::arith::*;
use crate::cmd::*;
use crate::engine::Engine;
use crate::eqtb::{dimen, glue, int, toks, Slot, Value, COUNT_BASE, SCALED_BASE, SKIP_BASE};
use crate::input::{BACKED_UP, OUTPUT_TEXT};
use crate::input::InputLevel;
use crate::maincontrol::{ADDITIONAL, EXACTLY};
use crate::node::*;
use std::collections::VecDeque;

pub const EMPTY: u8 = 0;
pub const INSERTS_ONLY: u8 = 1;
pub const BOX_THERE: u8 = 2;
const DEPLORABLE: i32 = 100000;

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct PageIns {
    pub n: u16,
    pub split_up: bool,
    pub height: Scaled,
    pub broken_ptr: Option<usize>,
    pub broken_ins: usize,
    pub last_ins_ptr: usize,
    pub best_ins_ptr: Option<usize>,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default)]
pub struct PageState {
    pub contents: u8,
    /// The current page (TeX's list from `page_head` to `page_tail`).
    pub list: Vec<Node>,
    /// page_goal, page_total, stretch (4 orders), page_shrink, page_depth
    pub so_far: [Scaled; 8],
    pub max_depth: Scaled,
    /// Index into `list` of the best break so far; `list.len()` means the node
    /// being contributed.
    pub best_break: Option<usize>,
    pub least_cost: i32,
    pub best_size: Scaled,
    pub last_glue: Option<Glue>,
    pub last_penalty: i32,
    pub last_kern: Scaled,
    /// e-TeX's `last_node_type` for `\lastnodetype` on the current page.
    pub last_node_type: i32,
    pub ins: Vec<PageIns>,
    pub best_height_plus_depth: Scaled,
}

impl PageState {
    pub fn new() -> PageState {
        PageState { least_cost: AWFUL_BAD, last_node_type: -1, ..PageState::default() }
    }
}

/// A page handed to the back end, with the geometry in force at \shipout time.
#[derive(Clone, Debug)]
pub struct ShippedPage {
    pub b: Box<Node>,
    /// Page size in sp (0 for pdfTeX-less defaults: A4).
    pub page_width: Scaled,
    pub page_height: Scaled,
    /// Position of TeX's reference point: \hoffset (+\pdfhorigin) from the left,
    /// \voffset (+\pdfvorigin) from the top.
    pub h_offset: Scaled,
    pub v_offset: Scaled,
    /// pdfTeX page data, resolved at shipping time.
    pub pdf: Option<Box<PdfPage>>,
    /// `appearance()`, once computed.
    pub appearance: std::cell::OnceCell<u64>,
}

impl ShippedPage {
    /// A hash of how the page looks: its boxes, glyphs, rules, glue and
    /// whatsits, size and offsets, but not where in the source they were
    /// made (SyncTeX tags), so that a page after an inserted line keeps its
    /// hash.
    pub fn appearance(&self) -> u64 {
        *self.appearance.get_or_init(|| {
            use std::fmt::Write as _;
            use std::hash::Hasher as _;
            let mut w = HashWriter(crate::fxhash::FxHasher::default());
            let _ = write!(w, "{} {} {} {} {:?}", self.page_width, self.page_height, self.h_offset, self.v_offset, self.pdf);
            hash_nodes(std::slice::from_ref(&*self.b), &mut w);
            w.0.finish()
        })
    }
}

struct HashWriter(crate::fxhash::FxHasher);

impl std::fmt::Write for HashWriter {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        std::hash::Hasher::write(&mut self.0, s.as_bytes());
        Ok(())
    }
}

fn hash_nodes(list: &[Node], w: &mut HashWriter) {
    use std::fmt::Write as _;
    for n in list {
        let _ = match n {
            Node::HList(b) | Node::VList(b) => {
                let kind = if matches!(n, Node::HList(_)) { 'h' } else { 'v' };
                let _ = write!(w, "{kind}{} {} {} {} {} {} {} {}[", b.width, b.height, b.depth, b.shift, b.glue_order, b.glue_sign, b.glue_set.to_bits(), b.lr);
                hash_nodes(&b.list, w);
                w.write_str("]")
            }
            Node::Glue { glue, subtype, leader, .. } => {
                let _ = write!(w, "g{glue:?} {subtype}[");
                if let Some(l) = leader {
                    hash_nodes(std::slice::from_ref(&**l), w);
                }
                w.write_str("]")
            }
            Node::Kern { width, subtype, .. } => write!(w, "k{width} {subtype};"),
            Node::Math { subtype, width, .. } => write!(w, "m{subtype} {width};"),
            Node::Disc { pre, post, replace } => {
                let _ = write!(w, "d{replace}[");
                hash_nodes(pre, w);
                let _ = w.write_str("|");
                hash_nodes(post, w);
                w.write_str("]")
            }
            other => write!(w, "{other:?};"),
        };
    }
}

/// What pdfTeX adds to a page: colour stack literals at its start, and the
/// values of \pdfpageattr and \pdfpageresources when it was shipped.
#[derive(Clone, Debug, Default)]
pub struct PdfPage {
    pub start_literals: Vec<(u8, Vec<u8>)>,
    pub page_attr: Vec<u8>,
    pub page_resources: Vec<u8>,
    pub number: i32,
    /// Object number reserved for this page by \pdfpageref or a `goto page` action.
    pub obj: i32,
    pub mag: i32,
}

fn x_over_n(x: Scaled, n: i32) -> Scaled {
    let mut err = false;
    crate::arith::x_over_n(x, n, &mut err).0
}

impl Engine {
    fn contrib(&mut self) -> &mut Vec<Node> {
        if self.nest.is_empty() {
            &mut self.cur_list.list
        } else {
            &mut self.nest[0].list
        }
    }

    pub fn prune_page_top(&mut self, list: Vec<Node>, split_top_skip: Glue, save: bool) -> Vec<Node> {
        let mut out = Vec::with_capacity(list.len() + 1);
        let mut it = list.into_iter();
        while let Some(p) = it.next() {
            match &p {
                Node::HList(_) | Node::VList(_) | Node::Rule { .. } => {
                    let h = match &p {
                        Node::HList(b) | Node::VList(b) => b.height,
                        Node::Rule { height, .. } => *height,
                        _ => 0,
                    };
                    let mut g = split_top_skip;
                    g.width = if g.width > h { g.width - h } else { 0 };
                    out.push(Node::new_param_glue(g, glue::SPLIT_TOP_SKIP));
                    out.push(p);
                    out.extend(it);
                    return out;
                }
                Node::Whatsit(_) | Node::Mark { .. } | Node::Ins { .. } => out.push(p),
                Node::Glue { .. } | Node::Kern { .. } | Node::Penalty(_) => {
                    if save {
                        self.split_disc.push(p);
                    }
                }
                _ => panic!("This can't happen (pruning)"),
            }
        }
        out
    }

    /// TeX's `vert_break` (§970). Returns the index of the best break, or None for the end.
    pub fn vert_break(&mut self, list: &mut [Node], h: Scaled, d: Scaled) -> Option<usize> {
        let mut prev_p: Option<usize> = None;
        let mut least_cost = AWFUL_BAD;
        let mut ah = [0 as Scaled; 7];
        let mut prev_dp: Scaled = 0;
        let mut best_place = None;
        let mut p = 0usize;
        loop {
            let pi: i32;
            let mut update_heights = false;
            let mut legal = true;
            if p >= list.len() {
                pi = EJECT_PENALTY;
            } else {
                match &list[p] {
                    Node::HList(b) | Node::VList(b) => {
                        ah[1] += prev_dp + b.height;
                        prev_dp = b.depth;
                        pi = 0;
                        legal = false;
                    }
                    Node::Rule { height, depth, .. } => {
                        ah[1] += prev_dp + *height;
                        prev_dp = *depth;
                        pi = 0;
                        legal = false;
                    }
                    Node::Whatsit(w) => {
                        if let Some((_, h, d)) = w.ref_dims() {
                            ah[1] += prev_dp + h;
                            prev_dp = d;
                        }
                        pi = 0;
                        legal = false;
                    }
                    Node::Mark { .. } | Node::Ins { .. } => {
                        pi = 0;
                        legal = false;
                    }
                    Node::Glue { .. } => {
                        let pb = prev_p.is_some_and(|q| list[q].precedes_break());
                        if pb {
                            pi = 0;
                        } else {
                            pi = 0;
                            legal = false;
                            update_heights = true;
                        }
                    }
                    Node::Kern { .. } => {
                        let t_glue = matches!(list.get(p + 1), Some(Node::Glue { .. }));
                        pi = 0;
                        if !t_glue {
                            legal = false;
                            update_heights = true;
                        }
                    }
                    Node::Penalty(v) => pi = *v,
                    _ => panic!("This can't happen (vertbreak)"),
                }
            }
            if legal {
                // §974
                if pi < INF_PENALTY {
                    let cur_height = ah[1];
                    let mut b = if cur_height < h {
                        if ah[3] != 0 || ah[4] != 0 || ah[5] != 0 {
                            0
                        } else {
                            badness(h - cur_height, ah[2])
                        }
                    } else if cur_height - h > ah[6] {
                        AWFUL_BAD
                    } else {
                        badness(cur_height - h, ah[6])
                    };
                    if b < AWFUL_BAD {
                        if pi <= EJECT_PENALTY {
                            b = pi;
                        } else if b < INF_BAD {
                            b += pi;
                        } else {
                            b = DEPLORABLE;
                        }
                    }
                    if b <= least_cost {
                        best_place = if p >= list.len() { None } else { Some(p) };
                        least_cost = b;
                        self.page.best_height_plus_depth = cur_height + prev_dp;
                    }
                    if b == AWFUL_BAD || pi <= EJECT_PENALTY {
                        return best_place;
                    }
                }
                if matches!(list[p], Node::Glue { .. } | Node::Kern { .. }) {
                    update_heights = true;
                }
            }
            if update_heights {
                // §976
                let w = match &mut list[p] {
                    Node::Kern { width, .. } => *width,
                    Node::Glue { glue: g, .. } => {
                        ah[2 + g.stretch_order as usize] += g.stretch;
                        ah[6] += g.shrink;
                        if g.shrink_order != NORMAL && g.shrink != 0 {
                            g.shrink_order = NORMAL;
                            let w = g.width;
                            self.print_err("Infinite glue shrinkage found in box being split");
                            self.help(&[r#"The box you are \vsplitting contains some infinitely"#, r#"shrinkable glue, e.g., `\vss' or `\vskip 0pt minus 1fil'."#, r#"Such glue doesn't belong there; but you can safely proceed,"#, r#"since the offensive shrinkability has been made finite."#]);
                            self.error();
                            w
                        } else {
                            g.width
                        }
                    }
                    _ => 0,
                };
                ah[1] += prev_dp + w;
                prev_dp = 0;
            }
            // not_found:
            if prev_dp > d {
                ah[1] += prev_dp - d;
                prev_dp = d;
            }
            prev_p = Some(p);
            p += 1;
        }
    }

    /// TeX's `vsplit` (§977).
    pub fn vsplit(&mut self, n: usize, h: Scaled) -> Option<Node> {
        self.cur_mark[3] = None;
        self.cur_mark[4] = None;
        for c in self.marks.values_mut() {
            c[3] = None;
            c[4] = None;
        }
        self.split_disc.clear();
        let v = self.eq.boxes[n].take()?;
        let mut v = match *v {
            Node::VList(b) => b,
            other => {
                self.eq.boxes[n] = Some(Box::new(other));
                self.print_err("");
                self.help(&[r#"The box you are trying to split is an \hbox."#, r#"I can't split such a box, so I'll leave it alone."#]);
                self.print_esc("vsplit");
                self.print(" needs a ");
                self.print_esc("vbox");
                self.error();
                return None;
            }
        };
        let smd = self.eq.dimen[dimen::SPLIT_MAX_DEPTH];
        let mut list = std::mem::take(&mut v.list);
        let q = self.vert_break(&mut list, h, smd);
        let k = q.unwrap_or(list.len());
        let rest = list.split_off(k);
        for p in &list {
            if let Node::Mark { class, toks } = p {
                let m = if *class == 0 { &mut self.cur_mark } else { self.marks.entry(*class).or_default() };
                if m[3].is_none() {
                    m[3] = Some(toks.clone());
                }
                m[4] = Some(toks.clone());
            }
        }
        let sts = self.eq.glue[glue::SPLIT_TOP_SKIP];
        let save = self.eq.int[int::SAVING_VDISCARDS] > 0;
        let rest = self.prune_page_top(rest, sts, save);
        if rest.is_empty() {
            self.eq.boxes[n] = None;
        } else {
            let b = self.vpack(rest, 0, ADDITIONAL);
            self.eq.boxes[n] = Some(Box::new(Node::VList(Box::new(b))));
        }
        let b = self.vpackage(list, h, EXACTLY, smd);
        Some(Node::VList(Box::new(b)))
    }

    fn print_totals(&mut self) {
        let s = self.page.so_far;
        self.print_scaled(s[1]);
        for (i, u) in [(2, ""), (3, "fil"), (4, "fill"), (5, "filll")] {
            if s[i] != 0 {
                self.print(" plus ");
                self.print_scaled(s[i]);
                self.print(u);
            }
        }
        if s[6] != 0 {
            self.print(" minus ");
            self.print_scaled(s[6]);
        }
    }

    /// "Show the status of the current page" (§986), used by \showlists.
    pub fn show_page_status(&mut self) {
        if !self.page.list.is_empty() {
            self.print_nl("### current page:");
            if self.output_active {
                self.print(" (held over for next output)");
            }
            let l = self.page.list.clone();
            self.show_box_list(&l);
            if self.page.contents > EMPTY {
                self.print_nl("total height ");
                self.print_totals();
                self.print_nl(" goal height ");
                self.print_scaled(self.page.so_far[0]);
                let ins = self.page.ins.clone();
                for r in ins {
                    self.print_ln();
                    self.print_esc("insert");
                    let t = r.n as usize;
                    self.print_int(t as i64);
                    self.print(" adds ");
                    let c = self.eq.int[COUNT_BASE + t];
                    let v = if c == 1000 { r.height } else { x_over_n(r.height, 1000) * c };
                    self.print_scaled(v);
                    if r.split_up {
                        let mut cnt = 0;
                        for q in self.page.list[..=r.broken_ins.min(self.page.list.len().saturating_sub(1))].iter() {
                            if matches!(q, Node::Ins { number, .. } if *number == r.n) {
                                cnt += 1;
                            }
                        }
                        self.print(", #");
                        self.print_int(cnt);
                        self.print(" might split");
                    }
                }
            }
        }
    }

    fn freeze_page_specs(&mut self, s: u8) {
        self.page.contents = s;
        self.page.so_far[0] = self.eq.dimen[dimen::VSIZE];
        self.page.max_depth = self.eq.dimen[dimen::MAX_DEPTH];
        self.page.so_far[7] = 0;
        for i in 1..=6 {
            self.page.so_far[i] = 0;
        }
        self.page.least_cost = AWFUL_BAD;
        if self.eq.int[int::TRACING_PAGES] > 0 {
            let old = self.begin_diagnostic();
            self.print_nl("%% goal height=");
            self.print_scaled(self.page.so_far[0]);
            self.print(", max depth=");
            self.print_scaled(self.page.max_depth);
            self.end_diagnostic(false, old);
        }
    }

    fn box_error(&mut self, n: usize) {
        self.error();
        let old = self.begin_diagnostic();
        self.print_nl("The following box has been deleted:");
        if let Some(b) = self.eq.boxes[n].take() {
            self.show_box(&b);
        }
        self.end_diagnostic(true, old);
    }

    fn ensure_vbox(&mut self, n: usize) {
        if matches!(self.eq.boxes[n].as_deref(), Some(Node::HList(_))) {
            self.print_err("Insertions can only be added to a vbox");
            self.help(&["Tut tut: You're trying to \\insert into a", "\\box register that now contains an \\hbox.", "Proceed, and I'll discard its present contents."]);
            self.box_error(n);
        }
    }

    /// TeX's `build_page` (§994).
    pub fn build_page(&mut self) {
        if self.contrib().is_empty() || self.output_active {
            return;
        }
        let mut contrib: VecDeque<Node> = std::mem::take(self.contrib()).into();
        'outer: while let Some(p) = contrib.front() {
            // §996
            self.page.last_glue = None;
            self.page.last_penalty = 0;
            self.page.last_kern = 0;
            self.page.last_node_type = p.tex_type().map_or(0, |t| t as i32 + 1);
            match p {
                Node::Glue { glue: g, .. } => self.page.last_glue = Some(*g),
                Node::Penalty(v) => self.page.last_penalty = *v,
                Node::Kern { width, .. } => self.page.last_kern = *width,
                _ => {}
            }
            // §1000
            enum Act {
                Done1,
                Contribute,
                UpdateHeights,
                Break(i32),
            }
            let contents = self.page.contents;
            let act = match p {
                Node::HList(_) | Node::VList(_) | Node::Rule { .. } => {
                    let (h, d) = crate::pack::node_hd(p);
                    if contents < BOX_THERE {
                        // §1001
                        if contents == EMPTY {
                            self.freeze_page_specs(BOX_THERE);
                        } else {
                            self.page.contents = BOX_THERE;
                        }
                        let mut g = self.eq.glue[glue::TOP_SKIP];
                        g.width = if g.width > h { g.width - h } else { 0 };
                        contrib.push_front(Node::new_param_glue(g, glue::TOP_SKIP));
                        continue 'outer;
                    }
                    self.page.so_far[1] += self.page.so_far[7] + h;
                    self.page.so_far[7] = d;
                    Act::Contribute
                }
                Node::Whatsit(w) => {
                    if let Some((_, h, d)) = w.ref_dims() {
                        self.page.so_far[1] += self.page.so_far[7] + h;
                        self.page.so_far[7] = d;
                    }
                    Act::Contribute
                }
                Node::Glue { .. } => {
                    if contents < BOX_THERE {
                        Act::Done1
                    } else if self.page.list.last().is_some_and(|t| t.precedes_break()) {
                        Act::Break(0)
                    } else {
                        Act::UpdateHeights
                    }
                }
                Node::Kern { .. } => {
                    if contents < BOX_THERE {
                        Act::Done1
                    } else if contrib.len() == 1 {
                        *self.contrib() = contrib.into();
                        return;
                    } else if matches!(contrib[1], Node::Glue { .. }) {
                        Act::Break(0)
                    } else {
                        Act::UpdateHeights
                    }
                }
                Node::Penalty(v) => {
                    if contents < BOX_THERE {
                        Act::Done1
                    } else {
                        Act::Break(*v)
                    }
                }
                Node::Mark { .. } => Act::Contribute,
                Node::Ins { .. } => {
                    self.append_insertion(&mut contrib);
                    Act::Contribute
                }
                _ => panic!("This can't happen (page)"),
            };
            let mut act = act;
            if let Act::Break(pi) = act {
                // §1005
                if pi < INF_PENALTY {
                    let s = self.page.so_far;
                    let b = if s[1] < s[0] {
                        if s[3] != 0 || s[4] != 0 || s[5] != 0 {
                            0
                        } else {
                            badness(s[0] - s[1], s[2])
                        }
                    } else if s[1] - s[0] > s[6] {
                        AWFUL_BAD
                    } else {
                        badness(s[1] - s[0], s[6])
                    };
                    let mut c = if b < AWFUL_BAD {
                        if pi <= EJECT_PENALTY {
                            pi
                        } else if b < INF_BAD {
                            b + pi + self.insert_penalties
                        } else {
                            DEPLORABLE
                        }
                    } else {
                        b
                    };
                    if self.insert_penalties >= 10000 {
                        c = AWFUL_BAD;
                    }
                    if self.eq.int[int::TRACING_PAGES] > 0 {
                        let old = self.begin_diagnostic();
                        self.print_nl("%");
                        self.print(" t=");
                        self.print_totals();
                        self.print(" g=");
                        self.print_scaled(self.page.so_far[0]);
                        self.print(" b=");
                        if b == AWFUL_BAD {
                            self.print_char(b'*');
                        } else {
                            self.print_int(b as i64);
                        }
                        self.print(" p=");
                        self.print_int(pi as i64);
                        self.print(" c=");
                        if c == AWFUL_BAD {
                            self.print_char(b'*');
                        } else {
                            self.print_int(c as i64);
                        }
                        if c <= self.page.least_cost {
                            self.print_char(b'#');
                        }
                        self.end_diagnostic(false, old);
                    }
                    if c <= self.page.least_cost {
                        self.page.best_break = Some(self.page.list.len());
                        self.page.best_size = self.page.so_far[0];
                        self.page.least_cost = c;
                        for r in self.page.ins.iter_mut() {
                            r.best_ins_ptr = Some(r.last_ins_ptr);
                        }
                    }
                    if c == AWFUL_BAD || pi <= EJECT_PENALTY {
                        *self.contrib() = contrib.into();
                        self.fire_up();
                        if self.output_active {
                            return;
                        }
                        contrib = std::mem::take(self.contrib()).into();
                        continue 'outer;
                    }
                }
                act = if matches!(contrib[0], Node::Glue { .. } | Node::Kern { .. }) { Act::UpdateHeights } else { Act::Contribute };
            }
            match act {
                Act::Done1 => {
                    let p = contrib.pop_front();
                    if self.eq.int[int::SAVING_VDISCARDS] > 0 {
                        self.page_disc.extend(p);
                    }
                    continue 'outer;
                }
                Act::UpdateHeights => {
                    // §1004
                    let w = match &mut contrib[0] {
                        Node::Kern { width, .. } => *width,
                        Node::Glue { glue: g, .. } => {
                            self.page.so_far[2 + g.stretch_order as usize] += g.stretch;
                            self.page.so_far[6] += g.shrink;
                            let w = g.width;
                            if g.shrink_order != NORMAL && g.shrink != 0 {
                                g.shrink_order = NORMAL;
                                self.print_err("Infinite glue shrinkage found on current page");
                                self.help(&[r#"The page about to be output contains some infinitely"#, r#"shrinkable glue, e.g., `\vss' or `\vskip 0pt minus 1fil'."#, r#"Such glue doesn't belong there; but you can safely proceed,"#, r#"since the offensive shrinkability has been made finite."#]);
                                self.error();
                            }
                            w
                        }
                        _ => 0,
                    };
                    self.page.so_far[1] += self.page.so_far[7] + w;
                    self.page.so_far[7] = 0;
                }
                _ => {}
            }
            // contribute: §1003
            if self.page.so_far[7] > self.page.max_depth {
                self.page.so_far[1] += self.page.so_far[7] - self.page.max_depth;
                self.page.so_far[7] = self.page.max_depth;
            }
            let p = contrib.pop_front().unwrap();
            self.page.list.push(p);
        }
        *self.contrib() = Vec::new();
    }

    /// §1008: the node at the front of `contrib` is an insertion.
    fn append_insertion(&mut self, contrib: &mut VecDeque<Node>) {
        if self.page.contents == EMPTY {
            self.freeze_page_specs(INSERTS_ONLY);
        }
        let (n, p_height, p_depth, float_cost) = match &contrib[0] {
            Node::Ins { number, height, depth, float_cost, .. } => (*number, *height, *depth, *float_cost),
            _ => unreachable!(),
        };
        let nn = n as usize;
        let ri = match self.page.ins.iter().position(|r| r.n >= n) {
            Some(i) if self.page.ins[i].n == n => i,
            pos => {
                // §1009
                let i = pos.unwrap_or(self.page.ins.len());
                self.ensure_vbox(nn);
                let height = match self.eq.boxes[nn].as_deref() {
                    Some(Node::HList(b)) | Some(Node::VList(b)) => b.height + b.depth,
                    _ => 0,
                };
                self.page.ins.insert(i, PageIns { n, split_up: false, height, broken_ptr: None, broken_ins: 0, last_ins_ptr: 0, best_ins_ptr: None });
                let q = self.eq.glue[SKIP_BASE + nn];
                let c = self.eq.int[COUNT_BASE + nn];
                let h = if c == 1000 { height } else { x_over_n(height, 1000) * c };
                self.page.so_far[0] -= h + q.width;
                self.page.so_far[2 + q.stretch_order as usize] += q.stretch;
                self.page.so_far[6] += q.shrink;
                if q.shrink_order != NORMAL && q.shrink != 0 {
                    self.print_err("Infinite glue shrinkage inserted from ");
                    self.help(&[r#"The correction glue for page breaking with insertions"#, r#"must have finite shrinkability. But you may proceed,"#, r#"since the offensive shrinkability has been made finite."#]);
                    self.print_esc("skip");
                    self.print_int(nn as i64);
                    self.error();
                }
                i
            }
        };
        if self.page.ins[ri].split_up {
            self.insert_penalties += float_cost;
            return;
        }
        let here = self.page.list.len();
        self.page.ins[ri].last_ins_ptr = here;
        let s = self.page.so_far;
        let delta = s[0] - s[1] - s[7] + s[6];
        let c = self.eq.int[COUNT_BASE + nn];
        let h = if c == 1000 { p_height } else { x_over_n(p_height, 1000) * c };
        let dimen_n = self.eq.dimen[SCALED_BASE + nn];
        if (h <= 0 || h <= delta) && p_height + self.page.ins[ri].height <= dimen_n {
            self.page.so_far[0] -= h;
            self.page.ins[ri].height += p_height;
        } else {
            // §1010
            let mut w = if c <= 0 {
                MAX_DIMEN
            } else {
                let mut w = s[0] - s[1] - s[7];
                if c != 1000 {
                    w = x_over_n(w, c) * 1000;
                }
                w
            };
            if w > dimen_n - self.page.ins[ri].height {
                w = dimen_n - self.page.ins[ri].height;
            }
            let mut ilist = match &mut contrib[0] {
                Node::Ins { list, .. } => std::mem::take(list),
                _ => unreachable!(),
            };
            let q = self.vert_break(&mut ilist, w, p_depth);
            let qpen = match q {
                None => Some(EJECT_PENALTY),
                Some(k) => match ilist[k] {
                    Node::Penalty(v) => Some(v),
                    _ => None,
                },
            };
            if let Node::Ins { list, .. } = &mut contrib[0] {
                *list = ilist;
            }
            self.page.ins[ri].height += self.page.best_height_plus_depth;
            if self.eq.int[int::TRACING_PAGES] > 0 {
                let old = self.begin_diagnostic();
                self.print_nl("% split");
                self.print_int(nn as i64);
                self.print(" to ");
                self.print_scaled(w);
                self.print_char(b',');
                self.print_scaled(self.page.best_height_plus_depth);
                self.print(" p=");
                match qpen {
                    Some(v) => self.print_int(v as i64),
                    None => self.print_char(b'0'),
                }
                self.end_diagnostic(false, old);
            }
            if c != 1000 {
                self.page.best_height_plus_depth = x_over_n(self.page.best_height_plus_depth, 1000) * c;
            }
            self.page.so_far[0] -= self.page.best_height_plus_depth;
            let r = &mut self.page.ins[ri];
            r.split_up = true;
            r.broken_ptr = q;
            r.broken_ins = here;
            if let Some(v) = qpen {
                self.insert_penalties += v;
            }
        }
    }

    /// TeX's `fire_up` (§1012). The node being contributed is at the front of the
    /// contribution list.
    fn fire_up(&mut self) {
        let len = self.page.list.len();
        let best = self.page.best_break.unwrap_or(len);
        // §1013
        let mut op = INF_PENALTY;
        if best == len {
            if let Some(Node::Penalty(v)) = self.contrib().first_mut() {
                op = *v;
                *v = INF_PENALTY;
            }
        } else if let Node::Penalty(v) = &mut self.page.list[best] {
            op = *v;
            *v = INF_PENALTY;
        }
        self.eq_define(Slot::Int(int::OUTPUT_PENALTY), Value::Int(op), true);
        if self.cur_mark[2].is_some() {
            self.cur_mark[0] = self.cur_mark[2].clone();
            self.cur_mark[1] = None;
        }
        // e-TeX's fire_up_init for the other mark classes
        for c in self.marks.values_mut() {
            if c[2].is_some() {
                c[1] = None;
                if c[2].as_ref().is_some_and(|t| t.is_empty()) {
                    c[2] = None;
                }
                c[0] = c[2].clone();
            }
        }
        // §1014
        if self.eq.boxes[255].is_some() {
            self.print_err("");
            self.print_esc("box");
            self.print("255 is not void");
            self.box_error(255);
        }
        self.insert_penalties = 0;
        let holding = self.eq.int[int::HOLDING_INSERTS] <= 0;
        let mut ins = std::mem::take(&mut self.page.ins);
        let mut queues: Vec<Option<Vec<Node>>> = vec![None; ins.len()];
        if holding {
            // §1018
            for (k, r) in ins.iter().enumerate() {
                if r.best_ins_ptr.is_some() {
                    let n = r.n as usize;
                    self.ensure_vbox(n);
                    let l = match self.eq.boxes[n].take().map(|b| *b) {
                        Some(Node::VList(b)) | Some(Node::HList(b)) => b.list,
                        _ => Vec::new(),
                    };
                    queues[k] = Some(l);
                }
            }
        }
        let mut page = std::mem::take(&mut self.page.list);
        let after = page.split_off(best.min(page.len()));
        let mut new_page = Vec::with_capacity(page.len());
        let mut held: Vec<Node> = Vec::new();
        for (i, mut p) in page.into_iter().enumerate() {
            match &mut p {
                Node::Ins { number, list, height, split_top, .. } if holding => {
                    // §1020
                    let k = ins.iter().position(|r| r.n == *number).unwrap();
                    let mut wait;
                    if ins[k].best_ins_ptr.is_none() {
                        wait = true;
                    } else {
                        wait = false;
                        let mut l = std::mem::take(list);
                        if ins[k].best_ins_ptr == Some(i) {
                            // §1021
                            if ins[k].split_up && ins[k].broken_ins == i {
                                if let Some(bp) = ins[k].broken_ptr {
                                    let rest = l.split_off(bp.min(l.len()));
                                    let rem = self.prune_page_top(rest, *split_top, false);
                                    if !rem.is_empty() {
                                        let b = self.vpack(rem, 0, ADDITIONAL);
                                        *height = b.height + b.depth;
                                        *list = b.list;
                                        wait = true;
                                    }
                                }
                            }
                            ins[k].best_ins_ptr = None;
                            let q = queues[k].as_mut().unwrap();
                            q.append(&mut l);
                            let ql = std::mem::take(q);
                            let b = self.vpack(ql, 0, ADDITIONAL);
                            self.eq.boxes[*number as usize] = Some(Box::new(Node::VList(Box::new(b))));
                        } else {
                            queues[k].as_mut().unwrap().append(&mut l);
                        }
                    }
                    if wait {
                        held.push(p);
                        self.insert_penalties += 1;
                    }
                }
                Node::Mark { class, toks } => {
                    let m = if *class == 0 { &mut self.cur_mark } else { self.marks.entry(*class).or_default() };
                    if m[1].is_none() {
                        m[1] = Some(toks.clone());
                    }
                    m[2] = Some(toks.clone());
                    new_page.push(p);
                }
                _ => new_page.push(p),
            }
        }
        // §1017
        if !after.is_empty() {
            let c = self.contrib();
            let mut v = after;
            v.append(c);
            *c = v;
        }
        let save_vbadness = self.eq.int[int::VBADNESS];
        let save_vfuzz = self.eq.dimen[dimen::VFUZZ];
        self.eq.int[int::VBADNESS] = INF_BAD;
        self.eq.dimen[dimen::VFUZZ] = MAX_DIMEN;
        let (bs, md) = (self.page.best_size, self.page.max_depth);
        let b = self.vpackage(new_page, bs, EXACTLY, md);
        self.eq.int[int::VBADNESS] = save_vbadness;
        self.eq.dimen[dimen::VFUZZ] = save_vfuzz;
        self.eq.boxes[255] = Some(Box::new(Node::VList(Box::new(b))));
        // §991 start a new current page
        self.page.contents = EMPTY;
        self.page.list = held;
        self.page.last_glue = None;
        self.page.last_penalty = 0;
        self.page.last_kern = 0;
        self.page.last_node_type = -1;
        self.page.so_far[7] = 0;
        self.page.max_depth = 0;
        self.page.best_break = None;
        ins.clear();
        self.page.ins = ins;
        if self.cur_mark[0].is_some() && self.cur_mark[1].is_none() {
            self.cur_mark[1] = self.cur_mark[0].clone();
        }
        for c in self.marks.values_mut() {
            if c[0].is_some() && c[1].is_none() {
                c[1] = c[0].clone();
            }
        }
        if let Some(out) = self.eq.toks[toks::OUTPUT_ROUTINE].clone() {
            if self.dead_cycles >= self.eq.int[int::MAX_DEAD_CYCLES] {
                self.print_err("Output loop---");
                self.help(&[r#"I've concluded that your \output is awry; it never does a"#, r#"\shipout, so I'm shipping \box255 out myself. Next time"#, r#"increase \maxdeadcycles if you want me to be more patient!"#]);
                self.print_int(self.dead_cycles as i64);
                self.print(" consecutive dead cycles");
                self.error();
            } else {
                // §1025
                self.output_active = true;
                self.dead_cycles += 1;
                self.push_nest();
                self.cur_list.mode = -VMODE;
                self.cur_list.prev_depth = IGNORE_DEPTH;
                self.cur_list.mode_line = -self.line();
                self.begin_token_list(out, OUTPUT_TEXT);
                self.new_save_level(OUTPUT_GROUP);
                self.normal_paragraph();
                self.scan_left_brace();
                return;
            }
        }
        // §1023
        if !self.page.list.is_empty() {
            let held = std::mem::take(&mut self.page.list);
            let c = self.contrib();
            let mut v = held;
            v.append(c);
            *c = v;
        }
        self.page_disc.clear();
        if let Some(b) = self.eq.boxes[255].take() {
            self.ship_out(*b);
        }
    }

    /// §1100: resume the page builder after an output routine has come to an end.
    pub fn resume_page_builder(&mut self) {
        let ok = match self.input.last() {
            Some(InputLevel::Toks { list, pos, kind, .. }) => *pos >= list.len() && (*kind == OUTPUT_TEXT || *kind == BACKED_UP),
            _ => false,
        };
        if !ok {
            self.print_err("Unbalanced output routine");
            self.help(&[r#"Your sneaky output routine has problematic {'s and/or }'s."#, r#"I can't handle that very well; good luck."#]);
            self.error();
            loop {
                let done = match self.input.last() {
                    Some(InputLevel::Toks { list, pos, .. }) => *pos >= list.len(),
                    _ => true,
                };
                if done || self.stop_requested {
                    break;
                }
                self.get_token();
            }
        }
        self.end_token_list();
        self.end_graf();
        self.unsave();
        self.output_active = false;
        self.insert_penalties = 0;
        if self.eq.boxes[255].is_some() {
            self.print_err("Output routine didn't use all of ");
            self.print_esc("box");
            self.print_int(255);
            self.box_error(255);
        }
        let cur = std::mem::take(&mut self.cur_list.list);
        self.page.list.extend(cur);
        if !self.page.list.is_empty() {
            let held = std::mem::take(&mut self.page.list);
            let c = &mut self.nest[0].list;
            let mut v = held;
            v.append(c);
            *c = v;
        }
        self.page_disc.clear();
        self.pop_nest();
        self.build_page();
    }

    /// TeX's `ship_out` (§638): reports the page, performs \write/\openout/\closeout,
    /// and hands the box to the back end.
    pub fn ship_out(&mut self, p: Node) {
        if self.pdf.decimal_digits.is_none() {
            self.pdf.decimal_digits = Some(self.eq.int[int::PDF_DECIMAL_DIGITS].clamp(0, 4) as u8);
        }
        if self.eq.int[int::TRACING_OUTPUT] > 0 {
            self.print_nl("");
            self.print_ln();
            self.print("Completed box being shipped out");
        }
        if self.term_offset > self.max_print_line - 9 {
            self.print_ln();
        } else if self.term_offset > 0 || self.file_offset > 0 {
            self.print_char(b' ');
        }
        self.print_char(b'[');
        let mut j = 9;
        while self.eq.int[COUNT_BASE + j] == 0 && j > 0 {
            j -= 1;
        }
        for k in 0..=j {
            self.print_int(self.eq.int[COUNT_BASE + k] as i64);
            if k < j {
                self.print_char(b'.');
            }
        }
        if self.eq.int[int::TRACING_OUTPUT] > 0 {
            self.print_char(b']');
            let old = self.begin_diagnostic();
            self.show_box(&p);
            self.end_diagnostic(true, old);
        }
        // §640
        let (h, d, w) = match &p {
            Node::HList(b) | Node::VList(b) => (b.height, b.depth, b.width),
            _ => (0, 0, 0),
        };
        let vo = self.eq.dimen[dimen::V_OFFSET];
        let ho = self.eq.dimen[dimen::H_OFFSET];
        if h > MAX_DIMEN || d > MAX_DIMEN || h + d + vo > MAX_DIMEN || w + ho > MAX_DIMEN {
            self.print_err("Huge page cannot be shipped out");
            self.help(&[r#"The page just created is more than 18 feet tall or"#, r#"more than 18 feet wide, so I suspect something went wrong."#]);
            self.error();
            if self.eq.int[int::TRACING_OUTPUT] <= 0 {
                let old = self.begin_diagnostic();
                self.print_nl("The following box has been deleted:");
                self.show_box(&p);
                self.end_diagnostic(true, old);
            }
        } else {
            let mut p = p;
            let mut pw = self.eq.dimen[dimen::PDF_PAGE_WIDTH];
            let mut ph = self.eq.dimen[dimen::PDF_PAGE_HEIGHT];
            let (mut hoff, mut voff) = (ho + crate::pdf::ONE_INCH, vo + crate::pdf::ONE_INCH);
            let pdf_page = if self.etex {
                // pdfTeX's page geometry (§"Calculate page dimensions and margins")
                hoff = self.eq.dimen[dimen::PDF_H_ORIGIN] + ho;
                voff = self.eq.dimen[dimen::PDF_V_ORIGIN] + vo;
                if pw == 0 {
                    pw = w + 2 * hoff;
                }
                if ph == 0 {
                    ph = h + d + 2 * voff;
                }
                let start_literals = self.pdf_ship_prepare();
                let number = self.total_pages + 1;
                let obj = self.pdf.page_obj(number);
                let page_attr = match self.eq.toks[crate::eqtb::toks::PDF_PAGE_ATTR].clone() {
                    Some(t) => self.tokens_to_string(&t),
                    None => Vec::new(),
                };
                let page_resources = match self.eq.toks[crate::eqtb::toks::PDF_PAGE_RESOURCES].clone() {
                    Some(t) => self.tokens_to_string(&t),
                    None => Vec::new(),
                };
                Some(Box::new(PdfPage { start_literals, page_attr, page_resources, number, obj, mag: self.eq.int[int::MAG] }))
            } else {
                None
            };
            let pdf_out = pdf_page.is_some() && self.eq.int[int::PDF_OUTPUT] > 0;
            self.pdf.pos_stack.clear();
            self.run_whatsits(&mut p, hoff, voff, ph, pdf_out);
            self.run_form_whatsits(pdf_out, ph);
            let mut page_group = false;
            for (name, group) in std::mem::take(&mut self.pdf.image_notes) {
                self.print(" <");
                self.print(&name);
                if group {
                    if page_group && self.eq.int[int::PDF_SUPPRESS_WARNING_PAGE_GROUP] <= 0 {
                        self.print_ln();
                        self.print_ln();
                        self.print(&format!("pdfTeX warning: {} (file {name}): PDF inclusion: multiple pdfs with page group included in a single page", self.invocation_name));
                        self.print_ln();
                    }
                    page_group = true;
                }
                self.print(">");
            }
            if let Some(mut st) = self.synctex.take() {
                if let Node::HList(b) | Node::VList(b) = &mut p {
                    if b.src == 0 {
                        b.src = self.synctex_src();
                    }
                }
                st.sheet(self.total_pages as usize + 1, &p, hoff, voff, &self.fonts);
                self.synctex = Some(st);
            }
            self.shipped.push(std::rc::Rc::new(ShippedPage { b: Box::new(p), page_width: pw, page_height: ph, h_offset: hoff, v_offset: voff, pdf: pdf_page, appearance: Default::default() }));
            self.total_pages += 1;
        }
        if self.eq.int[int::TRACING_OUTPUT] <= 0 {
            self.print_char(b']');
        }
        self.dead_cycles = 0;
    }

    /// pdfTeX prints `{file.enc}` when a re-encoded font is first used.
    /// pdfTeX also reads its font map when the first font is used, and says so.
    /// pdfTeX's `literal` for a \special: `PDF:` and `pdf:` specials become
    /// PDF literals (`direct:` and `page:` select the mode); others are
    /// ignored, with a warning unless they are `src:` specials or empty.
    fn pdf_special(&mut self, w: &mut crate::node::Whatsit) {
        use crate::node::{PdfData, Whatsit, DIRECT_ALWAYS, DIRECT_PAGE, SET_ORIGIN};
        let Whatsit::Special { toks } = w else { return };
        let t = toks.clone();
        let s = self.tokens_to_string(&t);
        if let Some(rest) = s.strip_prefix(b"PDF:").or_else(|| s.strip_prefix(b"pdf:")) {
            let (mode, rest) = if let Some(r) = rest.strip_prefix(b"direct:") {
                (DIRECT_ALWAYS, r)
            } else if let Some(r) = rest.strip_prefix(b"page:") {
                (DIRECT_PAGE, r)
            } else {
                (SET_ORIGIN, rest)
            };
            *w = Whatsit::PdfLiteral { mode, late: false, data: PdfData::Str(rest.to_vec()) };
            return;
        }
        if !(s.is_empty() || s.starts_with(b"SRC:") || s.starts_with(b"src:")) {
            self.print_nl("Non-PDF special ignored!");
            self.print_nl("<special> ");
            let shown = s[..s.len().min(64)].to_vec();
            self.print_bytes(&shown);
            self.print_ln();
        }
    }

    pub(crate) fn font_first_used(&mut self, f: u16) {
        // An expanded font is drawn with its base font.
        let b = self.fonts.get(f as usize).map_or(0, |x| x.ex.blink);
        let f = if b != 0 { b as u16 } else { f };
        if !self.fonts_shipped.insert(f) {
            return;
        }
        if !self.map_file_reported {
            self.map_file_reported = true;
            if let Some(path) = crate::pdf::map_file_path(&self.finder) {
                self.print_char(b'{');
                self.print(&path.display().to_string());
                self.print_char(b'}');
            }
        }
        let map = crate::pdf::font_map(&self.finder);
        let Some(font) = self.fonts.get(f as usize) else { return };
        let name = String::from_utf8_lossy(&font.name).into_owned();
        let enc = |n: &str| map.get(n).and_then(|e| e.enc);
        // A virtual font's encodings are those of the fonts it draws with.
        let mut names = vec![name.clone()];
        if enc(&name).is_none() {
            names = crate::vf::base_names(&self.finder, &name);
        }
        for name in names {
            let Some(enc) = enc(&name) else { continue };
            if self.encodings_shipped.insert(enc.clone()) {
                if let Some(path) = self.finder.find(&enc, "", "fonts/enc") {
                    self.print_char(b'{');
                    self.print(&path.display().to_string());
                    self.print_char(b'}');
                }
            }
        }
    }

    /// Resolves the whatsits of the forms first used on the page just shipped,
    /// and of forms they use in turn, after the page, as pdfTeX ships them.
    fn run_form_whatsits(&mut self, pdf_out: bool, page_height: Scaled) {
        while !self.pdf.forms_pending.is_empty() {
            for n in std::mem::take(&mut self.pdf.forms_pending) {
                self.pdf.form_page_height.insert(n, page_height);
                self.pdf.pos_stack.clear();
                let Some(crate::pdfext::PdfObj::XForm { b, height, depth, .. }) = self.pdf.objs.get_mut(&n) else { continue };
                let mut bx = std::mem::replace(b, Box::new(Node::Penalty(0)));
                let h = *height + *depth;
                for cs in &mut self.pdf.color_stacks {
                    cs.form_stack.clear();
                    cs.form_current = cs.form_init.clone();
                }
                self.pdf.form_mode = true;
                self.run_whatsits(&mut bx, 0, 0, h, pdf_out);
                self.pdf.form_mode = false;
                if let Some(crate::pdfext::PdfObj::XForm { b, .. }) = self.pdf.objs.get_mut(&n) {
                    *b = bx;
                }
            }
        }
    }

    /// Executes \openout, \write and \closeout nodes in shipping order (§1366),
    /// and resolves pdfTeX's whatsits (late literals, colour stacks,
    /// \pdfsavepos), which need the position on the page.
    fn run_whatsits(&mut self, p: &mut Node, hoff: Scaled, voff: Scaled, page_height: Scaled, pdf_out: bool) {
        let v0 = match p {
            Node::HList(b) | Node::VList(b) => b.height,
            _ => 0,
        };
        let mut f = |x: crate::pdf::Visit| {
            use crate::node::Whatsit;
            let (w, h, v) = match x {
                crate::pdf::Visit::Char(font, ch) => {
                    if pdf_out {
                        self.font_first_used(font);
                    }
                    return self.fonts.get(font as usize).map_or(0, |x| x.char_width(ch));
                }
                crate::pdf::Visit::Whatsit(w, h, v) => (w, h, v),
            };
            match w {
                Whatsit::Open { .. } | Whatsit::Write { .. } | Whatsit::Close { .. } => self.out_what(w),
                Whatsit::LateSpecial { toks } => {
                    let t = toks.clone();
                    let s = self.expand_write_toks(&t);
                    *w = Whatsit::Special { toks: s.into() };
                    if pdf_out {
                        self.pdf_special(w);
                    }
                }
                Whatsit::Special { .. } => {
                    if pdf_out {
                        self.pdf_special(w);
                    }
                }
                Whatsit::Language { .. } => {}
                _ => self.pdf_ship_whatsit(w, (hoff + h, page_height - (voff + v))),
            }
            0
        };
        crate::pdf::walk_whatsits(p, 0, v0, &mut f);
    }
}
