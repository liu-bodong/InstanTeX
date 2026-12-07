//! pdfTeX's PDF extensions (pdftex.web part 53, "Implement \pdf..."):
//! literals, colour stacks, raw objects, forms, images, annotations, links,
//! destinations, outlines and the document-level dictionaries.
//!
//! Scanning happens here, as in pdfTeX. Shipping a page resolves everything
//! that depends on the order of shipping (late literals, colour stacks,
//! \pdfsavepos), so the PDF back end can render pages independently.

use crate::arith::{Scaled, NULL_FLAG};
use crate::cmd::*;
use crate::engine::Engine;
use crate::eqtb::{dimen, int};
use crate::node::*;
use crate::token::TokList;
use std::collections::HashMap;

/// A PDF object created by a primitive; its number is visible to TeX code.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub enum PdfObj {
    /// \pdfobj: written as a stream when `stream`, from a file when `file`.
    Raw { stream: bool, attr: Option<Vec<u8>>, file: bool, data: Vec<u8> },
    /// \pdfobj reserveobjnum, or a number reserved for an annotation.
    Reserved,
    /// \pdfxform: the box and its dictionary additions.
    XForm { b: Box<Node>, attr: Option<Vec<u8>>, resources: Option<Vec<u8>>, width: Scaled, height: Scaled, depth: Scaled },
    /// \pdfximage.
    XImage(Box<crate::image::Image>),
    /// A complete object body prepared by the engine (outline entries, actions).
    Body(Vec<u8>),
    /// An outline entry, linked up when the document is written.
    Outline(Box<Outline>),
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default)]
pub struct Outline {
    pub action: i32,
    pub title: i32,
    pub count: i32,
    pub attr: Option<Vec<u8>>,
    pub prev: i32,
    pub next: i32,
    pub first: i32,
    pub last: i32,
    pub parent: i32,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
pub enum DestId {
    Num(i32),
    Name(Vec<u8>),
}

/// One colour stack (pdfTeX's utils.c).
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct ColorStack {
    pub mode: u8,
    pub page_start: bool,
    pub page_current: Vec<u8>,
    pub page_stack: Vec<Vec<u8>>,
    /// The stack inside a form (\pdfxform): it starts from `form_init`
    /// in every form, as in pdfTeX.
    pub form_init: Vec<u8>,
    pub form_current: Vec<u8>,
    pub form_stack: Vec<Vec<u8>>,
}

impl ColorStack {
    fn new(mode: u8, page_start: bool, init: Vec<u8>) -> Self {
        ColorStack { mode, page_start, page_current: init.clone(), page_stack: Vec::new(), form_init: init.clone(), form_current: init, form_stack: Vec::new() }
    }
}

const COLOR_DEFAULT: &[u8] = b"0 g 0 G";

/// Document-wide PDF state.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct PdfState {
    /// Highest object number handed out so far.
    pub obj_count: i32,
    pub objs: HashMap<i32, PdfObj>,
    pub info: Vec<u8>,
    pub catalog: Vec<u8>,
    pub catalog_openaction: i32,
    pub names: Vec<u8>,
    pub trailer: Vec<u8>,
    pub trailer_id: Vec<u8>,
    pub first_outline: i32,
    pub last_outline: i32,
    pub parent_outline: i32,
    /// Destinations by identifier, with their object numbers.
    pub dests: HashMap<DestId, i32>,
    /// Destinations that have been placed on a page.
    pub dests_placed: std::collections::HashSet<i32>,
    /// Object numbers of pages that were referenced before being shipped.
    pub page_objs: HashMap<i32, i32>,
    pub threads: HashMap<DestId, i32>,
    pub color_stacks: Vec<ColorStack>,
    pub last_obj: i32,
    pub last_xform: i32,
    pub last_ximage: i32,
    pub last_ximage_pages: i32,
    pub last_ximage_colordepth: i32,
    pub last_annot: i32,
    pub last_link: i32,
    pub last_x_pos: i32,
    pub last_y_pos: i32,
    pub retval: i32,
    pub map_files: Vec<Vec<u8>>,
    pub map_lines: Vec<Vec<u8>>,
    pub font_attr: HashMap<usize, Vec<u8>>,
    pub glyph_to_unicode: HashMap<Vec<u8>, Vec<u8>>,
    /// Images whose file name has been printed (pdfTeX prints `<name>` when
    /// it writes an image, on the first page that uses it).
    pub images_written: std::collections::HashSet<i32>,
    /// Names to print once the page being shipped has been announced.
    /// Images first written on the page being shipped, and whether each is a PDF page with a group.
    pub image_notes: Vec<(String, bool)>,
    /// \pdfmatch's last match: the position and text of the match and its groups.
    pub last_match: Vec<Option<(usize, Vec<u8>)>>,
    /// Whether whatsits are being resolved inside a form rather than a page.
    pub form_mode: bool,
    /// Object numbers reserved for font dictionaries by \pdffontobjnum.
    pub font_objs: HashMap<usize, i32>,
    /// The number in each form's and image's resource name (/Fm<n>, /Im<n>):
    /// pdfTeX counts forms and images separately, from 1.
    pub xobj_names: HashMap<i32, i32>,
    pub xform_count: i32,
    /// Fonts given \pdfnobuiltintounicode: no ToUnicode CMap from their built-in encoding.
    pub nobuiltin_tounicode: std::collections::HashSet<usize>,
    pub ximage_count: i32,
    /// `fixed_decimal_digits`: \pdfdecimaldigits when the first page was shipped.
    pub decimal_digits: Option<u8>,
    /// The positions of the open \\pdfsave's of the page or form being shipped.
    #[serde(skip)]
    pub pos_stack: Vec<(Scaled, Scaled)>,
    /// The height of the page after which each form was shipped: pdfTeX's
    /// `cur_page_height`, which a form's text moves the origin to.
    pub form_page_height: HashMap<i32, Scaled>,
    /// Forms whose whatsits have been resolved, and forms referenced on the
    /// page being shipped that are still to be resolved (pdfTeX's
    /// `pdf_xform_list`).
    pub forms_shipped: std::collections::HashSet<i32>,
    pub forms_pending: Vec<i32>,
}

