//! Command codes (tex.web §207–§210) and modifier codes.
#![allow(dead_code)]

pub const RELAX: u8 = 0;
pub const ESCAPE: u8 = 0;
pub const LEFT_BRACE: u8 = 1;
pub const RIGHT_BRACE: u8 = 2;
pub const MATH_SHIFT: u8 = 3;
pub const TAB_MARK: u8 = 4;
pub const CAR_RET: u8 = 5;
pub const OUT_PARAM: u8 = 5;
pub const MAC_PARAM: u8 = 6;
pub const SUP_MARK: u8 = 7;
pub const SUB_MARK: u8 = 8;
pub const IGNORE: u8 = 9;
pub const ENDV: u8 = 9;
pub const SPACER: u8 = 10;
pub const LETTER: u8 = 11;
pub const OTHER_CHAR: u8 = 12;
pub const ACTIVE_CHAR: u8 = 13;
pub const PAR_END: u8 = 13;
pub const MATCH: u8 = 13;
pub const COMMENT: u8 = 14;
pub const END_MATCH: u8 = 14;
pub const STOP: u8 = 14;
pub const INVALID_CHAR: u8 = 15;
pub const DELIM_NUM: u8 = 15;
pub const MAX_CHAR_CODE: u8 = 15;
pub const CHAR_NUM: u8 = 16;
pub const MATH_CHAR_NUM: u8 = 17;
pub const MARK: u8 = 18;
pub const XRAY: u8 = 19;
pub const MAKE_BOX: u8 = 20;
pub const HMOVE: u8 = 21;
pub const VMOVE: u8 = 22;
pub const UN_HBOX: u8 = 23;
pub const UN_VBOX: u8 = 24;
pub const REMOVE_ITEM: u8 = 25;
pub const HSKIP: u8 = 26;
pub const VSKIP: u8 = 27;
pub const MSKIP: u8 = 28;
pub const KERN: u8 = 29;
pub const MKERN: u8 = 30;
pub const LEADER_SHIP: u8 = 31;
pub const HALIGN: u8 = 32;
pub const VALIGN: u8 = 33;
pub const NO_ALIGN: u8 = 34;
pub const VRULE: u8 = 35;
pub const HRULE: u8 = 36;
pub const INSERT: u8 = 37;
pub const VADJUST: u8 = 38;
pub const IGNORE_SPACES: u8 = 39;
pub const AFTER_ASSIGNMENT: u8 = 40;
pub const AFTER_GROUP: u8 = 41;
pub const BREAK_PENALTY: u8 = 42;
pub const START_PAR: u8 = 43;
pub const ITAL_CORR: u8 = 44;
pub const ACCENT: u8 = 45;
pub const MATH_ACCENT: u8 = 46;
pub const DISCRETIONARY: u8 = 47;
pub const EQ_NO: u8 = 48;
pub const LEFT_RIGHT: u8 = 49;
pub const MATH_COMP: u8 = 50;
pub const LIMIT_SWITCH: u8 = 51;
pub const ABOVE: u8 = 52;
pub const MATH_STYLE: u8 = 53;
pub const MATH_CHOICE: u8 = 54;
pub const NON_SCRIPT: u8 = 55;
pub const VCENTER: u8 = 56;
pub const CASE_SHIFT: u8 = 57;
pub const MESSAGE: u8 = 58;
pub const EXTENSION: u8 = 59;
pub const IN_STREAM: u8 = 60;
pub const BEGIN_GROUP: u8 = 61;
pub const END_GROUP: u8 = 62;
pub const OMIT: u8 = 63;
pub const EX_SPACE: u8 = 64;
pub const NO_BOUNDARY: u8 = 65;
pub const RADICAL: u8 = 66;
pub const END_CS_NAME: u8 = 67;
pub const MIN_INTERNAL: u8 = 68;
pub const CHAR_GIVEN: u8 = 68;
pub const MATH_GIVEN: u8 = 69;
pub const LAST_ITEM: u8 = 70;
pub const MAX_NON_PREFIXED_COMMAND: u8 = 70;
pub const TOKS_REGISTER: u8 = 71;
pub const ASSIGN_TOKS: u8 = 72;
pub const ASSIGN_INT: u8 = 73;
pub const ASSIGN_DIMEN: u8 = 74;
pub const ASSIGN_GLUE: u8 = 75;
pub const ASSIGN_MU_GLUE: u8 = 76;
pub const ASSIGN_FONT_DIMEN: u8 = 77;
pub const ASSIGN_FONT_INT: u8 = 78;
pub const SET_AUX: u8 = 79;
pub const SET_PREV_GRAF: u8 = 80;
pub const SET_PAGE_DIMEN: u8 = 81;
pub const SET_PAGE_INT: u8 = 82;
pub const SET_BOX_DIMEN: u8 = 83;
pub const SET_SHAPE: u8 = 84;
pub const DEF_CODE: u8 = 85;
pub const DEF_FAMILY: u8 = 86;
pub const SET_FONT: u8 = 87;
pub const DEF_FONT: u8 = 88;
pub const REGISTER: u8 = 89;
pub const MAX_INTERNAL: u8 = 89;
pub const ADVANCE: u8 = 90;
pub const MULTIPLY: u8 = 91;
pub const DIVIDE: u8 = 92;
pub const PREFIX: u8 = 93;
pub const LET: u8 = 94;
pub const SHORTHAND_DEF: u8 = 95;
pub const READ_TO_CS: u8 = 96;
pub const DEF: u8 = 97;
pub const SET_BOX: u8 = 98;
pub const HYPH_DATA: u8 = 99;
pub const SET_INTERACTION: u8 = 100;
pub const MAX_COMMAND: u8 = 100;
pub const UNDEFINED_CS: u8 = 101;
pub const EXPAND_AFTER: u8 = 102;
pub const NO_EXPAND: u8 = 103;
pub const INPUT: u8 = 104;
pub const IF_TEST: u8 = 105;
pub const FI_OR_ELSE: u8 = 106;
pub const CS_NAME: u8 = 107;
pub const CONVERT: u8 = 108;
pub const THE: u8 = 109;
pub const TOP_BOT_MARK: u8 = 110;
pub const CALL: u8 = 111;
pub const LONG_CALL: u8 = 112;
pub const OUTER_CALL: u8 = 113;
pub const LONG_OUTER_CALL: u8 = 114;
pub const END_TEMPLATE: u8 = 115;
pub const DONT_EXPAND: u8 = 116;

