//! Displaying boxes (tex.web §173–§198), in exactly TeX's format.

use crate::arith::NULL_FLAG;
use crate::engine::Engine;
use crate::eqtb::{glue, int};
use crate::node::*;
use crate::cmd::{PDF_FAKE_SPACE_CODE, PDF_INTERWORD_SPACE_OFF_CODE, PDF_INTERWORD_SPACE_ON_CODE, PDF_RUNNING_LINK_OFF_CODE, PDF_RUNNING_LINK_ON_CODE};

impl Engine {
    pub fn show_box(&mut self, p: &Node) {
        self.show_box_list(std::slice::from_ref(p));
    }

    pub fn show_box_list(&mut self, list: &[Node]) {
        self.depth_threshold = self.eq.int[int::SHOW_BOX_DEPTH];
        self.breadth_max = self.eq.int[int::SHOW_BOX_BREADTH];
        if self.breadth_max <= 0 {
            self.breadth_max = 5;
        }
        let saved = std::mem::take(&mut self.show_prefix);
        self.show_node_list(list);
        self.show_prefix = saved;
    }

    fn print_current_string(&mut self) {
        let s = self.show_prefix.clone();
        for c in s.bytes() {
            self.print_char(c);
        }
    }

    fn node_list_display(&mut self, list: &[Node]) {
        self.show_prefix.push('.');
        self.show_node_list(list);
        self.show_prefix.pop();
    }

    pub(crate) fn show_node_list(&mut self, list: &[Node]) {
        if self.show_prefix.len() as i32 > self.depth_threshold {
            if !list.is_empty() {
                self.print(" []");
            }
            return;
        }
        let mut n = 0;
        for p in list {
            self.print_ln();
            self.print_current_string();
            n += 1;
            if n > self.breadth_max {
                self.print("etc.");
                return;
            }
            self.display_node(p);
        }
    }

    fn print_font_and_char(&mut self, f: usize, c: u16) {
        self.print_font_identifier(f);
        self.print_char(b' ');
        self.print_ch(c as u32);
    }

    fn print_rule_dimen(&mut self, d: i32) {
        if d == NULL_FLAG {
            self.print_char(b'*');
        } else {
            self.print_scaled(d);
        }
    }

    fn print_mark(&mut self, t: &[crate::token::Token]) {
        self.print_char(b'{');
        self.show_token_list(t, self.max_print_line - 10);
        self.print_char(b'}');
    }

    /// `print_mark` for the text of a pdfTeX whatsit.
    fn print_pdf_data(&mut self, d: &PdfData) {
        match d {
            PdfData::Toks(t) => self.print_mark(t),
            PdfData::Str(s) => {
                self.print_char(b'{');
                let lim = self.max_print_line - 10;
                if s.len() > lim {
                    self.print_bytes(&s[..lim]);
                    self.print_esc("ETC.");
                } else {
                    self.print_bytes(s);
                }
                self.print_char(b'}');
            }
        }
    }

    /// pdfTeX's display of a <rule spec>.
    fn print_pdf_rule(&mut self, w: i32, h: i32, d: i32) {
        self.print("(");
        self.print_rule_dimen(h);
        self.print_char(b'+');
        self.print_rule_dimen(d);
        self.print(")x");
        self.print_rule_dimen(w);
    }