impl Default for PdfState {
    fn default() -> Self {
        PdfState {
            obj_count: 0,
            objs: HashMap::new(),
            info: Vec::new(),
            catalog: Vec::new(),
            catalog_openaction: 0,
            names: Vec::new(),
            trailer: Vec::new(),
            trailer_id: Vec::new(),
            first_outline: 0,
            last_outline: 0,
            parent_outline: 0,
            dests: HashMap::new(),
            dests_placed: Default::default(),
            page_objs: HashMap::new(),
            threads: HashMap::new(),
            color_stacks: vec![ColorStack::new(DIRECT_ALWAYS, true, COLOR_DEFAULT.to_vec())],
            last_obj: 0,
            last_xform: 0,
            last_ximage: 0,
            last_ximage_pages: 0,
            last_ximage_colordepth: 0,
            last_annot: 0,
            last_link: 0,
            last_x_pos: 0,
            last_y_pos: 0,
            retval: 0,
            map_files: Vec::new(),
            map_lines: Vec::new(),
            font_attr: HashMap::new(),
            glyph_to_unicode: HashMap::new(),
            images_written: Default::default(),
            image_notes: Vec::new(),
            last_match: Vec::new(),
            form_mode: false,
            font_objs: HashMap::new(),
            xobj_names: HashMap::new(),
            xform_count: 0,
            nobuiltin_tounicode: Default::default(),
            decimal_digits: None,
            form_page_height: HashMap::new(),
            pos_stack: Vec::new(),
            ximage_count: 0,
            forms_shipped: Default::default(),
            forms_pending: Vec::new(),
        }
    }
}

impl PdfState {
    pub fn new_objnum(&mut self) -> i32 {
        self.obj_count += 1;
        self.obj_count
    }

    /// pdfTeX's `get_obj` for destinations: the object number for `id`,
    /// creating it if needed.
    pub fn dest_obj(&mut self, id: DestId) -> i32 {
        if let Some(&n) = self.dests.get(&id) {
            return n;
        }
        let n = self.new_objnum();
        self.dests.insert(id, n);
        n
    }

    /// The object number of a font's dictionary, for \pdffontobjnum.
    pub fn font_obj(&mut self, f: usize) -> i32 {
        if let Some(&n) = self.font_objs.get(&f) {
            return n;
        }
        let n = self.new_objnum();
        self.font_objs.insert(f, n);
        n
    }

    pub fn page_obj(&mut self, page: i32) -> i32 {
        if let Some(&n) = self.page_objs.get(&page) {
            return n;
        }
        let n = self.new_objnum();
        self.page_objs.insert(page, n);
        n
    }

    fn outline_list_count(&self, mut p: i32) -> u32 {
        let mut k = 1u32;
        while let Some(PdfObj::Outline(o)) = self.objs.get(&p) {
            if o.prev == 0 {
                break;
            }
            k += 1;
            p = o.prev;
        }
        k
    }

    fn outline(&mut self, n: i32) -> &mut Outline {
        match self.objs.get_mut(&n) {
            Some(PdfObj::Outline(o)) => o,
            _ => panic!("not an outline"),
        }
    }
}

/// pdfTeX's `pdf_print_str`: a PDF string, unless it already is one.
pub fn pdf_str(s: &[u8]) -> Vec<u8> {
    if s.is_empty() {
        return b"()".to_vec();
    }
    let (i, j) = (0, s.len() - 1);
    if s[i] == b'(' && s[j] == b')' {
        return s.to_vec();
    }
    if s[i] == b'<' && s[j] == b'>' && s.len().is_multiple_of(2) && s[1..j].iter().all(|c| c.is_ascii_hexdigit()) {
        return s.to_vec();
    }
    let mut o = Vec::with_capacity(s.len() + 2);
    o.push(b'(');
    o.extend_from_slice(s);
    o.push(b')');
    o
}

impl PdfData {
    pub fn bytes(&self) -> &[u8] {
        match self {
            PdfData::Str(s) => s,
            PdfData::Toks(_) => b"",
        }
    }
}

impl Engine {
    /// pdfTeX's `pdf_error`: an error that ends the run.
    pub fn pdf_error(&mut self, t: &str, p: &str) {
        if self.stop_requested {
            return;
        }
        self.print_err("pdfTeX error");
        if !t.is_empty() {
            self.print(" (");
            self.print(t);
            self.print(")");
        }
        self.print(": ");
        self.print(p);
        self.help = Vec::new();
        self.error();
        self.fatal = Some(format!("pdfTeX error ({t}): {p}"));
        self.stop_requested = true;
    }

    /// web2c's `pdftex_warn`, with no file open.
    pub fn pdftex_warn(&mut self, m: &str) {
        self.print_ln();
        self.print_ln();
        self.print("pdfTeX warning: ");
        self.print(self.invocation_name);
        self.print(": ");
        self.print(m);
        self.print_ln();
    }

    pub fn pdf_warning(&mut self, t: &str, p: &str, prepend_nl: bool, append_nl: bool) {
        if prepend_nl {
            self.print_ln();
        }
        self.print("pdfTeX warning");
        if !t.is_empty() {
            self.print(" (");
            self.print(t);
            self.print(")");
        }
        self.print(": ");
        self.print(p);
        if append_nl {
            self.print_ln();
        }
    }

    fn check_pdfoutput(&mut self, s: &str, is_error: bool) -> bool {
        if self.eq.int[int::PDF_OUTPUT] <= 0 {
            if is_error {
                self.pdf_error(s, "not allowed in DVI mode (\\pdfoutput <= 0)");
            } else {
                self.pdf_warning(s, "not allowed in DVI mode (\\pdfoutput <= 0); ignoring it", true, true);
            }
            return false;
        }
        true
    }

    /// `scan_pdf_ext_toks` followed by `tokens_to_string`.
    fn pdf_text(&mut self) -> Vec<u8> {
        self.scan_pdf_ext_string()
    }

    fn pdf_toks(&mut self, late: bool) -> TokList {
        let (t, _) = self.scan_toks(false, !late);
        t.into()
    }

    fn append_whatsit(&mut self, w: Whatsit) {
        self.tail_append(Node::Whatsit(w));
    }

