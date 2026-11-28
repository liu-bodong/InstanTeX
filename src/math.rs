//! Math typesetting is the next milestone. Until then a formula is reported
//! once and skipped, so text documents with a stray formula still produce output.

use crate::cmd::*;
use crate::engine::Engine;
use crate::node::Node;

pub fn init_math(e: &mut Engine) {
    if !e.math_warned {
        e.math_warned = true;
        e.print_err("Sorry, InstanTeX does not typeset math yet; formulas are skipped");
        e.error();
    }
    // Skip to the closing $ (or $$ for displays).
    e.get_token();
    let display = e.cur_cmd == MATH_SHIFT;
    if !display {
        e.back_input();
    }
    let mut depth = 0;
    loop {
        e.get_token();
        if e.stop_requested {
            return;
        }
        match e.cur_cmd {
            LEFT_BRACE => depth += 1,
            RIGHT_BRACE => depth -= 1,
            MATH_SHIFT if depth <= 0 => {
                if display {
                    e.get_token();
                    if e.cur_cmd != MATH_SHIFT {
                        e.back_input();
                    }
                }
                return;
            }
            _ => {}
        }
    }
}

pub fn math_command(e: &mut Engine) {
    e.fatal_error("(math mode is not supported yet)");
}

pub fn math_right_brace(e: &mut Engine) {
    e.fatal_error("(math mode is not supported yet)");
}

pub fn append_box_noad(e: &mut Engine, _b: Node) {
    e.fatal_error("(math mode is not supported yet)");
}