pub const NO_EXPAND_FLAG: u32 = 257;

// Value levels for scan_something_internal.
pub const INT_VAL: u8 = 0;
pub const DIMEN_VAL: u8 = 1;
pub const GLUE_VAL: u8 = 2;
pub const MU_VAL: u8 = 3;
pub const IDENT_VAL: u8 = 4;
pub const TOK_VAL: u8 = 5;

// make_box modifiers (§1071)
pub const BOX_CODE: u32 = 0;
pub const COPY_CODE: u32 = 1;
pub const LAST_BOX_CODE: u32 = 2;
pub const VSPLIT_CODE: u32 = 3;
pub const VTOP_CODE: u32 = 4;
// vtop_code + vmode/hmode: \vbox = VTOP_CODE+1, \hbox = VTOP_CODE+2

// box context codes (§1071)
pub const BOX_FLAG: i32 = 0o10000000000;
pub const GLOBAL_BOX_FLAG: i32 = BOX_FLAG + 32768;
pub const SHIP_OUT_FLAG: i32 = BOX_FLAG + 65536;
pub const LEADER_FLAG: i32 = SHIP_OUT_FLAG + 1;

// last_item modifiers (pdftex.web §416)
pub const LAST_NODE_TYPE_CODE: u32 = 3;
pub const INPUT_LINE_NO_CODE: u32 = 4;
pub const BADNESS_CODE: u32 = 5;
pub const PDFTEX_VERSION_CODE: u32 = 6;
pub const PDF_LAST_OBJ_CODE: u32 = 7;
pub const PDF_LAST_XFORM_CODE: u32 = 8;
pub const PDF_LAST_XIMAGE_CODE: u32 = 9;
pub const PDF_LAST_XIMAGE_PAGES_CODE: u32 = 10;
pub const PDF_LAST_ANNOT_CODE: u32 = 11;
pub const PDF_LAST_X_POS_CODE: u32 = 12;
pub const PDF_LAST_Y_POS_CODE: u32 = 13;
pub const PDF_RETVAL_CODE: u32 = 14;
pub const PDF_LAST_XIMAGE_COLORDEPTH_CODE: u32 = 15;
pub const ELAPSED_TIME_CODE: u32 = 16;
pub const PDF_SHELL_ESCAPE_CODE: u32 = 17;
pub const RANDOM_SEED_CODE: u32 = 18;
pub const PDF_LAST_LINK_CODE: u32 = 19;
pub const ETEX_INT: u32 = 20;
pub const ETEX_VERSION_CODE: u32 = ETEX_INT;
pub const CURRENT_GROUP_LEVEL_CODE: u32 = ETEX_INT + 1;
pub const CURRENT_GROUP_TYPE_CODE: u32 = ETEX_INT + 2;
pub const CURRENT_IF_LEVEL_CODE: u32 = ETEX_INT + 3;
pub const CURRENT_IF_TYPE_CODE: u32 = ETEX_INT + 4;
pub const CURRENT_IF_BRANCH_CODE: u32 = ETEX_INT + 5;
pub const GLUE_STRETCH_ORDER_CODE: u32 = ETEX_INT + 6;
pub const GLUE_SHRINK_ORDER_CODE: u32 = ETEX_INT + 7;
pub const ETEX_DIM: u32 = ETEX_INT + 8;
pub const FONT_CHAR_WD_CODE: u32 = ETEX_DIM;
pub const FONT_CHAR_HT_CODE: u32 = ETEX_DIM + 1;
pub const FONT_CHAR_DP_CODE: u32 = ETEX_DIM + 2;
pub const FONT_CHAR_IC_CODE: u32 = ETEX_DIM + 3;
pub const PAR_SHAPE_LENGTH_CODE: u32 = ETEX_DIM + 4;
pub const PAR_SHAPE_INDENT_CODE: u32 = ETEX_DIM + 5;
pub const PAR_SHAPE_DIMEN_CODE: u32 = ETEX_DIM + 6;
pub const GLUE_STRETCH_CODE: u32 = ETEX_DIM + 7;
pub const GLUE_SHRINK_CODE: u32 = ETEX_DIM + 8;
pub const ETEX_GLUE: u32 = ETEX_DIM + 9;
pub const MU_TO_GLUE_CODE: u32 = ETEX_GLUE;
pub const ETEX_MU: u32 = ETEX_GLUE + 1;
pub const GLUE_TO_MU_CODE: u32 = ETEX_MU;
pub const ETEX_EXPR: u32 = ETEX_MU + 1;
/// e-TeX's `unless_code`: added to an if code by `\unless`.
pub const UNLESS_CODE: u32 = 32;

