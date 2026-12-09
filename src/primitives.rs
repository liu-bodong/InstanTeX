//! The table of primitives and `print_cmd_chr`.

use crate::cmd::*;
use crate::engine::Engine;
use crate::eqtb::{self, dimen, glue, int, toks};
use crate::node::*;
use crate::token::*;
use std::rc::Rc;

pub fn init_primitives(e: &mut Engine) {
    for (i, n) in int::NAMES[..int::TEX_COUNT].iter().enumerate() {
        e.primitive(n, ASSIGN_INT, i as u32);
    }
    e.primitive("synctex", ASSIGN_INT, int::SYNCTEX as u32);
    for (i, n) in dimen::NAMES[..dimen::TEX_COUNT].iter().enumerate() {
        e.primitive(n, ASSIGN_DIMEN, i as u32);
    }
    for (i, n) in glue::NAMES.iter().enumerate() {
        let cmd = if i >= glue::THIN_MU_SKIP { ASSIGN_MU_GLUE } else { ASSIGN_GLUE };
        e.primitive(n, cmd, i as u32);
    }
    for (i, n) in toks::NAMES[..toks::TEX_COUNT].iter().enumerate() {
        e.primitive(n, ASSIGN_TOKS, i as u32);
    }
    let p = |e: &mut Engine, n: &'static str, c: u8, ch: u32| e.primitive(n, c, ch);
    p(e, " ", EX_SPACE, 0);
    p(e, "/", ITAL_CORR, 0);
    p(e, "accent", ACCENT, 0);
    p(e, "advance", ADVANCE, 0);
    p(e, "afterassignment", AFTER_ASSIGNMENT, 0);
    p(e, "aftergroup", AFTER_GROUP, 0);
    p(e, "begingroup", BEGIN_GROUP, 0);
    p(e, "char", CHAR_NUM, 0);
    p(e, "csname", CS_NAME, 0);
    p(e, "delimiter", DELIM_NUM, 0);
    p(e, "divide", DIVIDE, 0);
    p(e, "endcsname", END_CS_NAME, 0);
    p(e, "endgroup", END_GROUP, 0);
    e.eq.meaning[FROZEN_END_GROUP as usize] = Meaning::Cmd(END_GROUP, 0);
    p(e, "expandafter", EXPAND_AFTER, 0);
    p(e, "font", DEF_FONT, 0);
    p(e, "fontdimen", ASSIGN_FONT_DIMEN, 0);
    p(e, "halign", HALIGN, 0);
    p(e, "hrule", HRULE, 0);
    p(e, "ignorespaces", IGNORE_SPACES, 0);
    p(e, "insert", INSERT, 0);
    p(e, "mark", MARK, 0);
    p(e, "mathaccent", MATH_ACCENT, 0);
    p(e, "mathchar", MATH_CHAR_NUM, 0);
    p(e, "mathchoice", MATH_CHOICE, 0);
    p(e, "multiply", MULTIPLY, 0);
    p(e, "noalign", NO_ALIGN, 0);
    p(e, "noboundary", NO_BOUNDARY, 0);
    p(e, "noexpand", NO_EXPAND, 0);
    p(e, "nonscript", NON_SCRIPT, 0);
    p(e, "omit", OMIT, 0);
    p(e, "parshape", SET_SHAPE, 0);
    p(e, "penalty", BREAK_PENALTY, 0);
    p(e, "prevgraf", SET_PREV_GRAF, 0);
    p(e, "radical", RADICAL, 0);
    p(e, "read", READ_TO_CS, 0);
    p(e, "relax", RELAX, 256);
    e.eq.meaning[FROZEN_RELAX as usize] = Meaning::Cmd(RELAX, 256);
    p(e, "setbox", SET_BOX, 0);
    p(e, "the", THE, 0);
    p(e, "toks", TOKS_REGISTER, 0);
    p(e, "vadjust", VADJUST, 0);
    p(e, "valign", VALIGN, 0);
    p(e, "vcenter", VCENTER, 0);
    p(e, "vrule", VRULE, 0);
    p(e, "par", PAR_END, 256);
    e.par_cs = e.intern(b"par");
    p(e, "input", INPUT, 0);
    p(e, "endinput", INPUT, 1);
    p(e, "topmark", TOP_BOT_MARK, TOP_MARK_CODE);
    p(e, "firstmark", TOP_BOT_MARK, FIRST_MARK_CODE);
    p(e, "botmark", TOP_BOT_MARK, BOT_MARK_CODE);
    p(e, "splitfirstmark", TOP_BOT_MARK, SPLIT_FIRST_MARK_CODE);
    p(e, "splitbotmark", TOP_BOT_MARK, SPLIT_BOT_MARK_CODE);
    p(e, "count", REGISTER, REG_INT);
    p(e, "dimen", REGISTER, REG_DIMEN);
    p(e, "skip", REGISTER, REG_GLUE);
    p(e, "muskip", REGISTER, REG_MU);
    p(e, "spacefactor", SET_AUX, HMODE as u32);
    p(e, "prevdepth", SET_AUX, VMODE as u32);
    p(e, "deadcycles", SET_PAGE_INT, 0);
    p(e, "insertpenalties", SET_PAGE_INT, 1);
    p(e, "wd", SET_BOX_DIMEN, 1);
    p(e, "ht", SET_BOX_DIMEN, 3);
    p(e, "dp", SET_BOX_DIMEN, 2);
    p(e, "lastpenalty", LAST_ITEM, INT_VAL as u32);
    p(e, "lastkern", LAST_ITEM, DIMEN_VAL as u32);
    p(e, "lastskip", LAST_ITEM, GLUE_VAL as u32);
    p(e, "inputlineno", LAST_ITEM, INPUT_LINE_NO_CODE);
    p(e, "badness", LAST_ITEM, BADNESS_CODE);
    p(e, "number", CONVERT, NUMBER_CODE);
    p(e, "romannumeral", CONVERT, ROMAN_NUMERAL_CODE);
    p(e, "string", CONVERT, STRING_CODE);
    p(e, "meaning", CONVERT, MEANING_CODE);
    p(e, "fontname", CONVERT, FONT_NAME_CODE);
    p(e, "jobname", CONVERT, JOB_NAME_CODE);
    p(e, "if", IF_TEST, IF_CHAR_CODE);
    p(e, "ifcat", IF_TEST, IF_CAT_CODE);
    p(e, "ifnum", IF_TEST, IF_INT_CODE);
    p(e, "ifdim", IF_TEST, IF_DIM_CODE);
    p(e, "ifodd", IF_TEST, IF_ODD_CODE);
    p(e, "ifvmode", IF_TEST, IF_VMODE_CODE);
    p(e, "ifhmode", IF_TEST, IF_HMODE_CODE);
    p(e, "ifmmode", IF_TEST, IF_MMODE_CODE);
    p(e, "ifinner", IF_TEST, IF_INNER_CODE);
    p(e, "ifvoid", IF_TEST, IF_VOID_CODE);
    p(e, "ifhbox", IF_TEST, IF_HBOX_CODE);
    p(e, "ifvbox", IF_TEST, IF_VBOX_CODE);
    p(e, "ifx", IF_TEST, IFX_CODE);
    p(e, "ifeof", IF_TEST, IF_EOF_CODE);
    p(e, "iftrue", IF_TEST, IF_TRUE_CODE);
    p(e, "iffalse", IF_TEST, IF_FALSE_CODE);
    p(e, "ifcase", IF_TEST, IF_CASE_CODE);
    p(e, "fi", FI_OR_ELSE, FI_CODE);
    e.eq.meaning[FROZEN_FI as usize] = Meaning::Cmd(FI_OR_ELSE, FI_CODE);
    p(e, "or", FI_OR_ELSE, OR_CODE);
    p(e, "else", FI_OR_ELSE, ELSE_CODE);
    p(e, "nullfont", SET_FONT, 0);
    e.eq.meaning[FROZEN_NULL_FONT as usize] = Meaning::Cmd(SET_FONT, 0);
    let nf = e.intern(b"nullfont");
    e.cs_names[FROZEN_NULL_FONT as usize] = b"nullfont".to_vec();
    let _ = nf;
    p(e, "span", TAB_MARK, 256);
    p(e, "cr", CAR_RET, 257);
    e.eq.meaning[FROZEN_CR as usize] = Meaning::Cmd(CAR_RET, 257);
    p(e, "crcr", CAR_RET, 258);
    e.eq.meaning[FROZEN_END_TEMPLATE as usize] = Meaning::Cmd(END_TEMPLATE, 0);
    e.eq.meaning[FROZEN_ENDV as usize] = Meaning::Cmd(ENDV, 0);
    p(e, "pagegoal", SET_PAGE_DIMEN, 0);
    p(e, "pagetotal", SET_PAGE_DIMEN, 1);
    p(e, "pagestretch", SET_PAGE_DIMEN, 2);
    p(e, "pagefilstretch", SET_PAGE_DIMEN, 3);
    p(e, "pagefillstretch", SET_PAGE_DIMEN, 4);
    p(e, "pagefilllstretch", SET_PAGE_DIMEN, 5);
    p(e, "pageshrink", SET_PAGE_DIMEN, 6);
    p(e, "pagedepth", SET_PAGE_DIMEN, 7);
    p(e, "end", STOP, 0);
    p(e, "dump", STOP, 1);
    p(e, "hskip", HSKIP, SKIP_CODE);
    p(e, "hfil", HSKIP, FIL_CODE);
    p(e, "hfill", HSKIP, FILL_CODE);
    p(e, "hss", HSKIP, SS_CODE);
    p(e, "hfilneg", HSKIP, FIL_NEG_CODE);
    p(e, "vskip", VSKIP, SKIP_CODE);
    p(e, "vfil", VSKIP, FIL_CODE);
    p(e, "vfill", VSKIP, FILL_CODE);
    p(e, "vss", VSKIP, SS_CODE);
    p(e, "vfilneg", VSKIP, FIL_NEG_CODE);
    p(e, "mskip", MSKIP, MSKIP_CODE);
    p(e, "kern", KERN, EXPLICIT as u32);
    p(e, "mkern", MKERN, MU_GLUE as u32);
    p(e, "moveleft", HMOVE, 1);
    p(e, "moveright", HMOVE, 0);
    p(e, "raise", VMOVE, 1);
    p(e, "lower", VMOVE, 0);
    p(e, "box", MAKE_BOX, BOX_CODE);
    p(e, "copy", MAKE_BOX, COPY_CODE);
    p(e, "lastbox", MAKE_BOX, LAST_BOX_CODE);
    p(e, "vsplit", MAKE_BOX, VSPLIT_CODE);
    p(e, "vtop", MAKE_BOX, VTOP_CODE);
    p(e, "vbox", MAKE_BOX, VTOP_CODE + VMODE as u32);
    p(e, "hbox", MAKE_BOX, VTOP_CODE + HMODE as u32);
    p(e, "shipout", LEADER_SHIP, A_LEADERS as u32 - 1);
    p(e, "leaders", LEADER_SHIP, A_LEADERS as u32);
    p(e, "cleaders", LEADER_SHIP, C_LEADERS as u32);
    p(e, "xleaders", LEADER_SHIP, X_LEADERS as u32);
    p(e, "indent", START_PAR, 1);
    p(e, "noindent", START_PAR, 0);
    p(e, "unpenalty", REMOVE_ITEM, 12);
    p(e, "unkern", REMOVE_ITEM, 11);
    p(e, "unskip", REMOVE_ITEM, 10);
    p(e, "unhbox", UN_HBOX, BOX_CODE);
    p(e, "unhcopy", UN_HBOX, COPY_CODE);
    p(e, "unvbox", UN_VBOX, BOX_CODE);
    p(e, "unvcopy", UN_VBOX, COPY_CODE);
    p(e, "-", DISCRETIONARY, 1);
    p(e, "discretionary", DISCRETIONARY, 0);
    p(e, "eqno", EQ_NO, 0);
    p(e, "leqno", EQ_NO, 1);
    p(e, "mathord", MATH_COMP, 16);
    p(e, "mathop", MATH_COMP, 17);
    p(e, "mathbin", MATH_COMP, 18);
    p(e, "mathrel", MATH_COMP, 19);
    p(e, "mathopen", MATH_COMP, 20);
    p(e, "mathclose", MATH_COMP, 21);
    p(e, "mathpunct", MATH_COMP, 22);
    p(e, "mathinner", MATH_COMP, 23);
    p(e, "underline", MATH_COMP, 26);
    p(e, "overline", MATH_COMP, 27);
    p(e, "displaylimits", LIMIT_SWITCH, 0);
    p(e, "limits", LIMIT_SWITCH, 1);
    p(e, "nolimits", LIMIT_SWITCH, 2);
    p(e, "displaystyle", MATH_STYLE, 0);
    p(e, "textstyle", MATH_STYLE, 2);
    p(e, "scriptstyle", MATH_STYLE, 4);
    p(e, "scriptscriptstyle", MATH_STYLE, 6);
    p(e, "above", ABOVE, 0);
    p(e, "over", ABOVE, 1);
    p(e, "atop", ABOVE, 2);
    p(e, "abovewithdelims", ABOVE, 3);
    p(e, "overwithdelims", ABOVE, 4);
    p(e, "atopwithdelims", ABOVE, 5);
    p(e, "left", LEFT_RIGHT, 30);
    p(e, "right", LEFT_RIGHT, 31);
    e.eq.meaning[FROZEN_RIGHT as usize] = Meaning::Cmd(LEFT_RIGHT, 31);
    p(e, "long", PREFIX, 1);
    p(e, "outer", PREFIX, 2);
    p(e, "global", PREFIX, 4);
    p(e, "def", DEF, 0);
    p(e, "gdef", DEF, 1);
    p(e, "edef", DEF, 2);
    p(e, "xdef", DEF, 3);
    p(e, "let", LET, 0);
    p(e, "futurelet", LET, 1);
    p(e, "chardef", SHORTHAND_DEF, 0);
    p(e, "mathchardef", SHORTHAND_DEF, 1);
    p(e, "countdef", SHORTHAND_DEF, 2);
    p(e, "dimendef", SHORTHAND_DEF, 3);
    p(e, "skipdef", SHORTHAND_DEF, 4);
    p(e, "muskipdef", SHORTHAND_DEF, 5);
    p(e, "toksdef", SHORTHAND_DEF, 6);
    p(e, "catcode", DEF_CODE, CAT_CODE_BASE);
    p(e, "mathcode", DEF_CODE, MATH_CODE_BASE);
    p(e, "lccode", DEF_CODE, LC_CODE_BASE);
    p(e, "uccode", DEF_CODE, UC_CODE_BASE);
    p(e, "sfcode", DEF_CODE, SF_CODE_BASE);
    p(e, "delcode", DEF_CODE, DEL_CODE_BASE);
    p(e, "textfont", DEF_FAMILY, 0);
    p(e, "scriptfont", DEF_FAMILY, 16);
    p(e, "scriptscriptfont", DEF_FAMILY, 32);
    p(e, "hyphenation", HYPH_DATA, 0);
    p(e, "patterns", HYPH_DATA, 1);
    p(e, "hyphenchar", ASSIGN_FONT_INT, 0);
    p(e, "skewchar", ASSIGN_FONT_INT, 1);
    p(e, "batchmode", SET_INTERACTION, 0);
    p(e, "nonstopmode", SET_INTERACTION, 1);
    p(e, "scrollmode", SET_INTERACTION, 2);
    p(e, "errorstopmode", SET_INTERACTION, 3);
    p(e, "openin", IN_STREAM, 1);
    p(e, "closein", IN_STREAM, 0);
    p(e, "message", MESSAGE, 0);
    p(e, "errmessage", MESSAGE, 1);
    p(e, "lowercase", CASE_SHIFT, LC_CODE_BASE);
    p(e, "uppercase", CASE_SHIFT, UC_CODE_BASE);
    p(e, "show", XRAY, SHOW_CODE);
    p(e, "showbox", XRAY, SHOW_BOX_CODE);
    p(e, "showthe", XRAY, SHOW_THE_CODE);
    p(e, "showlists", XRAY, SHOW_LISTS_CODE);
    p(e, "openout", EXTENSION, OPEN_NODE);
    p(e, "write", EXTENSION, WRITE_NODE);
    e.write_cs = e.intern(b"write");
    p(e, "closeout", EXTENSION, CLOSE_NODE);
    p(e, "special", EXTENSION, SPECIAL_NODE);
    p(e, "immediate", EXTENSION, IMMEDIATE_CODE);
    p(e, "setlanguage", EXTENSION, SET_LANGUAGE_CODE);
    e.eq.meaning[END_WRITE as usize] = Meaning::Macro(Rc::new(Macro { long: false, outer: true, protected: false, toks: Rc::from([Token::Char(END_MATCH, 0)].as_slice()), body: 1 }));
    e.eq.meaning[FROZEN_DONT_EXPAND as usize] = Meaning::Cmd(DONT_EXPAND, 0);
    let _ = eqtb::NUM_REGS;
}

