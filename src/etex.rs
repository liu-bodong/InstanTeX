//! e-TeX's extended mode (pdftex.web part 53a) and the pdfTeX primitives that
//! LaTeX relies on. Everything here is only reachable after
//! `enter_extended_mode`, so compatibility mode stays identical to Knuth's TeX.

use crate::cmd::*;
use crate::engine::Engine;
use crate::eqtb::{dimen, int, toks};

/// Enters extended mode: defines the e-TeX and pdfTeX primitives, as
/// `pdftex -ini -etex` does before reading the first line.
pub fn enter_extended_mode(e: &mut Engine) {
    e.etex = true;
    let saved = e.no_new_control_sequence;
    e.no_new_control_sequence = false;
    init_etex_primitives(e);
    e.no_new_control_sequence = saved;
}

fn init_etex_primitives(e: &mut Engine) {
    for i in int::TEX_COUNT..int::COUNT {
        e.primitive(int::NAMES[i], ASSIGN_INT, i as u32);
    }
    for i in dimen::TEX_COUNT..dimen::COUNT {
        e.primitive(dimen::NAMES[i], ASSIGN_DIMEN, i as u32);
    }
    for i in toks::TEX_COUNT..toks::COUNT {
        e.primitive(toks::NAMES[i], ASSIGN_TOKS, i as u32);
    }
    e.primitive("protected", PREFIX, 8);
}
