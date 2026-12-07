//! ToUnicode CMaps for Type 1 fonts, as pdfTeX writes them (`tounicode.c`)
//! when `\pdfgentounicode` is positive: each code maps to the Unicode text
//! of its glyph name, looked up in the `\pdfglyphtounicode` table (which
//! LaTeX fills from glyphtounicode.tex) or read from `uniXXXX`/`uXXXX` names.
//! PDF viewers use it to copy and search text.

use std::collections::HashMap;

/// What a glyph name maps to.
#[derive(Clone, Debug, PartialEq)]
enum Uni {
    Undef,
    /// One code point.
    Code(u32),
    /// UTF-16BE hex digits (from a table entry with spaces, or several components).
    Seq(String),
}

/// pdfTeX's `deftounicode` check: the value \pdfglyphtounicode stores for
/// `glyph`, or `None` (with pdfTeX's warning text) if either is invalid.
pub fn def_value(glyph: &[u8], uni: &[u8]) -> Result<Vec<u8>, String> {
    let t = uni.trim_ascii();
    let valid = !t.is_empty() && t.iter().all(|&c| c == b' ' || c.is_ascii_digit() || (b'A'..=b'F').contains(&c));
    if !valid || glyph.is_empty() || glyph == b".notdef" {
        return Err(format!("ToUnicode: invalid parameter(s): `{}' => `{}'", String::from_utf8_lossy(glyph), String::from_utf8_lossy(t)));
    }
    Ok(t.to_vec())
}

fn table_value(v: &[u8]) -> Uni {
    if v.contains(&b' ') {
        return Uni::Seq(v.iter().filter(|&&c| c != b' ').map(|&c| c as char).collect());
    }
    match u32::from_str_radix(std::str::from_utf8(v).unwrap_or(""), 16) {
        Ok(c) if c <= 0x10FFFF => Uni::Code(c),
        _ => Uni::Undef,
    }
}

fn utf16be(code: u32) -> String {
    if code <= 0xFFFF {
        format!("{code:04X}")
    } else {
        let v = code - 0x10000;
        format!("{:04X}{:04X}", v / 0x400 + 0xD800, v % 0x400 + 0xDC00)
    }
}

/// pdfTeX's `check_unicode_value`: `s` as one code point (4 to 6 hex digits)
/// or, with `multiple`, as groups of 4 (returning the last).
fn check_unicode_value(s: &str, multiple: bool) -> Option<u32> {
    let l = s.len();
    if l == 0 || (multiple && !l.is_multiple_of(4)) || (!multiple && !(4..=6).contains(&l)) {
        return None;
    }
    if !s.bytes().all(|c| c.is_ascii_digit() || (b'A'..=b'F').contains(&c)) {
        return None;
    }
    if multiple {
        let mut code = 0;
        for g in s.as_bytes().chunks(4) {
            code = u32::from_str_radix(std::str::from_utf8(g).ok()?, 16).ok()?;
            if !(code <= 0xD7FF || (0xE000..=0xFFFF).contains(&code)) {
                return None;
            }
        }
        Some(code)
    } else {
        let code = u32::from_str_radix(s, 16).ok()?;
        (code <= 0xD7FF || (0xE000..=0x10FFFF).contains(&code)).then_some(code)
    }
}

