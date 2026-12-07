//! InstanTeX: a TeX engine in Rust.
//!
//! The engine follows tex.web closely so that documents typeset exactly as they do
//! with Knuth's TeX, while the data structures are designed for speed and for
//! incremental recompilation (cloneable state, shared token lists).

pub mod pk;
pub mod t1subset;
pub mod tounicode;
pub mod align;
pub mod arith;
pub mod cmd;
pub mod cond;
pub mod engine;
pub mod eqtb;
pub mod etex;
pub mod random;
pub mod rawvec;
pub mod pdfext;
pub mod image;
pub mod microtype;
pub mod pdfread;
pub mod regex;
pub mod shell;
pub mod synctex;
pub mod vf;
pub mod expand;
pub mod files;
pub mod fmt;
pub mod fxhash;
pub mod hyph;
pub mod input;
pub mod linebreak;
pub mod maincontrol;
pub mod math;
pub mod node;
pub mod pack;
pub mod page;
pub mod pdf;
pub mod prefixed;
pub mod primitives;
pub mod scan;
pub mod snapshot;
pub mod show;
pub mod tfm;
pub mod trace;
pub mod token;

pub use engine::Engine;
pub use files::FileFinder;
