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

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default)]
pub struct Glue {
    pub width: Scaled,
    pub stretch: Scaled,
    pub shrink: Scaled,
    pub stretch_order: u8,
    pub shrink_order: u8,
    /// TeX tells its shared `zero_glue` spec from a zero spec built by
    /// `scan_glue`, `math_glue` or an expression by pointer: `\hskip0pt` shows
    /// as a space in `short_display` and is no `cp_skipable` node, while
    /// `\hskip\z@skip` is neither. This marks the latter kind; assignments
    /// clear it (`trap_zero_glue`). Equality ignores it.
    pub own_spec: bool,
}

impl PartialEq for Glue {
    fn eq(&self, o: &Glue) -> bool {
        (self.width, self.stretch, self.shrink, self.stretch_order, self.shrink_order) == (o.width, o.stretch, o.shrink, o.stretch_order, o.shrink_order)
    }
}
impl Eq for Glue {}

impl Glue {
    pub const ZERO: Glue = Glue { width: 0, stretch: 0, shrink: 0, stretch_order: 0, shrink_order: 0, own_spec: false };
    pub const FIL: Glue = Glue { width: 0, stretch: 0x10000, shrink: 0, stretch_order: FIL, shrink_order: 0, own_spec: false };
    pub const FILL: Glue = Glue { width: 0, stretch: 0x10000, shrink: 0, stretch_order: FILL, shrink_order: 0, own_spec: false };
    pub const SS: Glue = Glue { width: 0, stretch: 0x10000, shrink: 0x10000, stretch_order: FIL, shrink_order: FIL, own_spec: false };
    pub const FIL_NEG: Glue = Glue { width: 0, stretch: -0x10000, shrink: 0, stretch_order: FIL, shrink_order: 0, own_spec: false };
    /// Whether this is TeX's shared `zero_glue` (see `own_spec`).
    pub fn is_zero(&self) -> bool {
        self.width == 0 && self.stretch == 0 && self.shrink == 0 && !self.own_spec
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default)]
pub struct BoxNode {
    pub width: Scaled,
    pub depth: Scaled,
    pub height: Scaled,
    pub shift: Scaled,
    pub list: Vec<Node>,
    pub glue_order: u8,
    pub glue_sign: u8,
    pub glue_set: f64,
    /// e-TeX's `box_lr`: 0, `REVERSED` or `DLIST` (a box made in display math mode).
    pub lr: u8,
    /// Where the box was made, for SyncTeX.
    pub src: u32,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub enum Whatsit {
    Open { stream: u8, name: Vec<u8> },
    Write { stream: i32, toks: TokList },
    Close { stream: i32 },
    Special { toks: TokList },
    /// pdfTeX's `\special shipout`: expanded when shipped.
    LateSpecial { toks: TokList },
    Language { lang: i32, lhm: u8, rhm: u8 },
    /// \pdfliteral; `late` (`shipout`) data is expanded when shipped.
    PdfLiteral { mode: u8, late: bool, data: PdfData },
    PdfColorStack { stack: i32, cmd: u8, data: Option<PdfData> },
    PdfSetMatrix { data: PdfData },
    PdfSave,
    PdfRestore,
    PdfRefObj { n: i32 },
    PdfRefXForm { n: i32, width: Scaled, height: Scaled, depth: Scaled },
    PdfRefXImage { n: i32, width: Scaled, height: Scaled, depth: Scaled },
    /// Rule dimensions are `NULL_FLAG` when running (taken from the enclosing box).
    PdfAnnot { n: i32, width: Scaled, height: Scaled, depth: Scaled, data: PdfData },
    /// `user` when the action is `user {...}` text, which then includes /Subtype and /A.
    PdfStartLink { n: i32, width: Scaled, height: Scaled, depth: Scaled, attr: Option<PdfData>, action: PdfData, user: bool, shown: Vec<(Vec<u8>, bool)> },
    PdfEndLink,
    /// `n` is the destination's object number; `kind` is a `PDF_DEST_*` code.
    PdfDest { n: i32, id: crate::pdfext::DestId, kind: u8, zoom: Option<i32>, width: Scaled, height: Scaled, depth: Scaled },
    PdfThread { start: bool, width: Scaled, height: Scaled, depth: Scaled, attr: Option<PdfData>, id: crate::pdfext::DestId },
    PdfEndThread,
    PdfSavePos,
    PdfSnapRefPoint,
    PdfSnapY { comp: bool, glue: Glue, ratio: i32 },
    /// \pdfinterwordspaceon/off, \pdffakespace, \pdfrunninglinkoff/on (by extension code).
    PdfSimple { code: u32 },
}

impl Whatsit {
    /// Width, height and depth of a \pdfrefxform or \pdfrefximage node,
    /// the only whatsits pdfTeX gives dimensions.
    pub fn ref_dims(&self) -> Option<(Scaled, Scaled, Scaled)> {
        match self {
            Whatsit::PdfRefXForm { width, height, depth, .. } | Whatsit::PdfRefXImage { width, height, depth, .. } => Some((*width, *height, *depth)),
            _ => None,
        }
    }
}

/// Text attached to a pdfTeX whatsit: tokens until shipped, then a string.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub enum PdfData {
    Toks(TokList),
    Str(Vec<u8>),
}