    fn display_node(&mut self, p: &Node) {
        match p {
            Node::Char { font, ch } => self.print_font_and_char(*font as usize, *ch),
            Node::HList(b) | Node::VList(b) => {
                self.print_esc(if matches!(p, Node::HList(_)) { "h" } else { "v" });
                self.print("box(");
                self.print_scaled(b.height);
                self.print_char(b'+');
                self.print_scaled(b.depth);
                self.print(")x");
                self.print_scaled(b.width);
                let g = b.glue_set;
                if g != 0.0 && b.glue_sign != NORMAL {
                    self.print(", glue set ");
                    if b.glue_sign == SHRINKING {
                        self.print("- ");
                    }
                    if g.abs() > 20000.0 {
                        if g > 0.0 {
                            self.print_char(b'>');
                        } else {
                            self.print("< -");
                        }
                        self.print_glue(20000 * 65536, b.glue_order, "");
                    } else {
                        self.print_glue((65536.0 * g).round() as i32, b.glue_order, "");
                    }
                }
                if b.shift != 0 {
                    self.print(", shifted ");
                    self.print_scaled(b.shift);
                }
                if self.etex && b.lr == DLIST && matches!(p, Node::HList(_)) {
                    self.print(", display");
                }
                self.node_list_display(&b.list);
            }
            Node::Rule { width, height, depth } => {
                self.print_esc("rule(");
                self.print_rule_dimen(*height);
                self.print_char(b'+');
                self.print_rule_dimen(*depth);
                self.print(")x");
                self.print_rule_dimen(*width);
            }
            Node::Ins { number, height, depth, split_top, float_cost, list } => {
                self.print_esc("insert");
                self.print_int(*number as i64);
                self.print(", natural size ");
                self.print_scaled(*height);
                self.print("; split(");
                self.print_spec(split_top, "");
                self.print_char(b',');
                self.print_scaled(*depth);
                self.print("); float cost ");
                self.print_int(*float_cost as i64);
                self.node_list_display(list);
            }
            Node::Whatsit(w) => match w {
                Whatsit::Open { stream, name } => {
                    self.print_esc("openout");
                    self.print_int(*stream as i64);
                    self.print_char(b'=');
                    self.slow_print(name);
                }
                Whatsit::Write { stream, toks } => {
                    self.print_esc("write");
                    self.print_stream(*stream);
                    self.print_mark(toks);
                }
                Whatsit::Close { stream } => {
                    self.print_esc("closeout");
                    self.print_stream(*stream);
                }
                Whatsit::Special { toks } => {
                    self.print_esc("special");
                    self.print_mark(toks);
                }
                Whatsit::LateSpecial { toks } => {
                    self.print_esc("special");
                    self.print(" shipout");
                    self.print_mark(toks);
                }
                Whatsit::PdfLiteral { mode, late, data } => {
                    self.print_esc("pdfliteral");
                    if *late {
                        self.print(" shipout");
                    }
                    match *mode {
                        DIRECT_PAGE => self.print(" page"),
                        DIRECT_ALWAYS => self.print(" direct"),
                        _ => {}
                    }
                    self.print_pdf_data(data);
                }
                Whatsit::PdfColorStack { stack, cmd, data } => {
                    self.print_esc("pdfcolorstack ");
                    self.print_int(*stack as i64);
                    self.print(match *cmd {
                        COLORSTACK_SET => " set ",
                        COLORSTACK_PUSH => " push ",
                        COLORSTACK_POP => " pop",
                        _ => " current",
                    });
                    if let Some(d) = data {
                        self.print_pdf_data(d);
                    }
                }
                Whatsit::PdfSetMatrix { data } => {
                    self.print_esc("pdfsetmatrix");
                    self.print_pdf_data(data);
                }
                Whatsit::PdfSave => self.print_esc("pdfsave"),
                Whatsit::PdfRestore => self.print_esc("pdfrestore"),
                Whatsit::PdfRefObj { n } => {
                    self.print_esc("pdfrefobj");
                    if let Some(crate::pdfext::PdfObj::Raw { stream, attr, file, data }) = self.pdf.objs.get(n).cloned() {
                        if stream {
                            if let Some(a) = attr {
                                self.print(" attr");
                                self.print_pdf_data(&PdfData::Str(a));
                            }
                            self.print(" stream");
                        }
                        if file {
                            self.print(" file");
                        }
                        self.print_pdf_data(&PdfData::Str(data));
                    }
                }
                Whatsit::PdfRefXForm { width, height, depth, .. } | Whatsit::PdfRefXImage { width, height, depth, .. } => {
                    self.print_esc(if matches!(w, Whatsit::PdfRefXForm { .. }) { "pdfrefxform" } else { "pdfrefximage" });
                    self.print("(");
                    self.print_scaled(*height);
                    self.print_char(b'+');
                    self.print_scaled(*depth);
                    self.print(")x");
                    self.print_scaled(*width);
                }
                Whatsit::PdfAnnot { width, height, depth, data, .. } => {
                    self.print_esc("pdfannot");
                    self.print_pdf_rule(*width, *height, *depth);
                    self.print_pdf_data(data);
                }
                Whatsit::PdfStartLink { width, height, depth, attr, shown, .. } => {
                    self.print_esc("pdfstartlink");
                    self.print_pdf_rule(*width, *height, *depth);
                    if let Some(a) = attr {
                        self.print(" attr");
                        self.print_pdf_data(a);
                    }
                    self.print(" action");
                    for (part, mark) in shown.clone() {
                        if mark {
                            self.print_pdf_data(&PdfData::Str(part));
                        } else {
                            self.print_bytes(&part);
                        }
                    }
                }
                Whatsit::PdfEndLink => self.print_esc("pdfendlink"),
                Whatsit::PdfDest { id, kind, zoom, width, height, depth, .. } => {
                    self.print_esc("pdfdest");
                    match id {
                        crate::pdfext::DestId::Name(s) => {
                            self.print(" name");
                            self.print_pdf_data(&PdfData::Str(s.clone()));
                        }
                        crate::pdfext::DestId::Num(k) => {
                            self.print(" num");
                            self.print_int(*k as i64);
                        }
                    }
                    self.print(match *kind {
                        PDF_DEST_XYZ => " xyz",
                        PDF_DEST_FIT => " fit",
                        PDF_DEST_FITH => " fith",
                        PDF_DEST_FITV => " fitv",
                        PDF_DEST_FITB => " fitb",
                        PDF_DEST_FITBH => " fitbh",
                        PDF_DEST_FITBV => " fitbv",
                        _ => " fitr",
                    });
                    if let Some(z) = zoom {
                        self.print(" zoom");
                        self.print_int(*z as i64);
                    }
                    if *kind == PDF_DEST_FITR {
                        self.print_pdf_rule(*width, *height, *depth);
                    }
                }
                Whatsit::PdfThread { start, width, height, depth, attr, id } => {
                    self.print_esc(if *start { "pdfstartthread" } else { "pdfthread" });
                    self.print_pdf_rule(*width, *height, *depth);
                    if let Some(a) = attr {
                        self.print(" attr");
                        self.print_pdf_data(a);
                    }
                    match id {
                        crate::pdfext::DestId::Name(n) => {
                            self.print(" name");
                            self.print_pdf_data(&PdfData::Str(n.clone()));
                        }
                        crate::pdfext::DestId::Num(n) => {
                            self.print(" num");
                            self.print_int(*n as i64);
                        }
                    }
                }
                Whatsit::PdfEndThread => self.print_esc("pdfendthread"),
                Whatsit::PdfSavePos => self.print_esc("pdfsavepos"),
                Whatsit::PdfSnapRefPoint => self.print_esc("pdfsnaprefpoint"),
                Whatsit::PdfSnapY { comp, glue, ratio } => {
                    if *comp {
                        self.print_esc("pdfsnapycomp");
                        self.print_char(b' ');
                        self.print_int(*ratio as i64);
                    } else {
                        self.print_esc("pdfsnapy");
                        self.print_char(b' ');
                        self.print_spec(glue, "");
                    }
                }
                Whatsit::PdfSimple { code } => {
                    self.print_esc(match *code {
                        PDF_INTERWORD_SPACE_ON_CODE => "pdfinterwordspaceon",
                        PDF_INTERWORD_SPACE_OFF_CODE => "pdfinterwordspaceoff",
                        PDF_FAKE_SPACE_CODE => "pdffakespace",
                        PDF_RUNNING_LINK_OFF_CODE => "pdfrunninglinkoff",
                        PDF_RUNNING_LINK_ON_CODE => "pdfrunninglinkon",
                        _ => "whatsit?",
                    });
                }
                Whatsit::Language { lang, lhm, rhm } => {
                    self.print_esc("setlanguage");
                    self.print_int(*lang as i64);
                    self.print(" (hyphenmin ");
                    self.print_int(*lhm as i64);
                    self.print_char(b',');
                    self.print_int(*rhm as i64);
                    self.print_char(b')');
                }
            },
            Node::Glue { glue: g, subtype, leader, .. } => {
                if *subtype >= A_LEADERS {
                    self.print_esc("");
                    if *subtype == C_LEADERS {
                        self.print_char(b'c');
                    } else if *subtype == X_LEADERS {
                        self.print_char(b'x');
                    }
                    self.print("leaders ");
                    self.print_spec(g, "");
                    if let Some(l) = leader {
                        self.node_list_display(std::slice::from_ref(l));
                    }
                } else {
                    self.print_esc("glue");
                    if *subtype != NORMAL {
                        self.print_char(b'(');
                        if *subtype < COND_MATH_GLUE {
                            self.print_esc(glue::NAMES[*subtype as usize - 1]);
                        } else if *subtype == COND_MATH_GLUE {
                            self.print_esc("nonscript");
                        } else {
                            self.print_esc("mskip");
                        }
                        self.print_char(b')');
                    }
                    if *subtype != COND_MATH_GLUE {
                        self.print_char(b' ');
                        if *subtype < COND_MATH_GLUE {
                            self.print_spec(g, "");
                        } else {
                            self.print_spec(g, "mu");
                        }
                    }
                }
            }
            Node::MarginKern { width, left, .. } => {
                self.print_esc("kern");
                self.print_scaled(*width);
                self.print(if *left { " (left margin)" } else { " (right margin)" });
            }
            Node::Kern { width, subtype, .. } => {
                if *subtype != MU_GLUE {
                    self.print_esc("kern");
                    if *subtype != NORMAL {
                        self.print_char(b' ');
                    }
                    self.print_scaled(*width);
                    if *subtype == ACC_KERN {
                        self.print(" (for accent)");
                    }
                } else {
                    self.print_esc("mkern");
                    self.print_scaled(*width);
                    self.print("mu");
                }
            }
            Node::Math { subtype, width, .. } => {
                self.print_esc("math");
                self.print(if *subtype == BEFORE { "on" } else { "off" });
                if *width != 0 {
                    self.print(", surrounded ");
                    self.print_scaled(*width);
                }
            }
            Node::Lig { font, ch, orig, subtype } => {
                self.print_font_and_char(*font as usize, *ch);
                self.print(" (ligature ");
                if *subtype > 1 {
                    self.print_char(b'|');
                }
                for &c in orig {
                    self.print_ch(c as u32);
                }
                if *subtype & 1 != 0 {
                    self.print_char(b'|');
                }
                self.print_char(b')');
            }
            Node::Penalty(n) => {
                self.print_esc("penalty ");
                self.print_int(*n as i64);
            }
            Node::Disc { pre, post, replace } => {
                self.print_esc("discretionary");
                if *replace > 0 {
                    self.print(" replacing ");
                    self.print_int(*replace as i64);
                }
                self.node_list_display(pre);
                self.show_prefix.push('|');
                self.show_node_list(post);
                self.show_prefix.pop();
            }
            Node::Mark { class, toks } => {
                self.print_esc("mark");
                if *class != 0 {
                    self.print_char(b's');
                    self.print_int(*class as i64);
                }
                self.print_mark(toks);
            }
            Node::Adjust { list, pre } => {
                self.print_esc("vadjust");
                if *pre {
                    self.print(" pre ");
                }
                self.node_list_display(list);
            }
            Node::Unset(u) => {
                let b = &u.b;
                self.print_esc("unset");
                self.print("box(");
                self.print_scaled(b.height);
                self.print_char(b'+');
                self.print_scaled(b.depth);
                self.print(")x");
                self.print_scaled(b.width);
                if u.span != 0 {
                    self.print(" (");
                    self.print_int(u.span as i64 + 1);
                    self.print(" columns)");
                }
                if u.stretch != 0 {
                    self.print(", stretch ");
                    self.print_glue(u.stretch, b.glue_order, "");
                }
                if u.shrink != 0 {
                    self.print(", shrink ");
                    self.print_glue(u.shrink, b.glue_sign, "");
                }
                self.node_list_display(&b.list);
            }
            Node::Style(s) => self.print_style(*s as i32),
            Node::Choice(c) => {
                self.print_esc("mathchoice");
                for (i, ch) in ['D', 'T', 'S', 's'].into_iter().enumerate() {
                    self.show_prefix.push(ch);
                    self.show_node_list(&c[i]);
                    self.show_prefix.pop();
                }
            }
            Node::Noad(n) => {
                match n.kind {
                    ORD_NOAD => self.print_esc("mathord"),
                    OP_NOAD => self.print_esc("mathop"),
                    BIN_NOAD => self.print_esc("mathbin"),
                    REL_NOAD => self.print_esc("mathrel"),
                    OPEN_NOAD => self.print_esc("mathopen"),
                    CLOSE_NOAD => self.print_esc("mathclose"),
                    PUNCT_NOAD => self.print_esc("mathpunct"),
                    INNER_NOAD => self.print_esc("mathinner"),
                    OVER_NOAD => self.print_esc("overline"),
                    UNDER_NOAD => self.print_esc("underline"),
                    VCENTER_NOAD => self.print_esc("vcenter"),
                    RADICAL_NOAD => {
                        self.print_esc("radical");
                        self.print_delimiter(&n.delim);
                    }
                    ACCENT_NOAD => {
                        self.print_esc("accent");
                        self.print_fam_and_char(n.accent.0, n.accent.1);
                    }
                    LEFT_NOAD => {
                        self.print_esc("left");
                        self.print_delimiter(&n.delim);
                    }
                    _ => {
                        self.print_esc(if n.subtype == MIDDLE_NOAD { "middle" } else { "right" });
                        self.print_delimiter(&n.delim);
                    }
                }
                if n.subtype != NORMAL && n.kind < LEFT_NOAD {
                    if n.subtype == LIMITS {
                        self.print_esc("limits");
                    } else {
                        self.print_esc("nolimits");
                    }
                }
                if n.kind < LEFT_NOAD {
                    self.print_subsidiary_data(&n.nucleus, '.');
                }
                self.print_subsidiary_data(&n.supscr, '^');
                self.print_subsidiary_data(&n.subscr, '_');
            }
            Node::Fraction(f) => {
                self.print_esc("fraction, thickness ");
                if f.thickness == DEFAULT_CODE {
                    self.print("= default");
                } else {
                    self.print_scaled(f.thickness);
                }
                if !f.left.is_null() {
                    self.print(", left-delimiter ");
                    self.print_delimiter(&f.left);
                }
                if !f.right.is_null() {
                    self.print(", right-delimiter ");
                    self.print_delimiter(&f.right);
                }
                self.print_subsidiary_data(&f.numerator, '\\');
                self.print_subsidiary_data(&f.denominator, '/');
            }
        }
    }