    /// `scan_alt_rule`: width, height and depth keywords in any order.
    fn scan_alt_rule(&mut self) -> (Scaled, Scaled, Scaled) {
        let (mut w, mut h, mut d) = (NULL_FLAG, NULL_FLAG, NULL_FLAG);
        loop {
            if self.scan_keyword("width") {
                self.scan_normal_dimen();
                w = self.cur_val;
            } else if self.scan_keyword("height") {
                self.scan_normal_dimen();
                h = self.cur_val;
            } else if self.scan_keyword("depth") {
                self.scan_normal_dimen();
                d = self.cur_val;
            } else {
                break;
            }
        }
        (w, h, d)
    }

    /// `scan_action` plus `write_action`: the action dictionary as text, and
    /// the action as \showbox displays it (after ` action`).
    /// The display is text, each part marked when pdfTeX shows it with `print_mark`.
    fn scan_action(&mut self) -> Option<(Vec<u8>, Vec<(Vec<u8>, bool)>)> {
        #[derive(PartialEq)]
        enum T {
            User,
            Goto,
            Thread,
            Page,
        }
        let mut t = if self.scan_keyword("user") {
            T::User
        } else if self.scan_keyword("goto") {
            T::Goto
        } else if self.scan_keyword("thread") {
            T::Thread
        } else {
            self.pdf_error("ext1", "action type missing");
            return None;
        };
        if t == T::User {
            let u = self.pdf_text();
            let shown = vec![(b" user".to_vec(), false), (u.clone(), true)];
            return Some((u, shown));
        }
        let file = if self.scan_keyword("file") { Some(self.pdf_text()) } else { None };
        let mut struct_id: Option<Vec<u8>> = None;
        if self.scan_keyword("struct") {
            if t != T::Goto {
                self.pdf_error("ext1", "only GoTo action can be used with `struct'");
                return None;
            }
            if file.is_some() || self.scan_keyword("name") {
                struct_id = Some(self.pdf_text());
            } else if self.scan_keyword("num") {
                self.scan_int();
                if self.cur_val <= 0 {
                    self.pdf_error("ext1", "num identifier must be positive");
                    return None;
                }
                struct_id = Some(self.cur_val.to_string().into_bytes());
            } else {
                self.pdf_error("ext1", "identifier type missing");
                return None;
            }
        }
        let _ = struct_id;
        let mut page_toks = Vec::new();
        let mut page = 0;
        let id: DestId;
        if self.scan_keyword("page") {
            if t != T::Goto {
                self.pdf_error("ext1", "only GoTo action can be used with `page'");
                return None;
            }
            t = T::Page;
            self.scan_int();
            if self.cur_val <= 0 {
                self.pdf_error("ext1", "page number must be positive");
                return None;
            }
            page = self.cur_val;
            page_toks = self.pdf_text();
            id = DestId::Num(page);
        } else if self.scan_keyword("name") {
            id = DestId::Name(self.pdf_text());
        } else if self.scan_keyword("num") {
            if t == T::Goto && file.is_some() {
                self.pdf_error("ext1", "`goto' option cannot be used with both `file' and `num'");
                return None;
            }
            self.scan_int();
            if self.cur_val <= 0 {
                self.pdf_error("ext1", "num identifier must be positive");
                return None;
            }
            id = DestId::Num(self.cur_val);
        } else {
            self.pdf_error("ext1", "identifier type missing");
            return None;
        }
        let new_window = if self.scan_keyword("newwindow") {
            self.scan_optional_space();
            1
        } else if self.scan_keyword("nonewwindow") {
            self.scan_optional_space();
            2
        } else {
            0
        };
        if new_window > 0 && ((t != T::Goto && t != T::Page) || file.is_none()) {
            self.pdf_error("ext1", "`newwindow'/`nonewwindow' must be used with `goto' and `file' option");
            return None;
        }
        let mut shown = Vec::new();
        if let Some(f) = &file {
            shown.push((b" file".to_vec(), false));
            shown.push((f.clone(), true));
        }
        let kind = match t {
            T::Page => " page",
            T::Goto => " goto",
            _ => " thread",
        };
        match &id {
            _ if t == T::Page => {
                shown.push((format!("{kind}{page}").into_bytes(), false));
                shown.push((page_toks.clone(), true));
            }
            DestId::Name(s) => {
                shown.push((format!("{kind} name").into_bytes(), false));
                shown.push((s.clone(), true));
            }
            DestId::Num(n) => shown.push((format!("{kind} num{n}").into_bytes(), false)),
        }
        // write_action
        let mut o: Vec<u8> = b"<< ".to_vec();
        if let Some(f) = &file {
            o.extend_from_slice(b"/F ");
            o.extend_from_slice(&pdf_str(f));
            o.push(b' ');
            if new_window > 0 {
                o.extend_from_slice(if new_window == 1 { b"/NewWindow true " } else { b"/NewWindow false " });
            }
        }
        match t {
            T::Page => {
                if file.is_none() {
                    let n = self.pdf.page_obj(page);
                    o.extend_from_slice(format!("/S /GoTo /D [{n} 0 R").as_bytes());
                } else {
                    o.extend_from_slice(format!("/S /GoToR /D [{}", page - 1).as_bytes());
                }
                o.push(b' ');
                o.extend_from_slice(&page_toks);
                o.push(b']');
            }
            T::Goto => {
                let named = matches!(id, DestId::Name(_));
                if file.is_none() {
                    o.extend_from_slice(b"/S /GoTo ");
                } else {
                    o.extend_from_slice(b"/S /GoToR ");
                }
                match &id {
                    DestId::Name(s) => {
                        if file.is_none() {
                            self.pdf.dest_obj(id.clone());
                        }
                        o.extend_from_slice(b"/D ");
                        o.extend_from_slice(&pdf_str(s));
                    }
                    DestId::Num(_) => {
                        let d = self.pdf.dest_obj(id.clone());
                        o.extend_from_slice(format!("/D {d} 0 R").as_bytes());
                    }
                }
                let _ = named;
            }
            T::Thread => {
                o.extend_from_slice(b"/S /Thread ");
                match &id {
                    DestId::Name(s) => {
                        o.extend_from_slice(b"/D ");
                        o.extend_from_slice(&pdf_str(s));
                    }
                    DestId::Num(n) => {
                        if file.is_none() {
                            let d = self.thread_obj(id.clone());
                            o.extend_from_slice(format!("/D {d} 0 R").as_bytes());
                        } else {
                            o.extend_from_slice(format!("/D {n}").as_bytes());
                        }
                    }
                }
            }
            T::User => {}
        }
        o.extend_from_slice(b" >>");
        Some((o, shown))
    }