pub const PDF_DEST_XYZ: u8 = 0;
pub const PDF_DEST_FIT: u8 = 1;
pub const PDF_DEST_FITH: u8 = 2;
pub const PDF_DEST_FITV: u8 = 3;
pub const PDF_DEST_FITB: u8 = 4;
pub const PDF_DEST_FITBH: u8 = 5;
pub const PDF_DEST_FITBV: u8 = 6;
pub const PDF_DEST_FITR: u8 = 7;

/// \pdfliteral modes.
pub const SET_ORIGIN: u8 = 0;
pub const DIRECT_PAGE: u8 = 1;
pub const DIRECT_ALWAYS: u8 = 2;

pub const COLORSTACK_SET: u8 = 0;
pub const COLORSTACK_PUSH: u8 = 1;
pub const COLORSTACK_POP: u8 = 2;
pub const COLORSTACK_CURRENT: u8 = 3;

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub enum Node {
    Char { font: u16, ch: u16 },
    Lig { font: u16, ch: u16, orig: Vec<u16>, subtype: u8 },
    HList(Box<BoxNode>),
    VList(Box<BoxNode>),
    Rule { width: Scaled, height: Scaled, depth: Scaled },
    Ins { number: u16, height: Scaled, depth: Scaled, split_top: Glue, float_cost: i32, list: Vec<Node> },
    /// `class` is e-TeX's mark class (0 for \mark).
    Mark { class: u16, toks: TokList },
    /// `pre` is pdfTeX's `\vadjust pre`.
    Adjust { list: Vec<Node>, pre: bool },
    Disc { pre: Vec<Node>, post: Vec<Node>, replace: u16 },
    Whatsit(Whatsit),
    /// `src` in math, glue and kern nodes and in boxes is where in the input
    /// the node was made, for SyncTeX (see `synctex.rs`); 0 when unknown.
    Math { subtype: u8, width: Scaled, src: u32 },
    Glue { glue: Glue, subtype: u8, leader: Option<Box<Node>>, src: u32 },
    Kern { width: Scaled, subtype: u8, src: u32 },
    /// pdfTeX's margin kern from character protrusion: `ch` in `font` sticks
    /// into the left (`left`) or right margin.
    MarginKern { width: Scaled, left: bool, font: u16, ch: u16 },
    Penalty(i32),
    /// An unset box from an alignment (§159). `b.glue_order` is the stretch
    /// order and `b.glue_sign` the shrink order, as in TeX.
    Unset(Box<Unset>),
    // --- items that appear only in math lists (§680–§698)
    Style(u8),
    Choice(Box<[Vec<Node>; 4]>),
    Noad(Box<Noad>),
    Fraction(Box<Fraction>),
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default)]
pub struct Unset {
    pub b: BoxNode,
    pub span: u8,
    pub stretch: Scaled,
    pub shrink: Scaled,
}