/// pdfTeX's `set_glyph_unicode`.
fn glyph_unicode(s: &str, tfm: &str, table: &HashMap<Vec<u8>, Vec<u8>>) -> Uni {
    if s.is_empty() || s == ".notdef" {
        return Uni::Undef;
    }
    // Everything after the first dot is a variant suffix.
    let s = s.split('.').next().unwrap_or("");
    if s.is_empty() {
        return Uni::Undef;
    }
    // A ligature of components joined by `_`.
    if s.contains('_') {
        let mut seq = String::new();
        for part in s.split('_') {
            match glyph_unicode(part, tfm, table) {
                Uni::Undef => {}
                Uni::Seq(q) => seq.push_str(&q),
                Uni::Code(c) => seq.push_str(&utf16be(c)),
            }
        }
        return Uni::Seq(seq);
    }
    if let Some(v) = table.get(format!("tfm:{tfm}/{s}").as_bytes()).or_else(|| table.get(s.as_bytes())) {
        return table_value(v);
    }
    if let Some(p) = s.strip_prefix("uni") {
        return match check_unicode_value(p, true) {
            Some(c) if p.len() == 4 => Uni::Code(c),
            Some(_) => Uni::Seq(p.to_string()),
            None => Uni::Undef,
        };
    }
    if let Some(p) = s.strip_prefix('u') {
        if let Some(c) = check_unicode_value(p, false) {
            return Uni::Code(c);
        }
    }
    Uni::Undef
}

