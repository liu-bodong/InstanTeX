//! Alignments (\halign, \valign) are the next milestone. For now they are
//! reported as errors and their material is skipped, so documents keep going.

use crate::cmd::*;
use crate::engine::Engine;

fn skip_group(e: &mut Engine) {
    // Skip an optional "to <dimen>"/"spread <dimen>" and a balanced {...} group.
    loop {
        e.get_token();
        if e.cur_cmd == LEFT_BRACE || e.stop_requested {
            break;
        }
    }
    let mut depth = 1;
    while depth > 0 && !e.stop_requested {
        e.get_token();
        match e.cur_cmd {
            LEFT_BRACE => depth += 1,
            RIGHT_BRACE => depth -= 1,
            _ => {}
        }
    }
}

pub fn init_align(e: &mut Engine) {
    e.print_err("Sorry, InstanTeX does not support ");
    e.print_cmd_chr(e.cur_cmd, e.cur_chr);
    e.print(" yet");
    e.error();
    skip_group(e);
}

pub fn insert_v_template(e: &mut Engine) {
    e.fatal_error("(alignment templates are not supported yet)");
}

pub fn do_endv(e: &mut Engine) {
    e.fatal_error("(alignments are not supported yet)");
}

pub fn align_peek(e: &mut Engine) {
    e.fatal_error("(alignments are not supported yet)");
}