    fn thread_obj(&mut self, id: DestId) -> i32 {
        if let Some(&n) = self.pdf.threads.get(&id) {
            return n;
        }
        let n = self.pdf.new_objnum();
        self.pdf.threads.insert(id, n);
        n
    }

    /// The pdfTeX cases of `do_extension`.
    pub fn do_pdf_extension(&mut self, c: u32) {
        match c {
            PDF_LITERAL_CODE => {
                if !self.check_pdfoutput("\\pdfliteral", true) {
                    return;
                }
                let late = self.scan_keyword("shipout");
                let mode = if self.scan_keyword("direct") {
                    DIRECT_ALWAYS
                } else if self.scan_keyword("page") {
                    DIRECT_PAGE
                } else {
                    SET_ORIGIN
                };
                let data = if late { PdfData::Toks(self.pdf_toks(true)) } else { PdfData::Str(self.pdf_text()) };
                self.append_whatsit(Whatsit::PdfLiteral { mode, late, data });
            }
            PDF_COLORSTACK_CODE => {
                if !self.check_pdfoutput("\\pdfcolorstack", true) {
                    return;
                }
                self.scan_int();
                if self.cur_val >= self.pdf.color_stacks.len() as i32 {
                    self.print_err("Unknown color stack number ");
                    self.print_int(self.cur_val as i64);
                    self.help(&["Allocate and initialize a color stack with \\pdfcolorstackinit.", "I'll use default color stack 0 here.", "Proceed, with fingers crossed."]);
                    self.error();
                    self.cur_val = 0;
                }
                if self.cur_val < 0 {
                    self.print_err("Invalid negative color stack number");
                    self.help(&["I'll use default color stack 0 here.", "Proceed, with fingers crossed."]);
                    self.error();
                    self.cur_val = 0;
                }
                let stack = self.cur_val;
                let cmd = if self.scan_keyword("set") {
                    COLORSTACK_SET
                } else if self.scan_keyword("push") {
                    COLORSTACK_PUSH
                } else if self.scan_keyword("pop") {
                    COLORSTACK_POP
                } else if self.scan_keyword("current") {
                    COLORSTACK_CURRENT
                } else {
                    self.print_err("Color stack action is missing");
                    self.help(&["The expected actions for \\pdfcolorstack:", "    set, push, pop, current", "I'll ignore the color stack command."]);
                    self.error();
                    return;
                };
                let data = if cmd <= COLORSTACK_PUSH { Some(PdfData::Str(self.pdf_text())) } else { None };
                self.append_whatsit(Whatsit::PdfColorStack { stack, cmd, data });
            }
            PDF_SETMATRIX_CODE => {
                if !self.check_pdfoutput("\\pdfsetmatrix", true) {
                    return;
                }
                let d = self.pdf_text();
                self.append_whatsit(Whatsit::PdfSetMatrix { data: PdfData::Str(d) });
            }
            PDF_SAVE_CODE => {
                if self.check_pdfoutput("\\pdfsave", true) {
                    self.append_whatsit(Whatsit::PdfSave);
                }
            }
            PDF_RESTORE_CODE => {
                if self.check_pdfoutput("\\pdfrestore", true) {
                    self.append_whatsit(Whatsit::PdfRestore);
                }
            }
            PDF_OBJ_CODE => {
                if !self.check_pdfoutput("\\pdfobj", true) {
                    return;
                }
                if self.scan_keyword("reserveobjnum") {
                    self.scan_optional_space();
                    let k = self.pdf.new_objnum();
                    self.pdf.objs.insert(k, PdfObj::Reserved);
                    self.pdf.last_obj = k;
                } else {
                    let mut k = -1;
                    if self.scan_keyword("useobjnum") {
                        self.scan_int();
                        k = self.cur_val;
                        if k <= 0 || k > self.pdf.obj_count || !matches!(self.pdf.objs.get(&k), Some(PdfObj::Reserved)) {
                            self.pdf_warning("\\pdfobj", "invalid object number being ignored", true, true);
                            self.pdf.retval = -1;
                            k = -1;
                        }
                    }
                    if k < 0 {
                        k = self.pdf.new_objnum();
                    }
                    let mut stream = false;
                    let mut attr = None;
                    if self.scan_keyword("stream") {
                        stream = true;
                        if self.scan_keyword("attr") {
                            attr = Some(self.pdf_text());
                        }
                    }
                    let file = self.scan_keyword("file");
                    let data = self.pdf_text();
                    self.pdf.objs.insert(k, PdfObj::Raw { stream, attr, file, data });
                    self.pdf.last_obj = k;
                }
            }
            PDF_REFOBJ_CODE => {
                if !self.check_pdfoutput("\\pdfrefobj", true) {
                    return;
                }
                self.scan_int();
                if !matches!(self.pdf.objs.get(&self.cur_val), Some(PdfObj::Raw { .. } | PdfObj::Reserved)) {
                    self.pdf_error("ext1", "cannot find referenced object");
                    return;
                }
                self.append_whatsit(Whatsit::PdfRefObj { n: self.cur_val });
            }
            PDF_XFORM_CODE => {
                if !self.check_pdfoutput("\\pdfxform", true) {
                    return;
                }
                let attr = if self.scan_keyword("attr") { Some(self.pdf_text()) } else { None };
                let resources = if self.scan_keyword("resources") { Some(self.pdf_text()) } else { None };
                self.scan_register_num();
                let Some(b) = self.eq.boxes[self.cur_val as usize].take() else {
                    self.pdf_error("ext1", "\\pdfxform cannot be used with a void box");
                    return;
                };
                let (width, height, depth) = match &*b {
                    Node::HList(x) | Node::VList(x) => (x.width, x.height, x.depth),
                    _ => (0, 0, 0),
                };
                let k = self.pdf.new_objnum();
                self.pdf.objs.insert(k, PdfObj::XForm { b, attr, resources, width, height, depth });
                self.pdf.xform_count += 1;
                self.pdf.xobj_names.insert(k, self.pdf.xform_count);
                self.pdf.last_xform = k;
            }
            PDF_REFXFORM_CODE => {
                if !self.check_pdfoutput("\\pdfrefxform", true) {
                    return;
                }
                self.scan_int();
                let Some(PdfObj::XForm { width, height, depth, .. }) = self.pdf.objs.get(&self.cur_val) else {
                    self.pdf_error("ext1", "cannot find referenced object");
                    return;
                };
                let (width, height, depth) = (*width, *height, *depth);
                self.append_whatsit(Whatsit::PdfRefXForm { n: self.cur_val, width, height, depth });
            }
            PDF_XIMAGE_CODE => {
                if !self.check_pdfoutput("\\pdfximage", true) {
                    return;
                }
                self.scan_image();
            }
            PDF_REFXIMAGE_CODE => {
                if !self.check_pdfoutput("\\pdfrefximage", true) {
                    return;
                }
                self.scan_int();
                let Some(PdfObj::XImage(im)) = self.pdf.objs.get(&self.cur_val) else {
                    self.pdf_error("ext1", "cannot find referenced object");
                    return;
                };
                let (width, height, depth) = (im.width, im.height, im.depth);
                self.append_whatsit(Whatsit::PdfRefXImage { n: self.cur_val, width, height, depth });
            }
            PDF_ANNOT_CODE => {
                if !self.check_pdfoutput("\\pdfannot", true) {
                    return;
                }
                if self.scan_keyword("reserveobjnum") {
                    let k = self.pdf.new_objnum();
                    self.pdf.objs.insert(k, PdfObj::Reserved);
                    self.pdf.last_annot = k;
                    self.scan_optional_space();
                } else {
                    let k = if self.scan_keyword("useobjnum") {
                        self.scan_int();
                        let k = self.cur_val;
                        if k <= 0 || k > self.pdf.obj_count || !matches!(self.pdf.objs.get(&k), Some(PdfObj::Reserved)) {
                            self.pdf_error("ext1", "invalid object number");
                            return;
                        }
                        self.pdf.objs.remove(&k);
                        k
                    } else {
                        self.pdf.new_objnum()
                    };
                    let (width, height, depth) = self.scan_alt_rule();
                    let data = self.pdf_text();
                    self.append_whatsit(Whatsit::PdfAnnot { n: k, width, height, depth, data: PdfData::Str(data) });
                    self.pdf.last_annot = k;
                }
            }
            PDF_START_LINK_CODE => {
                if !self.check_pdfoutput("\\pdfstartlink", true) {
                    return;
                }
                if self.mode().abs() == VMODE {
                    self.pdf_error("ext1", "\\pdfstartlink cannot be used in vertical mode");
                    return;
                }
                let k = self.pdf.new_objnum();
                let (width, height, depth) = self.scan_alt_rule();
                let attr = if self.scan_keyword("attr") { Some(PdfData::Str(self.pdf_text())) } else { None };
                        let user = self.scan_keyword("user");
                let (action, shown) = if user {
                    let u = self.pdf_text();
                    let shown = vec![(b" user".to_vec(), false), (u.clone(), true)];
                    (u, shown)
                } else {
                    let Some(a) = self.scan_action() else { return };
                    a
                };
                self.append_whatsit(Whatsit::PdfStartLink { n: k, width, height, depth, attr, action: PdfData::Str(action), user, shown });
                self.pdf.last_link = k;
            }
            PDF_END_LINK_CODE => {
                if !self.check_pdfoutput("\\pdfendlink", true) {
                    return;
                }
                if self.mode().abs() == VMODE {
                    self.pdf_error("ext1", "\\pdfendlink cannot be used in vertical mode");
                    return;
                }
                self.append_whatsit(Whatsit::PdfEndLink);
            }
            PDF_OUTLINE_CODE => {
                if !self.check_pdfoutput("\\pdfoutline", true) {
                    return;
                }
                self.do_outline();
            }
            PDF_DEST_CODE => {
                if !self.check_pdfoutput("\\pdfdest", true) {
                    return;
                }
                self.do_dest();
            }
            PDF_THREAD_CODE | PDF_START_THREAD_CODE => {
                if !self.check_pdfoutput(if c == PDF_THREAD_CODE { "\\pdfthread" } else { "\\pdfstartthread" }, true) {
                    return;
                }
                let (width, height, depth) = self.scan_alt_rule();
                let attr = if self.scan_keyword("attr") { Some(PdfData::Str(self.pdf_text())) } else { None };
                let id = if self.scan_keyword("num") {
                    self.scan_int();
                    if self.cur_val <= 0 {
                        self.pdf_error("ext1", "num identifier must be positive");
                        return;
                    }
                    DestId::Num(self.cur_val)
                } else if self.scan_keyword("name") {
                    DestId::Name(self.pdf_text())
                } else {
                    self.pdf_error("ext1", "identifier type missing");
                    return;
                };
                self.append_whatsit(Whatsit::PdfThread { start: c == PDF_START_THREAD_CODE, width, height, depth, attr, id });
            }
            PDF_END_THREAD_CODE => {
                if self.check_pdfoutput("\\pdfendthread", true) {
                    self.append_whatsit(Whatsit::PdfEndThread);
                }
            }
            PDF_SAVE_POS_CODE => self.append_whatsit(Whatsit::PdfSavePos),
            PDF_SNAP_REF_POINT_CODE => {
                if self.check_pdfoutput("\\pdfsnaprefpoint", true) {
                    self.append_whatsit(Whatsit::PdfSnapRefPoint);
                }
            }
            PDF_SNAPY_CODE => {
                if !self.check_pdfoutput("\\pdfsnapy", true) {
                    return;
                }
                self.scan_glue(GLUE_VAL);
                let g = self.cur_glue;
                if g.width < 0 {
                    self.pdf_error("ext1", "negative snap glue");
                    return;
                }
                self.append_whatsit(Whatsit::PdfSnapY { comp: false, glue: g, ratio: 0 });
            }
            PDF_SNAPY_COMP_CODE => {
                if !self.check_pdfoutput("\\pdfsnapycomp", true) {
                    return;
                }
                self.scan_int();
                let r = self.cur_val.clamp(0, 1000);
                self.append_whatsit(Whatsit::PdfSnapY { comp: true, glue: Glue::ZERO, ratio: r });
            }
            PDF_INFO_CODE => {
                let ok = self.check_pdfoutput("\\pdfinfo", false);
                let t = self.pdf_text();
                if ok {
                    self.pdf.info.extend_from_slice(&t);
                }
            }
            PDF_CATALOG_CODE => {
                let ok = self.check_pdfoutput("\\pdfcatalog", false);
                let t = self.pdf_text();
                if ok {
                    self.pdf.catalog.extend_from_slice(&t);
                }
                if self.scan_keyword("openaction") {
                    if self.pdf.catalog_openaction != 0 {
                        self.pdf_error("ext1", "duplicate of openaction");
                    } else if let Some((a, _)) = self.scan_action() {
                        let n = self.pdf.new_objnum();
                        self.pdf.objs.insert(n, PdfObj::Body(a));
                        if ok {
                            self.pdf.catalog_openaction = n;
                        }
                    }
                }
            }
            PDF_NAMES_CODE => {
                if self.check_pdfoutput("\\pdfnames", true) {
                    let t = self.pdf_text();
                    self.pdf.names.extend_from_slice(&t);
                }
            }
            PDF_TRAILER_CODE => {
                let ok = self.check_pdfoutput("\\pdftrailer", false);
                let t = self.pdf_text();
                if ok {
                    self.pdf.trailer.extend_from_slice(&t);
                }
            }
            PDF_TRAILER_ID_CODE => {
                let ok = self.check_pdfoutput("\\pdftrailerid", false);
                let t = self.pdf_text();
                if ok {
                    self.pdf.trailer_id.extend_from_slice(&t);
                }
            }
            PDF_FONT_ATTR_CODE => {
                if !self.check_pdfoutput("\\pdffontattr", true) {
                    return;
                }
                self.scan_font_ident();
                let k = self.cur_val as usize;
                if k == 0 {
                    self.pdf_error("font", "invalid font identifier");
                    return;
                }
                let t = self.pdf_text();
                self.pdf.font_attr.insert(k, t);
            }
            PDF_INCLUDE_CHARS_CODE => {
                if !self.check_pdfoutput("\\pdfincludechars", true) {
                    return;
                }
                self.scan_font_ident();
                if self.cur_val == 0 {
                    self.pdf_error("font", "invalid font identifier");
                    return;
                }
                self.pdf_text();
            }
            PDF_MAP_FILE_CODE => {
                if !self.check_pdfoutput("\\pdfmapfile", true) {
                    return;
                }
                let t = self.pdf_text();
                self.pdf.map_files.push(t);
            }
            PDF_MAP_LINE_CODE => {
                if !self.check_pdfoutput("\\pdfmapline", true) {
                    return;
                }
                let t = self.pdf_text();
                self.pdf.map_lines.push(t);
            }
            PDF_GLYPH_TO_UNICODE_CODE => {
                let a = self.pdf_text();
                let b = self.pdf_text();
                match crate::tounicode::def_value(&a, &b) {
                    Ok(v) => {
                        self.pdf.glyph_to_unicode.insert(a, v);
                    }
                    Err(m) => {
                        // pdfTeX's `pdftex_warn`, with no file open.
                        self.print_ln();
                        self.print_ln();
                        self.pdftex_warn(&m);
                    }
                }
            }
            PDF_NOBUILTIN_TOUNICODE_CODE => {
                if !self.check_pdfoutput("\\pdfnobuiltintounicode", true) {
                    return;
                }
                self.scan_font_ident();
                if self.cur_val == 0 {
                    self.pdf_error("font", "invalid font identifier");
                }
                self.pdf.nobuiltin_tounicode.insert(self.cur_val as usize);
            }
            PDF_INTERWORD_SPACE_ON_CODE | PDF_INTERWORD_SPACE_OFF_CODE | PDF_FAKE_SPACE_CODE | PDF_RUNNING_LINK_OFF_CODE | PDF_RUNNING_LINK_ON_CODE => {
                let name = match c {
                    PDF_INTERWORD_SPACE_ON_CODE => "\\pdfinterwordspaceon",
                    PDF_INTERWORD_SPACE_OFF_CODE => "\\pdfinterwordspaceoff",
                    PDF_FAKE_SPACE_CODE => "\\pdffakespace",
                    PDF_RUNNING_LINK_OFF_CODE => "\\pdfrunninglinkoff",
                    _ => "\\pdfrunninglinkon",
                };
                if self.check_pdfoutput(name, true) {
                    self.append_whatsit(Whatsit::PdfSimple { code: c });
                }
            }
            PDF_SPACE_FONT_CODE => {
                if self.check_pdfoutput("\\pdfspacefont", true) {
                    self.pdf_text();
                }
            }
            PDF_FONT_EXPAND_CODE => {
                self.read_expand_font();
            }
            RESET_TIMER_CODE => self.start_time = std::time::Instant::now(),
            SET_RANDOM_SEED_CODE => {
                self.scan_int();
                self.random_seed = self.cur_val.wrapping_abs();
                self.randoms.init(self.random_seed);
            }
            _ => {}
        }
    }