// noad types (§682–§687), numbered as in TeX so arithmetic on them works
pub const ORD_NOAD: u8 = 16;
pub const OP_NOAD: u8 = 17;
pub const BIN_NOAD: u8 = 18;
pub const REL_NOAD: u8 = 19;
pub const OPEN_NOAD: u8 = 20;
pub const CLOSE_NOAD: u8 = 21;
pub const PUNCT_NOAD: u8 = 22;
pub const INNER_NOAD: u8 = 23;
pub const RADICAL_NOAD: u8 = 24;
pub const FRACTION_NOAD: u8 = 25;
pub const UNDER_NOAD: u8 = 26;
pub const OVER_NOAD: u8 = 27;
pub const ACCENT_NOAD: u8 = 28;
pub const VCENTER_NOAD: u8 = 29;
pub const LEFT_NOAD: u8 = 30;
pub const RIGHT_NOAD: u8 = 31;
/// The `subtype` of a right noad that represents e-TeX's \middle (and its `chr`).
pub const MIDDLE_NOAD: u8 = 1;
pub const LIMITS: u8 = 1;
pub const NO_LIMITS: u8 = 2;
pub const DEFAULT_CODE: Scaled = 0o10000000000;

pub const DISPLAY_STYLE: u8 = 0;
pub const TEXT_STYLE: u8 = 2;
pub const SCRIPT_STYLE: u8 = 4;
pub const SCRIPT_SCRIPT_STYLE: u8 = 6;
pub const CRAMPED: u8 = 1;

/// A noad field (§681).
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default)]
pub enum Field {
    #[default]
    Empty,
    MathChar { fam: u8, ch: u8 },
    MathTextChar { fam: u8, ch: u8 },
    SubBox(Box<Node>),
    SubMlist(Vec<Node>),
}

impl Field {
    pub fn is_empty(&self) -> bool {
        matches!(self, Field::Empty)
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Delim {
    pub small_fam: u8,
    pub small_char: u8,
    pub large_fam: u8,
    pub large_char: u8,
}

impl Delim {
    pub fn is_null(&self) -> bool {
        *self == Delim::default()
    }
}

/// Every noad except fractions. `delim` is the left delimiter of a radical
/// or the delimiter of a \left/\right; `accent` is the accent character.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default)]
pub struct Noad {
    pub kind: u8,
    pub subtype: u8,
    pub nucleus: Field,
    pub supscr: Field,
    pub subscr: Field,
    pub delim: Delim,
    pub accent: (u8, u8),
    /// The translation, filled in by the first pass of mlist_to_hlist.
    pub new_hlist: Vec<Node>,
}

impl Noad {
    pub fn new(kind: u8) -> Noad {
        Noad { kind, ..Noad::default() }
    }
    pub fn scripts_allowed(&self) -> bool {
        self.kind >= ORD_NOAD && self.kind < LEFT_NOAD
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default)]
pub struct Fraction {
    pub thickness: Scaled,
    pub numerator: Field,
    pub denominator: Field,
    pub left: Delim,
    pub right: Delim,
    pub new_hlist: Vec<Node>,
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
        Node::Glue { glue: g, subtype: NORMAL, leader: None, src: 0 }
    }
    pub fn new_param_glue(g: Glue, code: usize) -> Node {
        Node::Glue { glue: g, subtype: code as u8 + 1, leader: None, src: 0 }
    }
    pub fn new_kern(w: Scaled) -> Node {
        Node::Kern { width: w, subtype: NORMAL, src: 0 }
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

impl Node {
    /// TeX's node `type` (§133–§159, §682–§688); `None` for a character node.
    pub fn tex_type(&self) -> Option<u8> {
        Some(match self {
            Node::Char { .. } => return None,
            Node::HList(_) => 0,
            Node::VList(_) => 1,
            Node::Rule { .. } => 2,
            Node::Ins { .. } => 3,
            Node::Mark { .. } => 4,
            Node::Adjust { .. } => 5,
            Node::Lig { .. } => 6,
            Node::Disc { .. } => 7,
            Node::Whatsit(_) => 8,
            Node::Math { .. } => 9,
            Node::Glue { .. } => 10,
            Node::Kern { .. } => 11,
            Node::Penalty(_) => 12,
            Node::Unset(_) => 13,
            Node::Style(_) => 14,
            Node::Choice(_) => 15,
            Node::Noad(n) => n.kind,
            Node::Fraction(_) => 25,
            Node::MarginKern { .. } => 40,
        })
    }
}

pub const REVERSED: u8 = 1;
pub const DLIST: u8 = 2;

pub fn new_null_box() -> BoxNode {
    BoxNode::default()
}
