//! Knuth–Plass line breaking (tex.web §813–§890) and post-hyphenation
//! (§891–§918), ported to index-based lists.

use crate::arith::*;
use crate::engine::Engine;
use crate::eqtb::{dimen, glue, int};
use std::rc::Rc;
use crate::maincontrol::EXACTLY;
use crate::node::*;
use crate::tfm::{Font, KERN_FLAG, LIG_TAG, NON_ADDRESS, NON_CHAR, STOP_FLAG};

const VERY_LOOSE_FIT: usize = 0;
const LOOSE_FIT: usize = 1;
const DECENT_FIT: usize = 2;
const TIGHT_FIT: usize = 3;
const MAX_HALFWORD: i32 = i32::MAX;

#[derive(Clone, Debug)]
struct Active {
    fitness: usize,
    hyphenated: bool,
    line_number: i32,
    total_demerits: i32,
    break_node: Option<usize>,
    /// e-TeX's `active_short` and `active_glue` (\lastlinefit).
    short: Scaled,
    glue: Scaled,
}

#[derive(Clone, Debug)]
enum Entry {
    Active(Active),
    Delta([Scaled; 9]),
}

#[derive(Clone, Debug)]
struct Passive {
    cur_break: usize,
    prev_break: Option<usize>,
    serial: i32,
}

struct Lb {
    active: Vec<Entry>,
    passive: Vec<Passive>,
    active_width: [Scaled; 9],
    background: [Scaled; 9],
    break_width: [Scaled; 9],
    minimal_demerits: [i32; 4],
    minimum_demerits: i32,
    best_place: [Option<usize>; 4],
    best_pl_line: [i32; 4],
    do_last_line_fit: bool,
    fill_width: [Scaled; 3],
    best_pl_short: [Scaled; 4],
    best_pl_glue: [Scaled; 4],
    disc_width: Scaled,
    /// The font stretch and shrink of `disc_width` (pdfTeX's `disc_width[7..8]`).
    disc_width_x: (Scaled, Scaled),
    /// \pdfadjustspacing > 1, \pdfprotrudechars, and the expansion limits seen.
    adjust: bool,
    protrude: i32,
    ep: crate::microtype::ExpandPars,
    easy_line: i32,
    last_special_line: i32,
    first_width: Scaled,
    second_width: Scaled,
    first_indent: Scaled,
    second_indent: Scaled,
    threshold: i32,
    second_pass: bool,
    final_pass: bool,
    pass_number: i32,
    printed_node: isize,
    no_shrink_error_yet: bool,
    cur_lang: u8,
    l_hyf: usize,
    r_hyf: usize,
    diag_old: u8,
    tracing: bool,
}

impl Lb {
    fn active_at(&self, r: usize) -> &Active {
        match &self.active[r] {
            Entry::Active(a) => a,
            Entry::Delta(_) => unreachable!(),
        }
    }
}

fn is_delta(e: &Entry) -> bool {
    matches!(e, Entry::Delta(_))
}

impl Engine {
    fn simple_width(&self, n: &Node, what: &str) -> Scaled {
        match n {
            Node::Char { font, ch } | Node::Lig { font, ch, .. } => self.fonts[*font as usize].char_width(*ch),
            Node::HList(b) | Node::VList(b) => b.width,
            Node::Rule { width, .. } | Node::Kern { width, .. } => *width,
            _ => panic!("This can't happen ({what})"),
        }
    }