// convert codes
pub const NUMBER_CODE: u32 = 0;
pub const ROMAN_NUMERAL_CODE: u32 = 1;
pub const STRING_CODE: u32 = 2;
pub const MEANING_CODE: u32 = 3;
pub const FONT_NAME_CODE: u32 = 4;
pub const JOB_NAME_CODE: u32 = 5;

// top_bot_mark
pub const TOP_MARK_CODE: u32 = 0;
pub const FIRST_MARK_CODE: u32 = 1;
pub const BOT_MARK_CODE: u32 = 2;
pub const SPLIT_FIRST_MARK_CODE: u32 = 3;
pub const SPLIT_BOT_MARK_CODE: u32 = 4;

// if codes
pub const IF_CHAR_CODE: u32 = 0;
pub const IF_CAT_CODE: u32 = 1;
pub const IF_INT_CODE: u32 = 2;
pub const IF_DIM_CODE: u32 = 3;
pub const IF_ODD_CODE: u32 = 4;
pub const IF_VMODE_CODE: u32 = 5;
pub const IF_HMODE_CODE: u32 = 6;
pub const IF_MMODE_CODE: u32 = 7;
pub const IF_INNER_CODE: u32 = 8;
pub const IF_VOID_CODE: u32 = 9;
pub const IF_HBOX_CODE: u32 = 10;
pub const IF_VBOX_CODE: u32 = 11;
pub const IFX_CODE: u32 = 12;
pub const IF_EOF_CODE: u32 = 13;
pub const IF_TRUE_CODE: u32 = 14;
pub const IF_FALSE_CODE: u32 = 15;
pub const IF_CASE_CODE: u32 = 16;
pub const IF_DEF_CODE: u32 = 17;
pub const IF_CS_CODE: u32 = 18;
pub const IF_FONT_CHAR_CODE: u32 = 19;
pub const IF_IN_CSNAME_CODE: u32 = 20;
pub const IF_PDFPRIMITIVE_CODE: u32 = 21;
pub const IF_PDFABS_NUM_CODE: u32 = 22;
pub const IF_PDFABS_DIM_CODE: u32 = 23;