    pub fn print_fam_and_char(&mut self, fam: u8, c: u8) {
        self.print_esc("fam");
        self.print_int(fam as i64);
        self.print_char(b' ');
        self.print_ch(c as u32);
    }

    fn print_delimiter(&mut self, d: &Delim) {
        let a = ((d.small_fam as i64 * 256 + d.small_char as i64) * 0x1000) + d.large_fam as i64 * 256 + d.large_char as i64;
        self.print_char(b'"');
        self.print(&format!("{:X}", a));
    }

    fn print_subsidiary_data(&mut self, f: &Field, c: char) {
        if self.show_prefix.len() as i32 >= self.depth_threshold {
            if !f.is_empty() {
                self.print(" []");
            }
            return;
        }
        self.show_prefix.push(c);
        match f {
            Field::MathChar { fam, ch } => {
                self.print_ln();
                self.print_current_string();
                self.print_fam_and_char(*fam, *ch);
            }
            Field::SubBox(b) => self.show_node_list(std::slice::from_ref(b)),
            Field::SubMlist(l) => {
                if l.is_empty() {
                    self.print_ln();
                    self.print_current_string();
                    self.print("{}");
                } else {
                    self.show_node_list(l);
                }
            }
            _ => {}
        }
        self.show_prefix.pop();
    }

