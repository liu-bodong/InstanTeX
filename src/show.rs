//! Displaying boxes (tex.web §173–§198), in exactly TeX's format.

use crate::arith::NULL_FLAG;
use crate::engine::Engine;
use crate::eqtb::{glue, int};
use crate::node::*;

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

    fn show_node_list(&mut self, list: &[Node]) {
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
        self.print_font_id(f);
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
        self.show_token_list(t, crate::engine::MAX_PRINT_LINE - 10);
        self.print_char(b'}');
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
            Node::Glue { glue: g, subtype, leader } => {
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
            Node::Kern { width, subtype } => {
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
            Node::Math { subtype, width } => {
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
            Node::Mark { toks } => {
                self.print_esc("mark");
                self.print_mark(toks);
            }
            Node::Adjust { list } => {
                self.print_esc("vadjust");
                self.node_list_display(list);
            }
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
                        self.print_font_id(*font as usize);
                        self.print_char(b' ');
                        self.font_in_short_display = *font as usize;
                    }
                    self.print_ch(*ch as u32);
                }
                Node::HList(_) | Node::VList(_) | Node::Ins { .. } | Node::Whatsit(_) | Node::Mark { .. } | Node::Adjust { .. } => self.print("[]"),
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