    fn do_outline(&mut self) {
        let attr = if self.scan_keyword("attr") { Some(self.pdf_text()) } else { None };
        let Some((action, _)) = self.scan_action() else { return };
        let count = if self.scan_keyword("count") {
            self.scan_int();
            self.cur_val
        } else {
            0
        };
        let title = self.pdf_text();
        let j = self.pdf.new_objnum();
        self.pdf.objs.insert(j, PdfObj::Body(action));
        let k = self.pdf.new_objnum();
        let t = self.pdf.new_objnum();
        self.pdf.objs.insert(t, PdfObj::Body(pdf_str(&title)));
        let parent = self.pdf.parent_outline;
        self.pdf.objs.insert(k, PdfObj::Outline(Box::new(Outline { action: j, title: t, count, attr, parent, ..Outline::default() })));
        let st = &mut self.pdf;
        if st.first_outline == 0 {
            st.first_outline = k;
        }
        if st.last_outline == 0 {
            if st.parent_outline != 0 {
                let p = st.parent_outline;
                st.outline(p).first = k;
            }
        } else {
            let l = st.last_outline;
            st.outline(l).next = k;
            st.outline(k).prev = l;
        }
        st.last_outline = k;
        if count != 0 {
            st.parent_outline = k;
            st.last_outline = 0;
        } else if st.parent_outline != 0 && st.outline_list_count(k) == st.outline(st.parent_outline).count.unsigned_abs() {
            let mut j = st.last_outline;
            loop {
                let p = st.parent_outline;
                st.outline(p).last = j;
                j = p;
                st.parent_outline = st.outline(p).parent;
                if st.parent_outline == 0 || st.outline_list_count(j) < st.outline(st.parent_outline).count.unsigned_abs() {
                    break;
                }
            }
            st.last_outline = if st.parent_outline == 0 { st.first_outline } else { st.outline(st.parent_outline).first };
            loop {
                let l = st.last_outline;
                let n = st.outline(l).next;
                if n == 0 {
                    break;
                }
                st.last_outline = n;
            }
        }
    }