pub const FI_CODE: u32 = 2;
pub const ELSE_CODE: u32 = 3;
pub const OR_CODE: u32 = 4;
pub const IF_CODE: u32 = 1;

// xray
pub const SHOW_CODE: u32 = 0;
pub const SHOW_BOX_CODE: u32 = 1;
pub const SHOW_THE_CODE: u32 = 2;
pub const SHOW_LISTS_CODE: u32 = 3;
pub const SHOW_GROUPS: u32 = 4;
pub const SHOW_TOKENS: u32 = 5;
pub const SHOW_IFS: u32 = 6;

// extension
pub const OPEN_NODE: u32 = 0;
pub const WRITE_NODE: u32 = 1;
pub const CLOSE_NODE: u32 = 2;
pub const SPECIAL_NODE: u32 = 3;
pub const LANGUAGE_NODE: u32 = 4;
pub const IMMEDIATE_CODE: u32 = 4;
pub const SET_LANGUAGE_CODE: u32 = 5;

// def_code
pub const CAT_CODE_BASE: u32 = 0;
pub const LC_CODE_BASE: u32 = 1;
pub const UC_CODE_BASE: u32 = 2;
pub const SF_CODE_BASE: u32 = 3;
pub const MATH_CODE_BASE: u32 = 4;
pub const DEL_CODE_BASE: u32 = 5;

// register kinds
pub const REG_INT: u32 = 0;
pub const REG_DIMEN: u32 = 1;
pub const REG_GLUE: u32 = 2;
pub const REG_MU: u32 = 3;

// skip modifiers (§1058)
pub const FIL_CODE: u32 = 0;
pub const FILL_CODE: u32 = 1;
pub const SS_CODE: u32 = 2;
pub const FIL_NEG_CODE: u32 = 3;
pub const SKIP_CODE: u32 = 4;
pub const MSKIP_CODE: u32 = 5;

// modes
pub const VMODE: i32 = 1;
pub const HMODE: i32 = VMODE + MAX_COMMAND as i32 + 1;
pub const MMODE: i32 = HMODE + MAX_COMMAND as i32 + 1;

// group codes
pub const BOTTOM_LEVEL: u8 = 0;
pub const SIMPLE_GROUP: u8 = 1;
pub const HBOX_GROUP: u8 = 2;
pub const ADJUSTED_HBOX_GROUP: u8 = 3;
pub const VBOX_GROUP: u8 = 4;
pub const VTOP_GROUP: u8 = 5;
pub const ALIGN_GROUP: u8 = 6;
pub const NO_ALIGN_GROUP: u8 = 7;
pub const OUTPUT_GROUP: u8 = 8;
pub const MATH_GROUP: u8 = 9;
pub const DISC_GROUP: u8 = 10;
pub const INSERT_GROUP: u8 = 11;
pub const VCENTER_GROUP: u8 = 12;
pub const MATH_CHOICE_GROUP: u8 = 13;
pub const SEMI_SIMPLE_GROUP: u8 = 14;
pub const MATH_SHIFT_GROUP: u8 = 15;
pub const MATH_LEFT_GROUP: u8 = 16;

pub const IGNORE_DEPTH: i32 = -65536000;