    pub fn print_style(&mut self, c: i32) {
        match c / 2 {
            0 => self.print_esc("displaystyle"),
            1 => self.print_esc("textstyle"),
            2 => self.print_esc("scriptstyle"),
            3 => self.print_esc("scriptscriptstyle"),
            _ => self.print("Unknown style!"),
        }
    }

    fn print_stream(&mut self, s: i32) {
        if s < 16 {
            self.print_int(s as i64);
        } else if s == 16 {
            self.print_char(b'*');
        } else {
            self.print_char(b'-');
        }
    }

    /// TeX's `short_display` (§174).
    pub fn short_display(&mut self, list: &[Node]) {
        let mut skip = 0usize;
        for p in list {
            if skip > 0 {
                skip -= 1;
                continue;
            }
            match p {
                Node::Char { font, ch } => {
                    if *font as usize != self.font_in_short_display {
                        self.print_font_identifier(*font as usize);
                        self.print_char(b' ');
                        self.font_in_short_display = *font as usize;
                    }
                    self.print_ch(*ch as u32);
                }
                Node::HList(_) | Node::VList(_) | Node::Unset(_) | Node::Ins { .. } | Node::Whatsit(_) | Node::Mark { .. } | Node::Adjust { .. } => self.print("[]"),
                Node::Rule { .. } => self.print_char(b'|'),
                Node::Glue { glue: g, .. } => {
                    if !g.is_zero() {
                        self.print_char(b' ');
                    }
                }
                Node::Math { .. } => self.print_char(b'$'),
                Node::Lig { font, orig, .. } => {
                    let chars: Vec<Node> = orig.iter().map(|&c| Node::Char { font: *font, ch: c }).collect();
                    self.short_display(&chars);
                }
                Node::Disc { pre, post, replace } => {
                    self.short_display(pre);
                    self.short_display(post);
                    skip = *replace as usize;
                }
                _ => {}
            }
        }
    }
}