    fn do_dest(&mut self) {
        let mut is_struct = false;
        if self.scan_keyword("struct") {
            self.scan_int();
            if self.cur_val <= 0 {
                self.pdf_error("ext1", "struct identifier must be positive");
                return;
            }
            is_struct = true;
        }
        let id = if self.scan_keyword("num") {
            self.scan_int();
            if self.cur_val <= 0 {
                self.pdf_error("ext1", "num identifier must be positive");
                return;
            }
            DestId::Num(self.cur_val)
        } else if self.scan_keyword("name") {
            DestId::Name(self.pdf_text())
        } else {
            self.pdf_error("ext1", "identifier type missing");
            return;
        };
        let mut zoom = None;
        let kind = if self.scan_keyword("xyz") {
            if self.scan_keyword("zoom") {
                self.scan_int();
                zoom = Some(self.cur_val);
            }
            PDF_DEST_XYZ
        } else if self.scan_keyword("fitbh") {
            PDF_DEST_FITBH
        } else if self.scan_keyword("fitbv") {
            PDF_DEST_FITBV
        } else if self.scan_keyword("fitb") {
            PDF_DEST_FITB
        } else if self.scan_keyword("fith") {
            PDF_DEST_FITH
        } else if self.scan_keyword("fitv") {
            PDF_DEST_FITV
        } else if self.scan_keyword("fitr") {
            PDF_DEST_FITR
        } else if self.scan_keyword("fit") {
            PDF_DEST_FIT
        } else {
            self.pdf_error("ext1", "destination type missing");
            return;
        };
        self.scan_optional_space();
        let (width, height, depth) = if kind == PDF_DEST_FITR { self.scan_alt_rule() } else { (0, 0, 0) };
        if is_struct {
            return;
        }
        let existed = self.pdf.dests.contains_key(&id);
        let n = self.pdf.dest_obj(id.clone());
        // Only a destination already shipped out counts as a duplicate here;
        // others are caught when shipped (pdfTeX's `do_dest`).
        if existed && self.pdf.dests_placed.contains(&n) {
            self.warn_dest_dup(&id);
            return;
        }
        self.append_whatsit(Whatsit::PdfDest { n, id, kind, zoom, width, height, depth });
    }

