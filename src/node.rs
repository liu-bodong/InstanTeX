//! Box/glue/penalty nodes (tex.web §133–§161).

use crate::arith::Scaled;
use crate::token::TokList;

pub const NORMAL: u8 = 0;
pub const STRETCHING: u8 = 1;
pub const SHRINKING: u8 = 2;

pub const FIL: u8 = 1;
pub const FILL: u8 = 2;
pub const FILLL: u8 = 3;

// glue subtypes
pub const COND_MATH_GLUE: u8 = 98;
pub const MU_GLUE: u8 = 99;
pub const A_LEADERS: u8 = 100;
pub const C_LEADERS: u8 = 101;
pub const X_LEADERS: u8 = 102;

// kern subtypes
pub const EXPLICIT: u8 = 1;
pub const ACC_KERN: u8 = 2;

// math subtypes
pub const BEFORE: u8 = 0;
pub const AFTER: u8 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Glue {
    pub width: Scaled,
    pub stretch: Scaled,
    pub shrink: Scaled,
    pub stretch_order: u8,
    pub shrink_order: u8,
}

impl Glue {
    pub const ZERO: Glue = Glue { width: 0, stretch: 0, shrink: 0, stretch_order: 0, shrink_order: 0 };
    pub const FIL: Glue = Glue { width: 0, stretch: 0x10000, shrink: 0, stretch_order: FIL, shrink_order: 0 };
    pub const FILL: Glue = Glue { width: 0, stretch: 0x10000, shrink: 0, stretch_order: FILL, shrink_order: 0 };
    pub const SS: Glue = Glue { width: 0, stretch: 0x10000, shrink: 0x10000, stretch_order: FIL, shrink_order: FIL };
    pub const FIL_NEG: Glue = Glue { width: 0, stretch: -0x10000, shrink: 0, stretch_order: FIL, shrink_order: 0 };
    /// TeX treats glue that is all zero as `zero_glue` (§1229 `trap_zero_glue`).
    pub fn is_zero(&self) -> bool {
        self.width == 0 && self.stretch == 0 && self.shrink == 0
    }
}

#[derive(Clone, Debug, Default)]
pub struct BoxNode {
    pub width: Scaled,
    pub depth: Scaled,
    pub height: Scaled,
    pub shift: Scaled,
    pub list: Vec<Node>,
    pub glue_order: u8,
    pub glue_sign: u8,
    pub glue_set: f64,
}

#[derive(Clone, Debug)]
pub enum Whatsit {
    Open { stream: u8, name: Vec<u8> },
    Write { stream: i32, toks: TokList },
    Close { stream: i32 },
    Special { toks: TokList },
    Language { lang: i32, lhm: u8, rhm: u8 },
}

#[derive(Clone, Debug)]
pub enum Node {
    Char { font: u16, ch: u16 },
    Lig { font: u16, ch: u16, orig: Vec<u16>, subtype: u8 },
    HList(Box<BoxNode>),
    VList(Box<BoxNode>),
    Rule { width: Scaled, height: Scaled, depth: Scaled },
    Ins { number: u16, height: Scaled, depth: Scaled, split_top: Glue, float_cost: i32, list: Vec<Node> },
    Mark { toks: TokList },
    Adjust { list: Vec<Node> },
    Disc { pre: Vec<Node>, post: Vec<Node>, replace: u16 },
    Whatsit(Whatsit),
    Math { subtype: u8, width: Scaled },
    Glue { glue: Glue, subtype: u8, leader: Option<Box<Node>> },
    Kern { width: Scaled, subtype: u8 },
    Penalty(i32),
}

impl Node {
    #[inline]
    pub fn is_char(&self) -> bool {
        matches!(self, Node::Char { .. })
    }
    pub fn is_box(&self) -> bool {
        matches!(self, Node::HList(_) | Node::VList(_))
    }
    /// TeX's `type(p) < math_node`: boxes, rules, ins, marks, adjust, ligatures, discs, whatsits.
    pub fn precedes_break(&self) -> bool {
        matches!(
            self,
            Node::HList(_)
                | Node::VList(_)
                | Node::Rule { .. }
                | Node::Ins { .. }
                | Node::Mark { .. }
                | Node::Adjust { .. }
                | Node::Lig { .. }
                | Node::Disc { .. }
                | Node::Whatsit(_)
        )
    }
    /// TeX's `non_discardable(p)`: `type(p) < math_node`.
    pub fn non_discardable(&self) -> bool {
        self.precedes_break() || self.is_char()
    }
    pub fn new_glue(g: Glue) -> Node {
        Node::Glue { glue: g, subtype: NORMAL, leader: None }
    }
    pub fn new_param_glue(g: Glue, code: usize) -> Node {
        Node::Glue { glue: g, subtype: code as u8 + 1, leader: None }
    }
    pub fn new_kern(w: Scaled) -> Node {
        Node::Kern { width: w, subtype: NORMAL }
    }
    pub fn as_box(&self) -> Option<&BoxNode> {
        match self {
            Node::HList(b) | Node::VList(b) => Some(b),
            _ => None,
        }
    }
    pub fn as_box_mut(&mut self) -> Option<&mut BoxNode> {
        match self {
            Node::HList(b) | Node::VList(b) => Some(b),
            _ => None,
        }
    }
}

pub fn new_null_box() -> BoxNode {
    BoxNode::default()
}