    fn finite_shrink(&mut self, lb: &mut Lb, g: Glue) -> Glue {
        if lb.no_shrink_error_yet {
            lb.no_shrink_error_yet = false;
            if lb.tracing {
                self.end_diagnostic(true, lb.diag_old);
            }
            self.print_err("Infinite glue shrinkage found in a paragraph");
            self.help(&[r#"The paragraph just ended includes some glue that has"#, r#"infinite shrinkability, e.g., `\hskip 0pt minus 1fil'."#, r#"Such glue doesn't belong there---it allows a paragraph"#, r#"of any length to fit on one line. But it's safe to proceed,"#, r#"since the offensive shrinkability has been made finite."#]);
            self.error();
            if lb.tracing {
                lb.diag_old = self.begin_diagnostic();
            }
        }
        Glue { shrink_order: NORMAL, ..g }
    }

    /// TeX's `line_break` (§815). The current list is the horizontal list of the paragraph.
    pub fn line_break(&mut self, d: bool) {
        self.pack_begin_line = self.cur_list.mode_line;
        // §816
        let mut list = std::mem::take(&mut self.cur_list.list);
        match list.last() {
            Some(Node::Glue { .. }) => {
                *list.last_mut().unwrap() = Node::Penalty(INF_PENALTY);
            }
            _ => list.push(Node::Penalty(INF_PENALTY)),
        }
        list.push(Node::new_param_glue(self.eq.glue[glue::PAR_FILL_SKIP], glue::PAR_FILL_SKIP));
        let pg = self.cur_list.prev_graf;
        let init_cur_lang = (pg % 0o200000) as u8;
        let init_l_hyf = (pg / 0o20000000) as usize;
        let init_r_hyf = ((pg / 0o200000) % 0o100) as usize;
        self.pop_nest();

        // §827
        let tracing = self.eq.int[int::TRACING_PARAGRAPHS] > 0;
        let mut lb = Lb {
            active: Vec::new(),
            passive: Vec::new(),
            active_width: [0; 9],
            background: [0; 9],
            break_width: [0; 9],
            minimal_demerits: [AWFUL_BAD; 4],
            minimum_demerits: AWFUL_BAD,
            best_place: [None; 4],
            best_pl_line: [0; 4],
            do_last_line_fit: false,
            fill_width: [0; 3],
            best_pl_short: [0; 4],
            best_pl_glue: [0; 4],
            disc_width: 0,
            disc_width_x: (0, 0),
            adjust: self.eq.int[int::PDF_ADJUST_SPACING] > 1,
            protrude: self.eq.int[int::PDF_PROTRUDE_CHARS],
            ep: Default::default(),
            easy_line: 0,
            last_special_line: 0,
            first_width: 0,
            second_width: 0,
            first_indent: 0,
            second_indent: 0,
            threshold: 0,
            second_pass: false,
            final_pass: false,
            pass_number: 0,
            printed_node: -1,
            no_shrink_error_yet: true,
            cur_lang: init_cur_lang,
            l_hyf: init_l_hyf,
            r_hyf: init_r_hyf,
            diag_old: self.selector,
            tracing,
        };
        let mut ls = self.eq.glue[glue::LEFT_SKIP];
        let mut rs = self.eq.glue[glue::RIGHT_SKIP];
        if ls.shrink_order != NORMAL && ls.shrink != 0 {
            ls = self.finite_shrink(&mut lb, ls);
        }
        if rs.shrink_order != NORMAL && rs.shrink != 0 {
            rs = self.finite_shrink(&mut lb, rs);
        }
        lb.background[1] = ls.width + rs.width;
        lb.background[2 + ls.stretch_order as usize] += ls.stretch;
        lb.background[2 + rs.stretch_order as usize] += rs.stretch;
        lb.background[6] = ls.shrink + rs.shrink;
        // e-TeX: check for special treatment of the last line
        if self.eq.int[int::LAST_LINE_FIT] > 0 {
            if let Some(Node::Glue { glue: q, .. }) = list.last() {
                if q.stretch > 0 && q.stretch_order > NORMAL && lb.background[3] == 0 && lb.background[4] == 0 && lb.background[5] == 0 {
                    lb.do_last_line_fit = true;
                    lb.fill_width[(q.stretch_order - 1) as usize] = q.stretch;
                }
            }
        }

        // §848
        let hsize = self.eq.dimen[dimen::HSIZE];
        let hang_indent = self.eq.dimen[dimen::HANG_INDENT];
        let hang_after = self.eq.int[int::HANG_AFTER];
        let par_shape = self.eq.par_shape.clone();
        match &par_shape {
            None => {
                if hang_indent == 0 {
                    lb.last_special_line = 0;
                    lb.second_width = hsize;
                    lb.second_indent = 0;
                } else {
                    lb.last_special_line = hang_after.abs();
                    if hang_after < 0 {
                        lb.first_width = hsize - hang_indent.abs();
                        lb.first_indent = if hang_indent >= 0 { hang_indent } else { 0 };
                        lb.second_width = hsize;
                        lb.second_indent = 0;
                    } else {
                        lb.first_width = hsize;
                        lb.first_indent = 0;
                        lb.second_width = hsize - hang_indent.abs();
                        lb.second_indent = if hang_indent >= 0 { hang_indent } else { 0 };
                    }
                }
            }
            Some(sh) => {
                lb.last_special_line = sh.len() as i32 - 1;
                let (i, w) = sh[sh.len() - 1];
                lb.second_width = w;
                lb.second_indent = i;
            }
        }
        let looseness = self.eq.int[int::LOOSENESS];
        lb.easy_line = if looseness == 0 { lb.last_special_line } else { MAX_HALFWORD };

        // §863
        lb.threshold = self.eq.int[int::PRETOLERANCE];
        if lb.threshold >= 0 {
            if tracing {
                lb.diag_old = self.begin_diagnostic();
                self.print_nl("@firstpass");
            }
            lb.second_pass = false;
            lb.final_pass = false;
        } else {
            lb.threshold = self.eq.int[int::TOLERANCE];
            lb.second_pass = true;
            lb.final_pass = self.eq.dimen[dimen::EMERGENCY_STRETCH] <= 0;
            if tracing {
                lb.diag_old = self.begin_diagnostic();
            }
        }
        let prev_graf = self.cur_list.prev_graf;
        let best: (usize, i32);
        let mut hyphenated = false;
        loop {
            if lb.threshold > INF_BAD {
                lb.threshold = INF_BAD;
            }
            if lb.second_pass {
                lb.cur_lang = init_cur_lang;
                lb.l_hyf = init_l_hyf;
                lb.r_hyf = init_r_hyf;
                if !hyphenated {
                    // TeX hyphenates each word when the second pass reaches the glue
                    // before it. The outcome depends only on the word and on the
                    // language whatsits and math nodes before it, so doing all words
                    // in one sweep up front gives the same list without O(n^2) splicing.
                    hyphenated = true;
                    list = self.hyphenate_paragraph(&mut lb, list);
                    lb.cur_lang = init_cur_lang;
                    lb.l_hyf = init_l_hyf;
                    lb.r_hyf = init_r_hyf;
                }
            }
            lb.active.clear();
            lb.active.push(Entry::Active(Active { fitness: DECENT_FIT, hyphenated: false, line_number: prev_graf + 1, total_demerits: 0, break_node: None, short: 0, glue: 0 }));
            lb.active_width = lb.background;
            lb.passive.clear();
            lb.printed_node = -1;
            lb.pass_number = 0;
            self.font_in_short_display = 0;

            let mut cur_p = 0usize;
            let mut auto_breaking = true;
            let mut prev_p = 0usize;
            while cur_p < list.len() && !lb.active.is_empty() {
                // §867
                if list[cur_p].is_char() {
                    prev_p = cur_p;
                    while let Node::Char { font, ch } = list[cur_p] {
                        lb.active_width[1] += self.fonts[font as usize].char_width(ch);
                        if lb.adjust {
                            self.add_expand_width(&mut lb, &list, cur_p, 1);
                        }
                        cur_p += 1;
                    }
                }
                match &list[cur_p] {
                    Node::HList(b) | Node::VList(b) => lb.active_width[1] += b.width,
                    Node::Rule { width, .. } => lb.active_width[1] += *width,
                    Node::Whatsit(w) => {
                        if let Whatsit::Language { lang, lhm, rhm } = w {
                            lb.cur_lang = *lang as u8;
                            lb.l_hyf = *lhm as usize;
                            lb.r_hyf = *rhm as usize;
                        }
                        if let Some((ww, _, _)) = w.ref_dims() {
                            lb.active_width[1] += ww;
                        }
                    }
                    Node::Glue { glue: g, .. } => {
                        let mut g = *g;
                        // §868
                        if auto_breaking {
                            let pp = &list[prev_p];
                            let legal = pp.is_char() || pp.precedes_break() || matches!(pp, Node::Kern { subtype, .. } if *subtype != EXPLICIT);
                            if legal {
                                self.try_break(&mut lb, &list, cur_p, 0, false);
                            }
                        }
                        if g.shrink_order != NORMAL && g.shrink != 0 {
                            g = self.finite_shrink(&mut lb, g);
                            if let Node::Glue { glue: gg, .. } = &mut list[cur_p] {
                                *gg = g;
                            }
                        }
                        lb.active_width[1] += g.width;
                        lb.active_width[2 + g.stretch_order as usize] += g.stretch;
                        lb.active_width[6] += g.shrink;
                    }
                    Node::Kern { width, subtype, .. } => {
                        let w = *width;
                        if *subtype == EXPLICIT {
                            self.kern_break(&mut lb, &list, cur_p, auto_breaking);
                        } else if lb.adjust {
                            self.add_expand_width(&mut lb, &list, cur_p, 1);
                        }
                        lb.active_width[1] += w;
                    }
                    Node::Lig { font, ch, .. } => {
                        lb.active_width[1] += self.fonts[*font as usize].char_width(*ch);
                        if lb.adjust {
                            self.add_expand_width(&mut lb, &list, cur_p, 1);
                        }
                    }
                    Node::Disc { pre, replace, .. } => {
                        // §869
                        let replace = *replace as usize;
                        lb.disc_width = 0;
                        lb.disc_width_x = (0, 0);
                        if pre.is_empty() {
                            let p = self.eq.int[int::EX_HYPHEN_PENALTY];
                            self.try_break(&mut lb, &list, cur_p, p, true);
                        } else {
                            let mut dw = 0;
                            let mut dx = (0, 0);
                            for (k, n) in pre.iter().enumerate() {
                                dw += self.simple_width(n, "disc3");
                                if lb.adjust {
                                    let (a, b) = self.expand_width(&mut lb, pre, k);
                                    dx.0 += a;
                                    dx.1 += b;
                                }
                            }
                            lb.disc_width = dw;
                            lb.disc_width_x = dx;
                            lb.active_width[1] += dw;
                            lb.active_width[7] += dx.0;
                            lb.active_width[8] += dx.1;
                            let p = self.eq.int[int::HYPHEN_PENALTY];
                            self.try_break(&mut lb, &list, cur_p, p, true);
                            lb.active_width[1] -= dw;
                            lb.active_width[7] -= dx.0;
                            lb.active_width[8] -= dx.1;
                        }
                        let mut s = cur_p + 1;
                        for _ in 0..replace {
                            lb.active_width[1] += self.simple_width(&list[s], "disc4");
                            if lb.adjust {
                                self.add_expand_width(&mut lb, &list, s, 1);
                            }
                            s += 1;
                        }
                        prev_p = cur_p;
                        cur_p = s;
                        continue;
                    }
                    Node::Math { subtype, width, .. } => {
                        let w = *width;
                        auto_breaking = *subtype == AFTER;
                        self.kern_break(&mut lb, &list, cur_p, auto_breaking);
                        lb.active_width[1] += w;
                    }
                    Node::Penalty(pi) => {
                        let pi = *pi;
                        self.try_break(&mut lb, &list, cur_p, pi, false);
                    }
                    Node::Mark { .. } | Node::Ins { .. } | Node::Adjust { .. } => {}
                    _ => self.confusion("paragraph"),
                }
                prev_p = cur_p;
                cur_p += 1;
            }
            if cur_p >= list.len() {
                // §873
                let end = list.len();
                self.try_break(&mut lb, &list, end, EJECT_PENALTY, true);
                if !lb.active.is_empty() {
                    let mut fewest = AWFUL_BAD;
                    let mut best_bet = 0;
                    for (k, e) in lb.active.iter().enumerate() {
                        if let Entry::Active(a) = e {
                            if a.total_demerits < fewest {
                                fewest = a.total_demerits;
                                best_bet = k;
                            }
                        }
                    }
                    let mut best_line = lb.active_at(best_bet).line_number;
                    if looseness == 0 {
                        best = (best_bet, best_line);
                        break;
                    }
                    // §875
                    let mut actual_looseness = 0;
                    for (k, e) in lb.active.iter().enumerate() {
                        if let Entry::Active(a) = e {
                            let line_diff = a.line_number - best_line;
                            if (line_diff < actual_looseness && looseness <= line_diff) || (line_diff > actual_looseness && looseness >= line_diff) {
                                best_bet = k;
                                actual_looseness = line_diff;
                                fewest = a.total_demerits;
                            } else if line_diff == actual_looseness && a.total_demerits < fewest {
                                best_bet = k;
                                fewest = a.total_demerits;
                            }
                        }
                    }
                    best_line = lb.active_at(best_bet).line_number;
                    if actual_looseness == looseness || lb.final_pass {
                        best = (best_bet, best_line);
                        break;
                    }
                }
            }
            if !lb.second_pass {
                if tracing {
                    self.print_nl("@secondpass");
                }
                lb.threshold = self.eq.int[int::TOLERANCE];
                lb.second_pass = true;
                lb.final_pass = self.eq.dimen[dimen::EMERGENCY_STRETCH] <= 0;
            } else {
                if tracing {
                    self.print_nl("@emergencypass");
                }
                lb.background[2] += self.eq.dimen[dimen::EMERGENCY_STRETCH];
                lb.final_pass = true;
            }
        }
        if tracing {
            self.end_diagnostic(true, lb.diag_old);
        }
        if lb.do_last_line_fit {
            // e-TeX: adjust the final line of the paragraph
            let a = lb.active_at(best.0).clone();
            if a.short == 0 {
                lb.do_last_line_fit = false;
            } else if let Some(Node::Glue { glue: q, .. }) = list.last_mut() {
                q.width += a.short - a.glue;
                q.stretch = 0;
            }
        }
        // §878
        let mut breaks = Vec::new();
        let mut q = lb.active_at(best.0).break_node;
        while let Some(k) = q {
            breaks.push(lb.passive[k].cur_break);
            q = lb.passive[k].prev_break;
        }
        breaks.reverse();
        self.post_line_break(&lb, list, &breaks, best.1, d, ls, rs);
        self.pack_begin_line = 0;
    }

    /// Runs §894 at every glue node a second pass would visit, in order.
    fn hyphenate_paragraph(&mut self, lb: &mut Lb, list: Vec<Node>) -> Vec<Node> {
        let mut out: Vec<Node> = Vec::with_capacity(list.len() + list.len() / 8);
        let mut auto_breaking = true;
        let mut i = 0;
        let mut pending: Option<(usize, usize, Vec<Node>)> = None;
        while i < list.len() {
            match &list[i] {
                Node::Whatsit(Whatsit::Language { lang, lhm, rhm }) => {
                    lb.cur_lang = *lang as u8;
                    lb.l_hyf = *lhm as usize;
                    lb.r_hyf = *rhm as usize;
                }
                Node::Math { subtype, .. } => auto_breaking = *subtype == AFTER,
                Node::Glue { .. } if auto_breaking => pending = self.try_hyphenate(lb, &list, i),
                _ => {}
            }
            if let Some((start, end, nodes)) = pending.take() {
                // Copy the glue and anything up to the word, then the new word.
                out.extend(list[i..start].iter().cloned());
                // Whatsits skipped before the word were already applied by try_hyphenate.
                out.extend(nodes);
                i = end + 1;
                continue;
            }
            out.push(list[i].clone());
            i += 1;
        }
        out
    }

    /// The font stretch and shrink of `list[i]` when \pdfadjustspacing > 1.
    fn expand_width(&mut self, lb: &mut Lb, list: &[Node], i: usize) -> (Scaled, Scaled) {
        match &list[i] {
            Node::Char { font, ch } | Node::Lig { font, ch, .. } => {
                let f = *font as usize;
                if self.check_expand_pars(&mut lb.ep, f) {
                    (self.char_stretch(f, *ch), self.char_shrink(f, *ch))
                } else {
                    (0, 0)
                }
            }
            Node::Kern { subtype: NORMAL, .. } => self.kern_stretch_shrink(list, i),
            _ => (0, 0),
        }
    }

    fn add_expand_width(&mut self, lb: &mut Lb, list: &[Node], i: usize, sign: Scaled) {
        let (a, b) = self.expand_width(lb, list, i);
        lb.active_width[7] += sign * a;
        lb.active_width[8] += sign * b;
    }

    /// pdfTeX's `total_pw`: how far the line from active node `r` to `cur_p`
    /// protrudes into both margins, with the characters at the two ends
    /// (pdfTeX's `last_leftmost_char` and `last_rightmost_char`).
    fn total_pw(&self, lb: &Lb, list: &[Node], r: usize, cur_p: usize) -> (Scaled, [Option<Node>; 2]) {
        use crate::microtype::{find_protchar_left, find_protchar_right};
        let l = match lb.active_at(r).break_node {
            None => 0,
            Some(k) => lb.passive[k].cur_break,
        };
        let rp = match list.get(cur_p) {
            Some(Node::Disc { pre, .. }) if !pre.is_empty() => pre.last(),
            _ => {
                let prev = if cur_p >= list.len() { list.len().checked_sub(1) } else { cur_p.checked_sub(1) };
                find_protchar_right(list, l.min(prev.unwrap_or(0)), prev)
            }
        };
        let lp = match list.get(l) {
            Some(Node::Disc { post, .. }) if !post.is_empty() => post.first(),
            Some(Node::Disc { replace, .. }) => find_protchar_left(list, (l + 1 + *replace as usize).min(list.len().saturating_sub(1)), true),
            _ => find_protchar_left(list, l, true),
        };
        let end = |n: Option<&Node>| n.filter(|n| matches!(n, Node::Char { .. } | Node::Lig { .. })).cloned();
        (self.char_pw(lp, true) + self.char_pw(rp, false), [end(lp), end(rp)])
    }

    /// pdfTeX's `Calculate variations of marginal kerns`: how much the
    /// protrusion at the ends of a line grows when its fonts stretch and
    /// shrink. pdfTeX measures both ends with `left_pw`, once on the end node
    /// and once on a copy in the expanded font; for a ligature the first is 0,
    /// because it reads the ligature's character as if it were a node, so a
    /// ligature at either end of the line changes the available font stretch
    /// by its \lpcode.
    fn margin_kern_var(&mut self, ends: &[Option<Node>; 2]) -> (Scaled, Scaled) {
        let (mut stretch, mut shrink) = (0, 0);
        for n in ends.iter().flatten() {
            let Some((f, c)) = crate::microtype::char_of(n) else { continue };
            let own = if matches!(n, Node::Lig { .. }) { 0 } else { self.char_pw(Some(n), true) };
            let k = self.subst_font(f, c, 1000);
            if k != f {
                stretch += own - self.char_pw(Some(&Node::Char { font: k as u16, ch: c }), true);
            }
            let k = self.subst_font(f, c, -1000);
            if k != f {
                shrink += self.char_pw(Some(&Node::Char { font: k as u16, ch: c }), true) - own;
            }
        }
        (stretch, shrink)
    }

    fn kern_break(&mut self, lb: &mut Lb, list: &[Node], cur_p: usize, auto_breaking: bool) {
        if let Some(n) = list.get(cur_p + 1) {
            if !n.is_char() && auto_breaking && matches!(n, Node::Glue { .. }) {
                self.try_break(lb, list, cur_p, 0, false);
            }
        }
    }

    /// TeX's `try_break` (§829). `cur_p == list.len()` stands for the end of the paragraph.
    fn try_break(&mut self, lb: &mut Lb, list: &[Node], cur_p: usize, pi: i32, hyphenated: bool) {
        self.try_break_inner(lb, list, cur_p, pi, hyphenated);
        // §858
        if lb.printed_node == cur_p as isize && cur_p < list.len() {
            if let Node::Disc { replace, .. } = &list[cur_p] {
                lb.printed_node += *replace as isize;
            }
        }
    }

    fn try_break_inner(&mut self, lb: &mut Lb, list: &[Node], cur_p: usize, mut pi: i32, hyphenated: bool) {
        if pi.abs() >= INF_PENALTY {
            if pi > 0 {
                return;
            }
            pi = EJECT_PENALTY;
        }
        let mut no_break_yet = true;
        let mut old_l = 0i32;
        let mut cur_active_width = lb.active_width;
        let mut r = 0usize;
        let mut line_width: Scaled = 0;
        loop {
            if r < lb.active.len() {
                if let Entry::Delta(d) = &lb.active[r] {
                    for i in 1..=8 {
                        cur_active_width[i] += d[i];
                    }
                    r += 1;
                    continue;
                }
            }
            // §835
            let l = if r < lb.active.len() { lb.active_at(r).line_number } else { MAX_HALFWORD };
            if l > old_l {
                if lb.minimum_demerits < AWFUL_BAD && (old_l != lb.easy_line || r == lb.active.len()) {
                    // §836
                    if no_break_yet {
                        no_break_yet = false;
                        self.compute_break_width(lb, list, cur_p, hyphenated);
                    }
                    // §843
                    if r > 0 && is_delta(&lb.active[r - 1]) {
                        if let Entry::Delta(d) = &mut lb.active[r - 1] {
                            for i in 1..=8 {
                                d[i] = d[i] - cur_active_width[i] + lb.break_width[i];
                            }
                        }
                    } else if r == 0 {
                        lb.active_width = lb.break_width;
                    } else {
                        let mut d = [0; 9];
                        for i in 1..=8 {
                            d[i] = lb.break_width[i] - cur_active_width[i];
                        }
                        lb.active.insert(r, Entry::Delta(d));
                        r += 1;
                    }
                    let adj = self.eq.int[int::ADJ_DEMERITS];
                    if adj.abs() >= AWFUL_BAD - lb.minimum_demerits {
                        lb.minimum_demerits = AWFUL_BAD - 1;
                    } else {
                        lb.minimum_demerits += adj.abs();
                    }
                    for fit_class in VERY_LOOSE_FIT..=TIGHT_FIT {
                        if lb.minimal_demerits[fit_class] <= lb.minimum_demerits {
                            // §845
                            lb.pass_number += 1;
                            lb.passive.push(Passive { cur_break: cur_p, prev_break: lb.best_place[fit_class], serial: lb.pass_number });
                            let pidx = lb.passive.len() - 1;
                            let a = Active {
                                fitness: fit_class,
                                hyphenated,
                                line_number: lb.best_pl_line[fit_class] + 1,
                                total_demerits: lb.minimal_demerits[fit_class],
                                break_node: Some(pidx),
                                short: if lb.do_last_line_fit { lb.best_pl_short[fit_class] } else { 0 },
                                glue: if lb.do_last_line_fit { lb.best_pl_glue[fit_class] } else { 0 },
                            };
                            if lb.tracing {
                                // §846
                                self.print_nl("@@");
                                self.print_int(lb.pass_number as i64);
                                self.print(": line ");
                                self.print_int((a.line_number - 1) as i64);
                                self.print_char(b'.');
                                self.print_int(fit_class as i64);
                                if hyphenated {
                                    self.print_char(b'-');
                                }
                                self.print(" t=");
                                self.print_int(a.total_demerits as i64);
                                if lb.do_last_line_fit {
                                    self.print(" s=");
                                    self.print_scaled(a.short);
                                    self.print(if cur_p >= list.len() { " a=" } else { " g=" });
                                    self.print_scaled(a.glue);
                                }
                                self.print(" -> @@");
                                match lb.passive[pidx].prev_break {
                                    None => self.print_char(b'0'),
                                    Some(pb) => self.print_int(lb.passive[pb].serial as i64),
                                }
                            }
                            lb.active.insert(r, Entry::Active(a));
                            r += 1;
                        }
                        lb.minimal_demerits[fit_class] = AWFUL_BAD;
                    }
                    lb.minimum_demerits = AWFUL_BAD;
                    // §844
                    if r != lb.active.len() {
                        let mut d = [0; 9];
                        for i in 1..=8 {
                            d[i] = cur_active_width[i] - lb.break_width[i];
                        }
                        lb.active.insert(r, Entry::Delta(d));
                        r += 1;
                    }
                }
                if r == lb.active.len() {
                    return;
                }
                // §850
                if l > lb.easy_line {
                    line_width = lb.second_width;
                    old_l = MAX_HALFWORD - 1;
                } else {
                    old_l = l;
                    if l > lb.last_special_line {
                        line_width = lb.second_width;
                    } else {
                        match &self.eq.par_shape {
                            None => line_width = lb.first_width,
                            Some(sh) => line_width = sh[(l - 1) as usize].1,
                        }
                    }
                }
            }
            // §851
            let mut artificial_demerits = false;
            let mut shortfall = line_width - cur_active_width[1];
            let mut ends = [None, None];
            if lb.protrude > 1 {
                let (pw, e) = self.total_pw(lb, list, r, cur_p);
                shortfall += pw;
                ends = e;
            }
            if lb.adjust && shortfall != 0 {
                let (mst, msh) = if lb.protrude > 1 { self.margin_kern_var(&ends) } else { (0, 0) };
                let (fst, fsh) = (cur_active_width[7] + mst, cur_active_width[8] + msh);
                if shortfall > 0 && fst > 0 {
                    if fst > shortfall {
                        shortfall = (fst / (lb.ep.max_stretch_ratio / lb.ep.cur_font_step)) / 2;
                    } else {
                        shortfall -= fst;
                    }
                } else if shortfall < 0 && fsh > 0 {
                    if fsh > -shortfall {
                        shortfall = -((fsh / (lb.ep.max_shrink_ratio / lb.ep.cur_font_step)) / 2);
                    } else {
                        shortfall += fsh;
                    }
                }
            }
            let b;
            let fit_class;
            let mut g: Scaled = 0;
            // e-TeX: the last line of a paragraph may be adjusted (`goto found`)
            let mut found = None;
            if shortfall > 0 && lb.do_last_line_fit && cur_p >= list.len() && (cur_active_width[3] != 0 || cur_active_width[4] != 0 || cur_active_width[5] != 0) {
                found = self.last_line_computations(lb, r, &cur_active_width, shortfall);
            }
            if let Some((bb, fc, gg)) = found {
                b = bb;
                fit_class = fc;
                g = gg;
            } else if shortfall > 0 {
                // §852
                if cur_active_width[3] != 0 || cur_active_width[4] != 0 || cur_active_width[5] != 0 {
                    if lb.do_last_line_fit {
                        shortfall = 0;
                    }
                    b = 0;
                    fit_class = DECENT_FIT;
                } else if shortfall > 7230584 && cur_active_width[2] < 1663497 {
                    b = INF_BAD;
                    fit_class = VERY_LOOSE_FIT;
                } else {
                    b = badness(shortfall, cur_active_width[2]);
                    fit_class = if b > 12 {
                        if b > 99 {
                            VERY_LOOSE_FIT
                        } else {
                            LOOSE_FIT
                        }
                    } else {
                        DECENT_FIT
                    };
                }
            } else {
                // §853
                if -shortfall > cur_active_width[6] {
                    b = INF_BAD + 1;
                } else {
                    b = badness(-shortfall, cur_active_width[6]);
                }
                fit_class = if b > 12 { TIGHT_FIT } else { DECENT_FIT };
            }
            if found.is_none() && lb.do_last_line_fit {
                // adjust the additional data for the last line
                if cur_p >= list.len() {
                    shortfall = 0;
                }
                g = if shortfall > 0 {
                    cur_active_width[2]
                } else if shortfall < 0 {
                    cur_active_width[6]
                } else {
                    0
                };
            }
            let node_r_stays_active;
            let mut deactivate = false;
            if b > INF_BAD || pi == EJECT_PENALTY {
                // §854
                if lb.final_pass && lb.minimum_demerits == AWFUL_BAD && r + 1 == lb.active.len() && r == 0 {
                    artificial_demerits = true;
                } else if b > lb.threshold {
                    deactivate = true;
                }
                node_r_stays_active = false;
            } else {
                if b > lb.threshold {
                    r += 1;
                    continue;
                }
                node_r_stays_active = true;
            }
            if !deactivate {
                // §855
                let ar = lb.active_at(r).clone();
                let mut d: i32;
                if artificial_demerits {
                    d = 0;
                } else {
                    // §859
                    d = self.eq.int[int::LINE_PENALTY] + b;
                    if d.abs() >= 10000 {
                        d = 100000000;
                    } else {
                        d *= d;
                    }
                    if pi != 0 {
                        if pi > 0 {
                            d += pi * pi;
                        } else if pi > EJECT_PENALTY {
                            d -= pi * pi;
                        }
                    }
                    if hyphenated && ar.hyphenated {
                        if cur_p < list.len() {
                            d += self.eq.int[int::DOUBLE_HYPHEN_DEMERITS];
                        } else {
                            d += self.eq.int[int::FINAL_HYPHEN_DEMERITS];
                        }
                    }
                    if (fit_class as i32 - ar.fitness as i32).abs() > 1 {
                        d += self.eq.int[int::ADJ_DEMERITS];
                    }
                }
                if lb.tracing {
                    self.trace_feasible(lb, list, cur_p, &ar, b, pi, d, artificial_demerits);
                }
                d += ar.total_demerits;
                if d <= lb.minimal_demerits[fit_class] {
                    lb.minimal_demerits[fit_class] = d;
                    lb.best_place[fit_class] = ar.break_node;
                    lb.best_pl_line[fit_class] = l;
                    if lb.do_last_line_fit {
                        lb.best_pl_short[fit_class] = shortfall;
                        lb.best_pl_glue[fit_class] = g;
                    }
                    if d < lb.minimum_demerits {
                        lb.minimum_demerits = d;
                    }
                }
                if node_r_stays_active {
                    r += 1;
                    continue;
                }
            }
            // §860 deactivate node r
            lb.active.remove(r);
            if r == 0 {
                if let Some(Entry::Delta(d)) = lb.active.first() {
                    let d = *d;
                    for i in 1..=8 {
                        lb.active_width[i] += d[i];
                    }
                    cur_active_width = lb.active_width;
                    lb.active.remove(0);
                }
            } else if is_delta(&lb.active[r - 1]) {
                if r == lb.active.len() {
                    if let Entry::Delta(d) = &lb.active[r - 1] {
                        for i in 1..=8 {
                            cur_active_width[i] -= d[i];
                        }
                    }
                    lb.active.remove(r - 1);
                    r -= 1;
                } else if let Entry::Delta(dr) = lb.active[r].clone() {
                    for i in 1..=8 {
                        cur_active_width[i] += dr[i];
                    }
                    if let Entry::Delta(dp) = &mut lb.active[r - 1] {
                        for i in 1..=8 {
                            dp[i] += dr[i];
                        }
                    }
                    lb.active.remove(r);
                }
            }
        }
    }

    /// e-TeX's "Perform computations for last line and goto found": returns
    /// the badness, fitness class and adjustment, or None to fall through.
    fn last_line_computations(&mut self, lb: &Lb, r: usize, caw: &[Scaled; 9], shortfall: Scaled) -> Option<(i32, usize, Scaled)> {
        let a = lb.active_at(r);
        if a.short == 0 || a.glue <= 0 {
            return None;
        }
        if caw[3] != lb.fill_width[0] || caw[4] != lb.fill_width[1] || caw[5] != lb.fill_width[2] {
            return None;
        }
        let mut g = if a.short > 0 { caw[2] } else { caw[6] };
        if g <= 0 {
            return None;
        }
        let mut err = false;
        g = crate::etex::fract(g, a.short, a.glue, MAX_DIMEN, &mut err);
        let llf = self.eq.int[int::LAST_LINE_FIT];
        if llf < 1000 {
            g = crate::etex::fract(g, llf, 1000, MAX_DIMEN, &mut err);
        }
        if err {
            g = if a.short > 0 { MAX_DIMEN } else { -MAX_DIMEN };
        }
        if g > 0 {
            if g > shortfall {
                g = shortfall;
            }
            if g > 7230584 && caw[2] < 1663497 {
                return Some((INF_BAD, VERY_LOOSE_FIT, g));
            }
            let b = badness(g, caw[2]);
            let fc = if b > 12 {
                if b > 99 {
                    VERY_LOOSE_FIT
                } else {
                    LOOSE_FIT
                }
            } else {
                DECENT_FIT
            };
            Some((b, fc, g))
        } else if g < 0 {
            if -g > caw[6] {
                g = -caw[6];
            }
            let b = badness(-g, caw[6]);
            Some((b, if b > 12 { TIGHT_FIT } else { DECENT_FIT }, g))
        } else {
            None
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn trace_feasible(&mut self, lb: &mut Lb, list: &[Node], cur_p: usize, ar: &Active, b: i32, pi: i32, d: i32, artificial: bool) {
        // §856
        if lb.printed_node != cur_p as isize {
            self.print_nl("");
            let start = (lb.printed_node + 1) as usize;
            if cur_p >= list.len() {
                self.short_display(&list[start..]);
            } else {
                self.print_nl("");
                self.short_display(&list[start..=cur_p]);
            }
            lb.printed_node = cur_p as isize;
        }
        self.print_nl("@");
        if cur_p >= list.len() {
            self.print_esc("par");
        } else {
            match &list[cur_p] {
                Node::Glue { .. } => {}
                Node::Penalty(_) => self.print_esc("penalty"),
                Node::Disc { .. } => self.print_esc("discretionary"),
                Node::Kern { .. } => self.print_esc("kern"),
                _ => self.print_esc("math"),
            }
        }
        self.print(" via @@");
        match ar.break_node {
            None => self.print_char(b'0'),
            Some(k) => self.print_int(lb.passive[k].serial as i64),
        }
        self.print(" b=");
        if b > INF_BAD {
            self.print_char(b'*');
        } else {
            self.print_int(b as i64);
        }
        self.print(" p=");
        self.print_int(pi as i64);
        self.print(" d=");
        if artificial {
            self.print_char(b'*');
        } else {
            self.print_int(d as i64);
        }
    }

    /// §837–§842.
    fn compute_break_width(&mut self, lb: &mut Lb, list: &[Node], cur_p: usize, hyphenated: bool) {
        lb.break_width = lb.background;
        let mut s = Some(cur_p);
        if hyphenated && cur_p < list.len() {
            if let Node::Disc { post, replace, .. } = &list[cur_p] {
                let t = *replace as usize;
                let mut v = cur_p;
                for _ in 0..t {
                    v += 1;
                    lb.break_width[1] -= self.simple_width(&list[v], "disc1");
                    if lb.adjust {
                        let (a, b) = self.expand_width(lb, list, v);
                        lb.break_width[7] -= a;
                        lb.break_width[8] -= b;
                    }
                }
                for (k, n) in post.iter().enumerate() {
                    lb.break_width[1] += self.simple_width(n, "disc2");
                    if lb.adjust {
                        let (a, b) = self.expand_width(lb, post, k);
                        lb.break_width[7] += a;
                        lb.break_width[8] += b;
                    }
                }
                lb.break_width[1] += lb.disc_width;
                lb.break_width[7] += lb.disc_width_x.0;
                lb.break_width[8] += lb.disc_width_x.1;
                s = if post.is_empty() { Some(v + 1) } else { None };
            }
        }
        if let Some(mut s) = s {
            while s < list.len() {
                match &list[s] {
                    Node::Glue { glue: g, .. } => {
                        lb.break_width[1] -= g.width;
                        lb.break_width[2 + g.stretch_order as usize] -= g.stretch;
                        lb.break_width[6] -= g.shrink;
                    }
                    Node::Penalty(_) => {}
                    Node::Math { width, .. } => lb.break_width[1] -= *width,
                    Node::Kern { width, subtype, .. } => {
                        if *subtype != EXPLICIT {
                            break;
                        }
                        lb.break_width[1] -= *width;
                    }
                    _ => break,
                }
                s += 1;
            }
        }
    }

    /// pdfTeX's margin kerns for a line of a paragraph that ends with the
    /// \rightskip glue: one before the glue or the break item at the right
    /// end, and one at the very left.
    fn protrude_line(&mut self, line: &mut Vec<Node>, glue_break: bool, pre_break_end: bool) {
        use crate::microtype::{find_protchar_left, find_protchar_right};
        let n = line.len();
        // `q` is the break item (the \rightskip glue for a glue break).
        let q = if glue_break { n - 1 } else { n - 2 };
        let (found, at) = if !glue_break && pre_break_end {
            (line.get(q), q + 1)
        } else {
            (q.checked_sub(1).and_then(|p| find_protchar_right(line, 0, Some(p))), q)
        };
        let w = self.char_pw(found, false);
        if w != 0 && q > 0 {
            let k = self.new_margin_kern(-w, found.unwrap(), false);
            line.insert(at, k);
        }
        let found = find_protchar_left(line, 0, false);
        let w = self.char_pw(found, true);
        if w != 0 {
            let k = self.new_margin_kern(-w, found.unwrap(), true);
            line.insert(0, k);
        }
    }

    /// TeX's `post_line_break` (§877).
    #[allow(clippy::too_many_arguments)]
    fn post_line_break(&mut self, lb: &Lb, mut list: Vec<Node>, breaks: &[usize], best_line: i32, d: bool, ls: Glue, rs: Glue) {
        let prev_graf = self.cur_list.prev_graf;
        let mut cur_line = prev_graf + 1;
        let mut pos = 0usize;
        let mut prefix: Vec<Node> = Vec::new();
        let n = list.len();
        let take = |list: &mut Vec<Node>, i: usize| std::mem::replace(&mut list[i], Node::Penalty(0));
        let mut last_box: Option<Node> = None;
        for (k, &b) in breaks.iter().enumerate() {
            let mut line = std::mem::take(&mut prefix);
            let mut disc_break = false;
            let mut post_disc_break = false;
            // Where pdfTeX's `q` (the rightmost breakpoint) ends up in `line`,
            // before the \rightskip glue is added: the break glue becomes it.
            let mut glue_break = false;
            let mut pre_break_end = false;
            let rskip = Node::new_param_glue(rs, glue::RIGHT_SKIP);
            if b < n {
                for i in pos..b {
                    line.push(take(&mut list, i));
                }
                match take(&mut list, b) {
                    Node::Glue { .. } => {
                        line.push(rskip);
                        glue_break = true;
                        pos = b + 1;
                    }
                    Node::Disc { pre, post, replace } => {
                        line.push(Node::Disc { pre: Vec::new(), post: Vec::new(), replace: 0 });
                        pre_break_end = !pre.is_empty();
                        line.extend(pre);
                        line.push(rskip);
                        pos = b + 1 + replace as usize;
                        if !post.is_empty() {
                            prefix = post;
                            post_disc_break = true;
                        }
                        disc_break = true;
                    }
                    Node::Math { subtype, .. } => {
                        line.push(Node::Math { subtype, width: 0, src: 0 });
                        line.push(rskip);
                        pos = b + 1;
                    }
                    Node::Kern { subtype, .. } => {
                        line.push(Node::Kern { width: 0, subtype, src: 0 });
                        line.push(rskip);
                        pos = b + 1;
                    }
                    other => {
                        line.push(other);
                        line.push(rskip);
                        pos = b + 1;
                    }
                }
            } else {
                for i in pos..n {
                    line.push(take(&mut list, i));
                }
                line.push(rskip);
                pos = n;
            }
            if self.eq.int[int::PDF_PROTRUDE_CHARS] > 0 {
                self.protrude_line(&mut line, glue_break, pre_break_end);
            }
            // §887
            if !ls.is_zero() {
                line.insert(0, Node::new_param_glue(ls, glue::LEFT_SKIP));
            }
            // §889
            let (cur_width, cur_indent) = if cur_line > lb.last_special_line {
                (lb.second_width, lb.second_indent)
            } else {
                match &self.eq.par_shape {
                    None => (lb.first_width, lb.first_indent),
                    Some(sh) => {
                        let (i, w) = sh[(cur_line - 1) as usize];
                        (w, i)
                    }
                }
            };
            self.adjust_tail = Some(Vec::new());
            self.pre_adjust_tail = Some(Vec::new());
            let mut bx = if self.eq.int[int::PDF_ADJUST_SPACING] > 0 { self.hpack_expand(line, cur_width) } else { self.hpack(line, cur_width, EXACTLY) };
            bx.shift = cur_indent;
            let adj = self.adjust_tail.take().unwrap_or_default();
            let pre = self.pre_adjust_tail.take().unwrap_or_default();
            // §888
            let node = Node::HList(Box::new(bx));
            if k + 1 == breaks.len() {
                last_box = Some(node.clone());
            }
            self.cur_list.list.extend(pre);
            self.append_to_vlist(node);
            self.cur_list.list.extend(adj);
            // §890
            if cur_line + 1 != best_line {
                // e-TeX's penalty arrays take the place of the single values.
                let pick = |a: &Option<Rc<Vec<i32>>>, r: i32| -> Option<i32> {
                    a.as_ref().map(|q| {
                        let r = r.min(q[0]);
                        q[r.max(0) as usize]
                    })
                };
                let pens = &self.eq.etex_pens;
                let mut pen = pick(&pens[crate::eqtb::INTER_LINE_PENALTIES], cur_line).unwrap_or(self.eq.int[int::INTER_LINE_PENALTY]);
                match pick(&pens[crate::eqtb::CLUB_PENALTIES], cur_line - prev_graf) {
                    Some(p) => pen += p,
                    None if cur_line == prev_graf + 1 => pen += self.eq.int[int::CLUB_PENALTY],
                    None => {}
                }
                let wq = if d { crate::eqtb::DISPLAY_WIDOW_PENALTIES } else { crate::eqtb::WIDOW_PENALTIES };
                match pick(&pens[wq], best_line - cur_line - 1) {
                    Some(p) => pen += p,
                    None if cur_line + 2 == best_line => pen += self.eq.int[if d { int::DISPLAY_WIDOW_PENALTY } else { int::WIDOW_PENALTY }],
                    None => {}
                }
                if disc_break {
                    pen += self.eq.int[int::BROKEN_PENALTY];
                }
                if pen != 0 {
                    self.tail_append(Node::Penalty(pen));
                }
            }
            cur_line += 1;
            // §879
            if k + 1 < breaks.len() && !post_disc_break {
                let nb = breaks[k + 1];
                while pos < n && pos != nb {
                    let q = &list[pos];
                    if q.is_char() || q.non_discardable() {
                        break;
                    }
                    if let Node::Kern { subtype, .. } = q {
                        if *subtype != EXPLICIT {
                            break;
                        }
                    }
                    pos += 1;
                }
            }
        }
        self.just_box = last_box.map(Box::new);
        self.cur_list.prev_graf = best_line - 1;
    }

    // ------------------------------------------------------------------
    // Hyphenation of a word following a glue node (§894–§903)

    /// Hyphenates the word after the glue at `cur_p` (§894). Returns the replaced
    /// range and the new nodes instead of splicing, so a whole paragraph can be
    /// rebuilt in one sweep.
    fn try_hyphenate(&mut self, lb: &mut Lb, list: &[Node], cur_p: usize) -> Option<(usize, usize, Vec<Node>)> {
        let mut prev_s = cur_p;
        let mut s = cur_p + 1;
        let uc_hyph = self.eq.int[int::UC_HYPH];
        // §896
        let hf: usize;
        loop {
            if s >= list.len() {
                return None;
            }
            let (c, f) = match &list[s] {
                Node::Char { font, ch } => (*ch, *font as usize),
                Node::Lig { font, orig, .. } => {
                    if orig.is_empty() {
                        prev_s = s;
                        s += 1;
                        continue;
                    }
                    (orig[0], *font as usize)
                }
                Node::Kern { subtype, .. } if *subtype == NORMAL => {
                    prev_s = s;
                    s += 1;
                    continue;
                }
                Node::Whatsit(w) => {
                    if let Whatsit::Language { lang, lhm, rhm } = w {
                        lb.cur_lang = *lang as u8;
                        lb.l_hyf = *lhm as usize;
                        lb.r_hyf = *rhm as usize;
                    }
                    prev_s = s;
                    s += 1;
                    continue;
                }
                _ => return None,
            };
            let lc = self.eq.lc(c as u32);
            if lc != 0 {
                if lc == c as i32 || uc_hyph > 0 {
                    hf = f;
                    break;
                } else {
                    return None;
                }
            }
            prev_s = s;
            s += 1;
        }
        let hyf_char = self.fonts[hf].hyphen_char;
        if !(0..=255).contains(&hyf_char) {
            return None;
        }
        let ha = prev_s;
        let (l_hyf, r_hyf) = (lb.l_hyf, lb.r_hyf);
        if l_hyf + r_hyf > 63 {
            return None;
        }
        // §897
        let font_bchar = self.fonts[hf].bchar;
        let mut hn = 0usize;
        let mut hu = [0u16; 66];
        let mut hc = [0u16; 66];
        let mut hb = 0usize;
        let mut hyf_bchar = NON_CHAR;
        'scan: loop {
            if s >= list.len() {
                break;
            }
            match &list[s] {
                Node::Char { font, ch } => {
                    if *font as usize != hf {
                        break;
                    }
                    hyf_bchar = *ch;
                    let lc = self.eq.lc(*ch as u32);
                    if lc == 0 || hn == 63 {
                        break;
                    }
                    hb = s;
                    hn += 1;
                    hu[hn] = *ch;
                    hc[hn] = lc as u16;
                    hyf_bchar = NON_CHAR;
                }
                Node::Lig { font, orig, subtype, .. } => {
                    if *font as usize != hf {
                        break;
                    }
                    let mut j = hn;
                    if let Some(&c0) = orig.first() {
                        hyf_bchar = c0;
                    }
                    for &c in orig {
                        let lc = self.eq.lc(c as u32);
                        if lc == 0 || j == 63 {
                            break 'scan;
                        }
                        j += 1;
                        hu[j] = c;
                        hc[j] = lc as u16;
                    }
                    hb = s;
                    hn = j;
                    hyf_bchar = if subtype & 1 != 0 { font_bchar } else { NON_CHAR };
                }
                Node::Kern { subtype, .. } if *subtype == NORMAL => {
                    hb = s;
                    hyf_bchar = font_bchar;
                }
                _ => break,
            }
            s += 1;
        }
        // §899
        if hn < l_hyf + r_hyf {
            return None;
        }
        loop {
            if s >= list.len() {
                return None;
            }
            match &list[s] {
                Node::Char { .. } | Node::Lig { .. } => {}
                Node::Kern { subtype, .. } => {
                    if *subtype != NORMAL {
                        break;
                    }
                }
                Node::Whatsit(_) | Node::Glue { .. } | Node::Penalty(_) | Node::Ins { .. } | Node::Adjust { .. } | Node::Mark { .. } => break,
                _ => return None,
            }
            s += 1;
        }
        // hyphenate (§895)
        let hyf = self.hyph.hyphenate_word(lb.cur_lang, &hc, hn, l_hyf, r_hyf)?;
        let mut found = false;
        if hn >= r_hyf {
            for j in l_hyf..=(hn - r_hyf) {
                if hyf[j] & 1 == 1 {
                    found = true;
                    break;
                }
            }
        }
        if !found {
            return None;
        }
        // §903
        let mut rc = Recon { hu, hyf, hf, init_list: Vec::new(), init_lig: false, init_lft: false, hyphen_passed: 0 };
        let region_start;
        let mut j: usize;
        let found2 = |rc: &mut Recon| {
            rc.hu[0] = 256;
            rc.init_lig = false;
            rc.init_list.clear();
        };
        match &list[ha] {
            Node::Char { font, ch } => {
                if *font as usize != hf {
                    found2(&mut rc);
                    region_start = ha + 1;
                } else {
                    rc.init_list = vec![*ch];
                    rc.init_lig = false;
                    rc.hu[0] = *ch;
                    region_start = ha;
                }
                j = 0;
            }
            Node::Lig { font, ch, orig, subtype } => {
                if *font as usize != hf {
                    found2(&mut rc);
                    region_start = ha + 1;
                } else {
                    rc.init_list = orig.clone();
                    rc.init_lig = true;
                    rc.init_lft = *subtype > 1;
                    rc.hu[0] = *ch;
                    if rc.init_list.is_empty() && rc.init_lft {
                        rc.hu[0] = 256;
                        rc.init_lig = false;
                    }
                    region_start = ha;
                }
                j = 0;
            }
            _ => {
                region_start = ha + 1;
                if matches!(&list[ha + 1], Node::Lig { subtype, .. } if *subtype > 1) {
                    found2(&mut rc);
                    j = 0;
                } else {
                    j = 1;
                }
            }
        }
        let bchar = hyf_bchar;
        let hyf_char = hyf_char as u16;
        let f: &Font = &self.fonts[hf];
        // We need `new_character(hf, hyf_char)` semantics: the hyphen exists in the font?
        let hyf_exists = f.char_exists(hyf_char);
        let mut out: Vec<Node> = Vec::new();
        // §913
        loop {
            let mut l = j;
            let (m, mut hold) = rc.reconstitute(f, j, hn, bchar, hyf_char);
            j = m + 1;
            if rc.hyphen_passed == 0 {
                out.append(&mut hold);
                if rc.hyf[j - 1] & 1 == 1 {
                    l = j;
                    rc.hyphen_passed = j - 1;
                }
            }
            if rc.hyphen_passed > 0 {
                // §914
                loop {
                    let mut major: Vec<Node> = std::mem::take(&mut hold);
                    let mut i = rc.hyphen_passed;
                    rc.hyf[i] = 0;
                    // §915
                    let mut pre: Vec<Node> = Vec::new();
                    let mut c = 0u16;
                    if hyf_exists {
                        i += 1;
                        c = rc.hu[i];
                        rc.hu[i] = hyf_char;
                    }
                    while l <= i {
                        let (m, h) = rc.reconstitute(f, l, i, f.bchar, NON_CHAR);
                        l = m + 1;
                        pre.extend(h);
                    }
                    if hyf_exists {
                        rc.hu[i] = c;
                        l = i;
                        i -= 1;
                    }
                    let _ = i;
                    // §916
                    let mut post: Vec<Node> = Vec::new();
                    let mut c_loc = 0usize;
                    if f.bchar_label != NON_ADDRESS {
                        l -= 1;
                        c = rc.hu[l];
                        c_loc = l;
                        rc.hu[l] = 256;
                    }
                    while l < j {
                        loop {
                            let (m, h) = rc.reconstitute(f, l, hn, bchar, NON_CHAR);
                            l = m + 1;
                            if c_loc > 0 {
                                rc.hu[c_loc] = c;
                                c_loc = 0;
                            }
                            post.extend(h);
                            if l >= j {
                                break;
                            }
                        }
                        while l > j {
                            // §917
                            let (m, h) = rc.reconstitute(f, j, hn, bchar, NON_CHAR);
                            j = m + 1;
                            major.extend(h);
                        }
                    }
                    // §918
                    if major.len() <= 127 {
                        out.push(Node::Disc { pre, post, replace: major.len() as u16 });
                    }
                    out.extend(major);
                    rc.hyphen_passed = j - 1;
                    if rc.hyf[j - 1] & 1 == 0 {
                        break;
                    }
                }
            }
            if j > hn {
                break;
            }
        }
        if !hyf_exists {
            // TeX's new_character reports the missing hyphen character.
            self.char_warning(hf, hyf_char as u32);
        }
        Some((region_start, hb, out))
    }
}

struct Recon {
    hu: [u16; 66],
    hyf: Vec<u8>,
    hf: usize,
    init_list: Vec<u16>,
    init_lig: bool,
    init_lft: bool,
    hyphen_passed: usize,
}

impl Recon {
    /// TeX's `reconstitute` (§905). Returns the cut-prefix end `m` and its translation.
    // tex.web clears `ligature_present` in `wrap_lig` even where it is set again.
    #[allow(unused_assignments)]
    fn reconstitute(&mut self, f: &Font, mut j: usize, n: usize, mut bchar: u16, mut hchar: u16) -> (usize, Vec<Node>) {
        let hf = self.hf as u16;
        self.hyphen_passed = 0;
        let mut t: Vec<Node> = Vec::new();
        let mut w: Scaled = 0;
        let mut ligature_present = false;
        let mut lft_hit = false;
        let mut rt_hit = false;
        // §908
        let mut cur_l: u16 = self.hu[j];
        let mut cur_q: usize = 0;
        if j == 0 {
            ligature_present = self.init_lig;
            if ligature_present {
                lft_hit = self.init_lft;
            }
            for &c in &self.init_list {
                t.push(Node::Char { font: hf, ch: c });
            }
        } else if cur_l < NON_CHAR {
            t.push(Node::Char { font: hf, ch: cur_l });
        }
        let mut lig_stack: Vec<(u16, Option<u16>)> = Vec::new();
        let mut cur_r: u16;
        let mut cur_rh: u16;
        macro_rules! set_cur_r {
            () => {
                cur_r = if j < n { self.hu[j + 1] } else { bchar };
                cur_rh = if self.hyf.get(j).copied().unwrap_or(0) & 1 == 1 { hchar } else { NON_CHAR };
            };
        }
        set_cur_r!();
        macro_rules! wrap_lig {
            ($flag:expr) => {
                if ligature_present {
                    let orig: Vec<u16> = t[cur_q..]
                        .iter()
                        .filter_map(|n| if let Node::Char { ch, .. } = n { Some(*ch) } else { None })
                        .collect();
                    t.truncate(cur_q);
                    let mut st = 0u8;
                    if lft_hit {
                        st = 2;
                        lft_hit = false;
                    }
                    if $flag && lig_stack.is_empty() {
                        st += 1;
                        rt_hit = false;
                    }
                    t.push(Node::Lig { font: hf, ch: cur_l, orig, subtype: st });
                    ligature_present = false;
                }
            };
        }
        macro_rules! pop_lig_stack {
            () => {
                let (_, ptr) = lig_stack.pop().unwrap();
                if let Some(c) = ptr {
                    t.push(Node::Char { font: hf, ch: c });
                    j += 1;
                }
                if lig_stack.is_empty() {
                    set_cur_r!();
                } else {
                    cur_r = lig_stack.last().unwrap().0;
                }
            };
        }
        'cont: loop {
            // §909
            'done: {
                let mut k: usize;
                if cur_l == NON_CHAR {
                    k = f.bchar_label;
                    if k == NON_ADDRESS {
                        break 'done;
                    }
                } else {
                    let ci = f.char_info(cur_l);
                    if ci.tag != LIG_TAG {
                        break 'done;
                    }
                    k = f.lig_kern_start(ci);
                }
                let test_char = if cur_rh < NON_CHAR { cur_rh } else { cur_r };
                loop {
                    let q = f.lig_kern[k];
                    if q.next as u16 == test_char && q.skip <= STOP_FLAG {
                        if cur_rh < NON_CHAR {
                            self.hyphen_passed = j;
                            hchar = NON_CHAR;
                            cur_rh = NON_CHAR;
                            continue 'cont;
                        } else {
                            if hchar < NON_CHAR && self.hyf.get(j).copied().unwrap_or(0) & 1 == 1 {
                                self.hyphen_passed = j;
                                hchar = NON_CHAR;
                            }
                            if q.op < KERN_FLAG {
                                // §911
                                if cur_l == NON_CHAR {
                                    lft_hit = true;
                                }
                                if j == n && lig_stack.is_empty() {
                                    rt_hit = true;
                                }
                                match q.op {
                                    1 | 5 => {
                                        cur_l = q.rem as u16;
                                        ligature_present = true;
                                    }
                                    2 | 6 => {
                                        cur_r = q.rem as u16;
                                        if let Some(top) = lig_stack.last_mut() {
                                            top.0 = cur_r;
                                        } else {
                                            let ptr = if j == n {
                                                bchar = NON_CHAR;
                                                None
                                            } else {
                                                Some(self.hu[j + 1])
                                            };
                                            lig_stack.push((cur_r, ptr));
                                        }
                                    }
                                    3 => {
                                        cur_r = q.rem as u16;
                                        lig_stack.push((cur_r, None));
                                    }
                                    7 | 11 => {
                                        wrap_lig!(false);
                                        cur_q = t.len();
                                        cur_l = q.rem as u16;
                                        ligature_present = true;
                                    }
                                    _ => {
                                        cur_l = q.rem as u16;
                                        ligature_present = true;
                                        if !lig_stack.is_empty() {
                                            pop_lig_stack!();
                                        } else if j == n {
                                            break 'done;
                                        } else {
                                            t.push(Node::Char { font: hf, ch: cur_r });
                                            j += 1;
                                            set_cur_r!();
                                        }
                                    }
                                }
                                if q.op > 4 && q.op != 7 {
                                    break 'done;
                                }
                                continue 'cont;
                            }
                            w = f.kern_value(q);
                            break 'done;
                        }
                    }
                    if q.skip >= STOP_FLAG {
                        if cur_rh == NON_CHAR {
                            break 'done;
                        } else {
                            cur_rh = NON_CHAR;
                            continue 'cont;
                        }
                    }
                    k += q.skip as usize + 1;
                }
            }
            // §910
            wrap_lig!(rt_hit);
            if w != 0 {
                t.push(Node::new_kern(w));
                w = 0;
            }
            if !lig_stack.is_empty() {
                cur_q = t.len();
                cur_l = lig_stack.last().unwrap().0;
                ligature_present = true;
                pop_lig_stack!();
                continue 'cont;
            }
            break;
        }
        (j, t)
    }
}