/// The ToUnicode CMap stream for a font whose codes name the glyphs in
/// `names` (256 entries), as pdfTeX's `write_tounicode` writes it. `enc` is
/// the encoding file's name, or `None` for the font's built-in encoding.
pub fn cmap(names: &[Option<Vec<u8>>], tfm: &str, enc: Option<&str>, table: &HashMap<Vec<u8>, Vec<u8>>) -> String {
    let name = match enc {
        Some(e) => format!("{tfm}-{}", e.strip_suffix(".enc").unwrap_or(e)),
        None => format!("{tfm}-builtin"),
    };
    let mut out = format!(
        "%!PS-Adobe-3.0 Resource-CMap\n%%DocumentNeededResources: ProcSet (CIDInit)\n%%IncludeResource: ProcSet (CIDInit)\n\
         %%BeginResource: CMap (TeX-{name}-0)\n%%Title: (TeX-{name}-0 TeX {name} 0)\n%%Version: 1.000\n%%EndComments\n\
         /CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo\n<< /Registry (TeX)\n/Ordering ({name})\n\
         /Supplement 0\n>> def\n/CMapName /TeX-{name}-0 def\n/CMapType 2 def\n1 begincodespacerange\n<00> <FF>\nendcodespacerange\n"
    );
    let mut g: Vec<Uni> = (0..256)
        .map(|i| names.get(i).and_then(|n| n.as_deref()).map_or(Uni::Undef, |n| glyph_unicode(&String::from_utf8_lossy(n), tfm, table)))
        .collect();
    g.push(Uni::Undef);
    // The last byte of a range's first value must not pass 255.
    let last_byte_ok = |j: usize, i: usize, code: u32| {
        let s = utf16be(code);
        u32::from_str_radix(&s[s.len() - 2..], 16).unwrap_or(255) < 255 - (i - j) as u32
    };
    let mut size = [0usize; 257];
    let mut i = 0;
    while i < 256 {
        match g[i] {
            Uni::Seq(_) => {
                size[i] = 1;
                i += 1;
            }
            Uni::Undef => i += 1,
            Uni::Code(_) => {
                let j = i;
                while i < 256 {
                    let (Uni::Code(a), Uni::Code(b)) = (&g[i], &g[i + 1]) else { break };
                    if a + 1 != *b || !last_byte_ok(j, i, *a) {
                        break;
                    }
                    i += 1;
                }
                i += 1;
                size[j] = i - j;
            }
        }
    }
    let ranges: Vec<usize> = (0..256).filter(|&i| size[i] > 1).collect();
    let chars: Vec<usize> = {
        let mut v = Vec::new();
        let mut i = 0;
        while i < 256 {
            match size[i] {
                0 => i += 1,
                1 => {
                    v.push(i);
                    i += 1;
                }
                n => i += n,
            }
        }
        v
    };
    // At most 100 entries per block, as PDF readers expect.
    let mut blocks = ranges.chunks(100).peekable();
    if blocks.peek().is_none() {
        out.push_str("0 beginbfrange\nendbfrange\n");
    }
    for b in blocks {
        out.push_str(&format!("{} beginbfrange\n", b.len()));
        for &i in b {
            let Uni::Code(c) = g[i] else { continue };
            out.push_str(&format!("<{:02X}> <{:02X}> <{}>\n", i, i + size[i] - 1, utf16be(c)));
        }
        out.push_str("endbfrange\n");
    }
    let mut blocks = chars.chunks(100).peekable();
    if blocks.peek().is_none() {
        out.push_str("0 beginbfchar\nendbfchar\n");
    }
    for b in blocks {
        out.push_str(&format!("{} beginbfchar\n", b.len()));
        for &i in b {
            let v = match &g[i] {
                Uni::Seq(s) => s.clone(),
                Uni::Code(c) => utf16be(*c),
                Uni::Undef => continue,
            };
            out.push_str(&format!("<{i:02X}> <{v}>\n"));
        }
        out.push_str("endbfchar\n");
    }
    out.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n%%EndResource\n%%EOF\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> HashMap<Vec<u8>, Vec<u8>> {
        let mut t = HashMap::new();
        for (g, u) in [("A", "0041"), ("B", "0042"), ("C", "0043"), ("f", "0066"), ("i", "0069"), ("ff", "0066 0066"), ("tfm:cmr10/B", "0062")] {
            t.insert(g.as_bytes().to_vec(), u.as_bytes().to_vec());
        }
        t
    }

    #[test]
    fn glyph_names_resolve_like_pdftex() {
        let t = table();
        assert_eq!(glyph_unicode("A", "x", &t), Uni::Code(0x41));
        assert_eq!(glyph_unicode("A.sc", "x", &t), Uni::Code(0x41));
        assert_eq!(glyph_unicode("B", "cmr10", &t), Uni::Code(0x62));
        assert_eq!(glyph_unicode("ff", "x", &t), Uni::Seq("00660066".into()));
        assert_eq!(glyph_unicode("f_i", "x", &t), Uni::Seq("00660069".into()));
        assert_eq!(glyph_unicode("uni00E9", "x", &t), Uni::Code(0xE9));
        assert_eq!(glyph_unicode("uni00660069", "x", &t), Uni::Seq("00660069".into()));
        assert_eq!(glyph_unicode("u1D400", "x", &t), Uni::Code(0x1D400));
        assert_eq!(glyph_unicode("unknown", "x", &t), Uni::Undef);
        assert_eq!(utf16be(0x1D400), "D835DC00");
        assert!(def_value(b"A", b" 0041 ").is_ok());
        assert!(def_value(b"A", b"00G1").is_err());
        assert!(def_value(b".notdef", b"0041").is_err());
    }

    #[test]
    fn cmap_has_ranges_and_chars() {
        let mut names: Vec<Option<Vec<u8>>> = vec![None; 256];
        for (c, n) in [(65, "A"), (66, "B"), (67, "C"), (11, "ff"), (12, "nothing")] {
            names[c] = Some(n.as_bytes().to_vec());
        }
        let c = cmap(&names, "cmr10", Some("cm-super-t1.enc"), &table());
        assert!(c.contains("/CMapName /TeX-cmr10-cm-super-t1-0 def"));
        // B is 0062 in cmr10's own namespace, so A and C are single entries.
        assert!(c.contains("0 beginbfrange\nendbfrange\n"));
        assert!(c.contains("4 beginbfchar\n<0B> <00660066>\n<41> <0041>\n<42> <0062>\n<43> <0043>\nendbfchar\n"));
        let c = cmap(&names, "ptmr", None, &table());
        assert!(c.contains("/CMapName /TeX-ptmr-builtin-0 def"));
        assert!(c.contains("1 beginbfrange\n<41> <43> <0041>\nendbfrange\n1 beginbfchar\n<0B> <00660066>\nendbfchar\n"));
    }
}