    fn scan_image(&mut self) {
        let (w, h, d) = self.scan_alt_rule();
        let attr = if self.scan_keyword("attr") { Some(self.pdf_text()) } else { None };
        let mut page = 1;
        if self.scan_keyword("named") {
            self.pdf_text();
        } else if self.scan_keyword("page") {
            self.scan_int();
            page = self.cur_val;
        }
        if self.scan_keyword("colorspace") {
            self.scan_int();
        }
        let mut pdf_box = "cropbox";
        for b in ["mediabox", "cropbox", "bleedbox", "trimbox", "artbox"] {
            if self.scan_keyword(b) {
                pdf_box = b;
                break;
            }
        }
        if pdf_box == "cropbox" {
            // \pdfpagebox: 1 media, 2 crop, 3 bleed, 4 trim, 5 art.
            pdf_box = match self.eq.int[int::PDF_PAGEBOX] {
                1 => "mediabox",
                3 => "bleedbox",
                4 => "trimbox",
                5 => "artbox",
                _ => "cropbox",
            };
        }
        let name = self.pdf_text();
        let n = String::from_utf8_lossy(&name).into_owned();
        let Some(path) = self.finder.find(&n, "", "tex/") else {
            self.pdf_error("ext1", &format!("cannot find image file '{n}'"));
            return;
        };
        let res = self.eq.int[int::PDF_IMAGE_RESOLUTION];
        let shown = self.finder.shown_name(&path);
        let mut warnings = Vec::new();
        let max_minor = if self.eq.int[int::PDF_INCLUSION_ERRORLEVEL] < 0 { -1 } else { self.eq.int[int::PDF_MINOR_VERSION] };
        let read = crate::image::Image::read(&path, page, pdf_box, max_minor, attr, w, h, d, res, &mut |m| warnings.push(m));
        for m in warnings {
            // pdfTeX's `pdftex_warn` starts with two line ends.
            self.print_ln();
            self.print_ln();
            self.print("pdfTeX warning: ");
            self.print(self.invocation_name);
            self.print(" (file ");
            self.print(&shown);
            self.print("): ");
            self.print(&m);
            self.print_ln();
        }
        match read {
            Ok(mut im) => {
                im.name = shown;
                let k = self.pdf.new_objnum();
                self.pdf.last_ximage_pages = im.pages;
                self.pdf.last_ximage_colordepth = im.colordepth;
                self.pdf.objs.insert(k, PdfObj::XImage(Box::new(im)));
                self.pdf.ximage_count += 1;
                self.pdf.xobj_names.insert(k, self.pdf.ximage_count);
                self.pdf.last_ximage = k;
            }
            Err(e) => self.pdf_error("ext1", &e),
        }
    }

    // ------------------------------------------------------------------
    // Shipping

    /// Expands a late token list the way \write does (§1371).
    pub fn expand_late_toks(&mut self, toks: &TokList) -> Vec<u8> {
        let q = self.expand_write_toks(toks);
        self.tokens_to_string(&q)
    }

    /// Resolves the pdfTeX whatsits of a page being shipped, in shipping
    /// order: late literals and specials are expanded, colour stack
    /// commands become literals, and \pdfsavepos records its position.
    /// Returns the literals that start the page (colour stacks).
    pub fn pdf_ship_prepare(&mut self) -> Vec<(u8, Vec<u8>)> {
        let mut start = Vec::new();
        for cs in &self.pdf.color_stacks {
            if cs.page_start && !cs.page_current.is_empty() && cs.page_current != COLOR_DEFAULT {
                start.push((cs.mode, cs.page_current.clone()));
            }
        }
        start
    }

