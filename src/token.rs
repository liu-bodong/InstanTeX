//! Tokens, control sequences and macros.

use std::rc::Rc;

/// A token: a character with its category code, or a control sequence.
///
/// Macro parameter texts use `Char(MATCH, c)` and `Char(END_MATCH, 0)`;
/// macro bodies use `Char(OUT_PARAM, n)`, as in tex.web.
#[derive(serde::Serialize, serde::Deserialize, Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub enum Token {
    Char(u8, u32),
    Cs(u32),
}

pub type TokList = Rc<[Token]>;

impl Token {
    #[inline]
    pub fn is_left_brace(self) -> bool {
        matches!(self, Token::Char(1, _))
    }
    #[inline]
    pub fn is_right_brace(self) -> bool {
        matches!(self, Token::Char(2, _))
    }
    /// TeX's `cur_tok < right_brace_limit`.
    #[inline]
    pub fn is_brace(self) -> bool {
        matches!(self, Token::Char(1, _) | Token::Char(2, _))
    }
}

pub const SPACE_TOKEN: Token = Token::Char(10, b' ' as u32);

// Control-sequence ids.
/// Id 0 is never a control sequence (TeX's `cur_cs=0` means a character).
pub const ACTIVE_BASE: u32 = 1;
pub const SINGLE_BASE: u32 = 257;
pub const NULL_CS: u32 = 513;
pub const FROZEN_PROTECTION: u32 = 514;
pub const FROZEN_CR: u32 = 515;
pub const FROZEN_END_GROUP: u32 = 516;
pub const FROZEN_RIGHT: u32 = 517;
pub const FROZEN_FI: u32 = 518;
pub const FROZEN_END_TEMPLATE: u32 = 519;
pub const FROZEN_ENDV: u32 = 520;
pub const FROZEN_RELAX: u32 = 521;
pub const END_WRITE: u32 = 522;
pub const FROZEN_DONT_EXPAND: u32 = 523;
pub const FROZEN_NULL_FONT: u32 = 524;
pub const UNDEFINED_CONTROL_SEQUENCE: u32 = 525;
pub const HASH_BASE: u32 = 526;

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
pub struct Macro {
    pub long: bool,
    pub outer: bool,
    pub protected: bool,
    /// Parameter text (ending with END_MATCH) followed by the body.
    pub toks: TokList,
    /// Index of the first body token.
    pub body: usize,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub enum Meaning {
    Undefined,
    Cmd(u8, u32),
    Macro(Rc<Macro>),
}

impl PartialEq for Meaning {
    fn eq(&self, other: &Meaning) -> bool {
        match (self, other) {
            (Meaning::Undefined, Meaning::Undefined) => true,
            (Meaning::Cmd(a, b), Meaning::Cmd(c, d)) => a == c && b == d,
            (Meaning::Macro(a), Meaning::Macro(b)) => Rc::ptr_eq(a, b) || **a == **b,
            _ => false,
        }
    }
}