impl Engine {
    fn chr_cmd(&mut self, s: &str, c: u32) {
        self.print(s);
        self.print_ch(c);
    }

    fn print_hex(&mut self, n: u32) {
        self.print_char(b'"');
        let s = format!("{n:X}");
        self.print(&s);
    }

    /// TeX's `print_cmd_chr` (§298 and the many cases in other sections).
    pub fn print_cmd_chr(&mut self, cmd: u8, chr: u32) {
        match cmd {
            LEFT_BRACE => self.chr_cmd("begin-group character ", chr),
            RIGHT_BRACE => self.chr_cmd("end-group character ", chr),
            MATH_SHIFT => self.chr_cmd("math shift character ", chr),
            MAC_PARAM => self.chr_cmd("macro parameter character ", chr),
            SUP_MARK => self.chr_cmd("superscript character ", chr),
            SUB_MARK => self.chr_cmd("subscript character ", chr),
            ENDV => self.print("end of alignment template"),
            SPACER => self.chr_cmd("blank space ", chr),
            LETTER => self.chr_cmd("the letter ", chr),
            OTHER_CHAR => self.chr_cmd("the character ", chr),
            TAB_MARK if chr != 256 => self.chr_cmd("alignment tab character ", chr),
            CHAR_GIVEN => {
                self.print_esc("char");
                self.print_hex(chr);
            }
            MATH_GIVEN => {
                self.print_esc("mathchar");
                self.print_hex(chr);
            }
            ASSIGN_INT if chr as usize >= eqtb::COUNT_BASE => {
                self.print_esc("count");
                self.print_int((chr as usize - eqtb::COUNT_BASE) as i64);
            }
            ASSIGN_DIMEN if chr as usize >= eqtb::SCALED_BASE => {
                self.print_esc("dimen");
                self.print_int((chr as usize - eqtb::SCALED_BASE) as i64);
            }
            ASSIGN_GLUE if chr as usize >= eqtb::SKIP_BASE => {
                self.print_esc("skip");
                self.print_int((chr as usize - eqtb::SKIP_BASE) as i64);
            }
            ASSIGN_MU_GLUE if chr as usize >= eqtb::MU_SKIP_BASE => {
                self.print_esc("muskip");
                self.print_int((chr as usize - eqtb::MU_SKIP_BASE) as i64);
            }
            ASSIGN_TOKS if chr as usize >= eqtb::TOKS_BASE => {
                self.print_esc("toks");
                self.print_int((chr as usize - eqtb::TOKS_BASE) as i64);
            }
            SET_FONT => {
                self.print("select font ");
                let f = chr as usize;
                let name = self.fonts[f].name.clone();
                self.slow_print(&name);
                if self.fonts[f].size != self.fonts[f].dsize {
                    self.print(" at ");
                    self.print_scaled(self.fonts[f].size);
                    self.print("pt");
                }
            }
            IF_TEST if chr >= UNLESS_CODE => {
                self.print_esc("unless");
                self.print_cmd_chr(IF_TEST, chr - UNLESS_CODE);
            }
            UNDEFINED_CS => self.print("undefined"),
            CALL | LONG_CALL | OUTER_CALL | LONG_OUTER_CALL => {
                let mut n = cmd - CALL;
                if self.cur_mac_ref().is_some_and(|m| m.protected) {
                    n += 4;
                }
                if n & 4 != 0 {
                    self.print_esc("protected");
                }
                if n & 1 != 0 {
                    self.print_esc("long");
                }
                if n & 2 != 0 {
                    self.print_esc("outer");
                }
                if n > 0 {
                    self.print_char(b' ');
                }
                self.print("macro");
            }
            END_TEMPLATE => self.print_esc("outer endtemplate"),
            RELAX => self.print_esc("relax"),
            _ => {
                if let Some(n) = self.prim_names.get(&(cmd, chr)).copied() {
                    self.print_esc(n);
                } else if let Some(n) = self.prim_names.get(&(cmd, 0)).copied() {
                    self.print_esc(n);
                } else {
                    self.print("[unknown command code!]");
                }
            }
        }
    }
}