    /// Handles one pdfTeX whatsit at shipping time; `pos` is its (h, v)
    /// position in sp from the page's top-left corner.
    /// pdfTeX's `warn_dest_dup`.
    fn warn_dest_dup(&mut self, id: &DestId) {
        if self.eq.int[int::PDF_SUPPRESS_WARNING_DUP_DEST] > 0 {
            return;
        }
        self.pdf_warning("ext4", "destination with the same identifier (", true, false);
        match id {
            DestId::Name(s) => {
                self.print("name{");
                self.print_bytes(s);
                self.print("}");
            }
            DestId::Num(k) => {
                self.print("num");
                self.print_int(*k as i64);
            }
        }
        self.print(") has been already used, duplicate ignored");
        self.print_ln();
        self.show_context();
    }

    pub fn pdf_ship_whatsit(&mut self, w: &mut Whatsit, pos: (Scaled, Scaled)) {
        match w {
            Whatsit::PdfDest { n, .. } => {
                if !self.pdf.dests_placed.insert(*n) {
                    let n = *n;
                    if let Some(id) = self.pdf.dests.iter().find(|(_, v)| **v == n).map(|(k, _)| k.clone()) {
                        self.warn_dest_dup(&id);
                    }
                    *w = Whatsit::PdfSimple { code: 0 };
                }
            }
            Whatsit::PdfLiteral { late: true, data, .. } => {
                if let PdfData::Toks(t) = data {
                    let t = t.clone();
                    *data = PdfData::Str(self.expand_late_toks(&t));
                }
            }
            Whatsit::PdfColorStack { stack, cmd, data } => {
                let si = *stack as usize;
                if si >= self.pdf.color_stacks.len() {
                    self.print_nl("");
                    self.print("Color stack ");
                    self.print_int(*stack as i64);
                    self.print(" is not initialized for use!");
                    self.print_nl("");
                    *w = Whatsit::PdfSimple { code: 0 };
                    return;
                }
                let d = data.as_ref().map(|d| d.bytes().to_vec()).unwrap_or_default();
                let form = self.pdf.form_mode;
                let cs = &mut self.pdf.color_stacks[si];
                let mode = cs.mode;
                let (current, stack) = if form { (&mut cs.form_current, &mut cs.form_stack) } else { (&mut cs.page_current, &mut cs.page_stack) };
                let out = match *cmd {
                    COLORSTACK_SET => {
                        *current = d.clone();
                        d
                    }
                    COLORSTACK_PUSH => {
                        let old = std::mem::replace(current, d.clone());
                        stack.push(old);
                        d
                    }
                    COLORSTACK_POP => match stack.pop() {
                        Some(v) => {
                            *current = v.clone();
                            v
                        }
                        None => {
                            eprintln!("pdfTeX warning: pop empty color {} stack {si}", if form { "form" } else { "page" });
                            Vec::new()
                        }
                    },
                    _ => current.clone(),
                };
                *w = if out.is_empty() { Whatsit::PdfSimple { code: 0 } } else { Whatsit::PdfLiteral { mode, late: false, data: PdfData::Str(out) } };
            }
            Whatsit::PdfRefXForm { n, .. } => {
                if self.pdf.forms_shipped.insert(*n) {
                    self.pdf.forms_pending.push(*n);
                }
            }
            Whatsit::PdfRefXImage { n, .. } => {
                if self.pdf.images_written.insert(*n) {
                    if let Some(PdfObj::XImage(im)) = self.pdf.objs.get(n) {
                        let group = matches!(im.data, crate::image::ImageData::Pdf { group: true, .. });
                        self.pdf.image_notes.push((im.name.clone(), group));
                    }
                }
            }
            Whatsit::PdfSavePos => {
                let (h, v) = pos;
                self.pdf.last_x_pos = h;
                self.pdf.last_y_pos = v;
            }
            // utils.c's `checkpdfsave` and `checkpdfrestore`: a restore should be
            // where its save was. (pos is in PDF coordinates; the differences
            // are TeX's, which go down.)
            Whatsit::PdfSave => self.pdf.pos_stack.push(pos),
            Whatsit::PdfRestore => match self.pdf.pos_stack.pop() {
                None => self.pdftex_warn("\\pdfrestore: missing \\pdfsave"),
                Some((h0, v0)) => {
                    let (dh, dv) = (pos.0 - h0, v0 - pos.1);
                    if dh != 0 || dv != 0 {
                        self.pdftex_warn(&format!("Misplaced \\pdfrestore by ({}sp, {}sp)", dh as u32, dv as u32));
                    }
                }
            },
            _ => {}
        }
    }

    /// pdfTeX's `pdf_init_font`-free version of \pdfcolorstackinit.
    pub fn new_color_stack(&mut self, page: bool, mode: u8, init: Vec<u8>) -> i32 {
        if self.pdf.color_stacks.len() >= 32768 {
            return -1;
        }
        self.pdf.color_stacks.push(ColorStack::new(mode, page, init));
        self.pdf.color_stacks.len() as i32 - 1
    }

    /// The page height used for \pdflastypos.
    pub fn cur_page_height(&self) -> Scaled {
        let h = self.eq.dimen[dimen::PDF_PAGE_HEIGHT];
        if h > 0 {
            h
        } else {
            crate::pdf::A4_H
        }
    }
}

#[cfg(test)]
mod tests {
    use super::pdf_str;

    #[test]
    fn pdf_str_keeps_escapes_as_pdftex_does() {
        // hyperref escapes bookmark titles itself, so they must pass through untouched.
        assert_eq!(pdf_str(br"\376\377\000C\000a\000f\000\351"), br"(\376\377\000C\000a\000f\000\351)".to_vec());
        assert_eq!(pdf_str(br"a\(b"), br"(a\(b)".to_vec());
        assert_eq!(pdf_str(b"(hello)"), b"(hello)".to_vec());
        assert_eq!(pdf_str(b"<FEFF0041>"), b"<FEFF0041>".to_vec());
        assert_eq!(pdf_str(b""), b"()".to_vec());
    }
}
