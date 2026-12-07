//! Type 1 font subsetting, as pdfTeX does it (`writet1.c`): keep only the
//! charstrings of the glyphs a document uses (plus the glyphs their `seac`
//! accents are built from, and `.notdef`), and tag the font name.

/// A set of character codes 0..=255.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, Debug)]
pub struct CharSet(pub [u64; 4]);

impl CharSet {
    #[inline]
    pub fn insert(&mut self, c: u8) {
        self.0[(c >> 6) as usize] |= 1u64 << (c & 63);
    }
    #[inline]
    pub fn contains(&self, c: u8) -> bool {
        self.0[(c >> 6) as usize] & (1u64 << (c & 63)) != 0
    }
    pub fn is_empty(&self) -> bool {
        self.0 == [0; 4]
    }
    pub fn union(&mut self, o: &CharSet) {
        for i in 0..4 {
            self.0[i] |= o.0[i];
        }
    }
    pub fn iter(&self) -> impl Iterator<Item = u8> + '_ {
        (0..=255u8).filter(move |&c| self.contains(c))
    }
}

/// The six-letter subset tag pdfTeX puts before a subset font's name; it
/// depends only on the font and the glyphs kept.
pub fn subset_tag(name: &str, used: &CharSet) -> String {
    // FNV-1a, so the tag is the same in every build.
    let mut h: u64 = 0xcbf29ce484222325;
    for b in name.bytes().chain(used.0.iter().flat_map(|w| w.to_le_bytes())) {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    (0..6)
        .map(|_| {
            let c = (b'A' + (h % 26) as u8) as char;
            h /= 26;
            c
        })
        .collect()
}

const EEXEC_R: u16 = 55665;
const CHARSTRING_R: u16 = 4330;

fn decrypt(data: &[u8], mut r: u16) -> Vec<u8> {
    data.iter()
        .map(|&c| {
            let p = c ^ (r >> 8) as u8;
            r = (c as u16).wrapping_add(r).wrapping_mul(52845).wrapping_add(22719);
            p
        })
        .collect()
}

fn encrypt(data: &[u8], mut r: u16) -> Vec<u8> {
    data.iter()
        .map(|&p| {
            let c = p ^ (r >> 8) as u8;
            r = (c as u16).wrapping_add(r).wrapping_mul(52845).wrapping_add(22719);
            c
        })
        .collect()
}

/// The font descriptor values pdfTeX's `t1_scan_keys` reads from a Type 1
/// font (`data` is the clear part and the encrypted part): Ascender,
/// CapHeight, Descender, ItalicAngle, StdVW and XHeight, in that order (the
/// codes of ptexmac.h), each where a line starts with its key (after any
/// spaces: pdfTeX reads CM fonts' indented /ItalicAngle), truncated to an
/// integer as C does.
pub fn font_keys(data: &[u8], l1: usize) -> [Option<i32>; 6] {
    const KEYS: [&[u8]; 6] = [b"/Ascender", b"/CapHeight", b"/Descender", b"/ItalicAngle", b"/StdVW", b"/XHeight"];
    let mut out = [None; 6];
    let clear = &data[..l1.min(data.len())];
    let private = decrypt(&data[l1.min(data.len())..], EEXEC_R);
    // Up to the charstrings, which hold no keys.
    let private = &private[..find(&private, b"/CharStrings").unwrap_or(private.len())];
    for line in clear.split(|&c| c == b'\n' || c == b'\r').chain(private.split(|&c| c == b'\n' || c == b'\r')) {
        for (k, key) in KEYS.iter().enumerate() {
            let line = &line[line.iter().position(|&c| c != b' ').unwrap_or(line.len())..];
            let Some(rest) = line.strip_prefix(*key) else { continue };
            // `t1_scan_num` after the key and a separator; StdVW is an array.
            let rest = rest.get(1..).unwrap_or(&[]);
            let rest: &[u8] = &rest[rest.iter().position(|&c| c != b' ').unwrap_or(rest.len())..];
            let rest = rest.strip_prefix(b"[").or_else(|| rest.strip_prefix(b"{")).unwrap_or(rest);
            // `sscanf("%g")` skips white space.
            let rest = &rest[rest.iter().position(|c| !c.is_ascii_whitespace()).unwrap_or(rest.len())..];
            let n: String = rest.iter().take_while(|c| c.is_ascii_digit() || matches!(c, b'-' | b'+' | b'.' | b'e' | b'E')).map(|&c| c as char).collect();
            if let Ok(v) = n.parse::<f32>() {
                out[k] = Some(v as i32);
            }
        }
    }
    out
}

/// Glyph names of the built-in encoding, from the font's clear-text part.
pub fn builtin_encoding(clear: &[u8]) -> Vec<Option<Vec<u8>>> {
    let mut enc: Vec<Option<Vec<u8>>> = vec![None; 256];
    let Some(k) = find(clear, b"/Encoding") else { return enc };
    let rest = &clear[k + 9..];
    let rest_trim = rest.iter().position(|b| !b.is_ascii_whitespace()).map_or(rest, |i| &rest[i..]);
    if rest_trim.starts_with(b"StandardEncoding") {
        for (c, n) in STANDARD_ENCODING.iter().enumerate() {
            if !n.is_empty() {
                enc[c] = Some(n.as_bytes().to_vec());
            }
        }
        return enc;
    }
    let end = find(rest, b"readonly def").or_else(|| find(rest, b" def")).unwrap_or(rest.len());
    let toks = ps_tokens(&rest[..end]);
    let mut i = 0;
    while i + 3 < toks.len() {
        if toks[i] == b"dup" && toks[i + 3] == b"put" {
            if let (Some(n), Some(name)) = (std::str::from_utf8(toks[i + 1]).ok().and_then(|s| s.parse::<usize>().ok()), toks[i + 2].strip_prefix(b"/")) {
                if n < 256 {
                    enc[n] = Some(name.to_vec());
                }
            }
            i += 4;
        } else {
            i += 1;
        }
    }
    enc
}

/// PostScript tokens: a name starts at `/` even without a space before it
/// (`dup 0/grave put`, as some fonts write their encodings).
fn ps_tokens(d: &[u8]) -> Vec<&[u8]> {
    let mut toks = Vec::new();
    let mut start: Option<usize> = None;
    for (i, &b) in d.iter().enumerate() {
        let delim = b"/[]{}()<>".contains(&b);
        if b.is_ascii_whitespace() || delim {
            if let Some(s) = start.take() {
                toks.push(&d[s..i]);
            }
        }
        if delim {
            if b == b'/' {
                start = Some(i);
            } else {
                toks.push(&d[i..i + 1]);
            }
        } else if !b.is_ascii_whitespace() && start.is_none() {
            start = Some(i);
        }
    }
    if let Some(s) = start {
        toks.push(&d[s..]);
    }
    toks
}

fn find(h: &[u8], n: &[u8]) -> Option<usize> {
    h.windows(n.len()).position(|w| w == n)
}

/// What a charstring refers to: its `seac` components (StandardEncoding
/// codes), and the subroutines it calls.
fn scan_charstring(cs: &[u8], len_iv: usize, subrs: &mut Vec<usize>) -> Option<(u8, u8)> {
    let d = decrypt(cs, CHARSTRING_R);
    let d = d.get(len_iv..)?;
    let mut stack: Vec<i32> = Vec::new();
    let mut ps: Vec<i32> = Vec::new();
    let mut i = 0;
    while i < d.len() {
        let v = d[i];
        i += 1;
        match v {
            32..=246 => stack.push(v as i32 - 139),
            247..=250 => {
                let w = *d.get(i)? as i32;
                i += 1;
                stack.push((v as i32 - 247) * 256 + w + 108);
            }
            251..=254 => {
                let w = *d.get(i)? as i32;
                i += 1;
                stack.push(-(v as i32 - 251) * 256 - w - 108);
            }
            255 => {
                let b = d.get(i..i + 4)?;
                i += 4;
                stack.push(i32::from_be_bytes([b[0], b[1], b[2], b[3]]));
            }
            10 => {
                // callsubr: the subroutine number is on top of the stack
                if let Some(&n) = stack.last() {
                    if n >= 0 {
                        subrs.push(n as usize);
                    }
                }
                stack.pop();
            }
            12 => {
                let op = *d.get(i)?;
                i += 1;
                match op {
                    6 => {
                        let n = stack.len();
                        return if n >= 2 { Some((stack[n - 2] as u8, stack[n - 1] as u8)) } else { None };
                    }
                    // callothersubr moves its arguments to the PostScript
                    // stack and pop brings them back, which hint replacement
                    // (`n 1 3 callothersubr pop callsubr`) relies on.
                    16 => {
                        stack.pop();
                        let n = stack.pop().unwrap_or(0).max(0) as usize;
                        for _ in 0..n {
                            ps.push(stack.pop().unwrap_or(0));
                        }
                    }
                    17 => stack.push(ps.pop().unwrap_or(0)),
                    _ => stack.clear(),
                }
            }
            _ => stack.clear(),
        }
    }
    None
}

/// A `dup N len RD <bytes> NP` or `/name len RD <bytes> ND` entry.
struct Entry {
    /// the key: the subroutine number's digits, or the glyph name
    key: (usize, usize),
    whole: (usize, usize),
    cs: (usize, usize),
}

fn skip_ws(d: &[u8], q: &mut usize) -> Option<()> {
    while d.get(*q)?.is_ascii_whitespace() {
        *q += 1;
    }
    Some(())
}
fn skip_word(d: &[u8], q: &mut usize) -> Option<()> {
    while !d.get(*q)?.is_ascii_whitespace() {
        *q += 1;
    }
    Some(())
}

/// Parses entries from `q`; `subrs` selects `dup N ...` entries.
fn entries(d: &[u8], mut q: usize, subrs: bool) -> Option<Vec<Entry>> {
    let mut v = Vec::new();
    loop {
        skip_ws(d, &mut q)?;
        let start = q;
        let key;
        if subrs {
            if !d[q..].starts_with(b"dup") {
                break;
            }
            q += 3;
            skip_ws(d, &mut q)?;
            let k = q;
            skip_word(d, &mut q)?;
            key = (k, q);
        } else {
            if d[q] != b'/' {
                break;
            }
            q += 1;
            let k = q;
            skip_word(d, &mut q)?;
            key = (k, q);
        }
        skip_ws(d, &mut q)?;
        let ls = q;
        while d.get(q)?.is_ascii_digit() {
            q += 1;
        }
        let len: usize = std::str::from_utf8(&d[ls..q]).ok()?.parse().ok()?;
        skip_ws(d, &mut q)?;
        skip_word(d, &mut q)?; // RD or -|
        q += 1; // the single space before the binary data
        let end = q.checked_add(len)?;
        d.get(q..end)?;
        let cs = (q, end);
        q = end;
        d.get(q)?;
        skip_ws(d, &mut q)?;
        skip_word(d, &mut q)?; // ND, NP, |- or |
        // `noaccess put` after NP in some fonts
        let mut r = q;
        skip_ws(d, &mut r)?;
        if d[r..].starts_with(b"noaccess put") {
            q = r + 12;
        }
        v.push(Entry { key, whole: (start, q), cs });
    }
    Some(v)
}

fn parse_count(d: &[u8], q: &mut usize) -> Option<(usize, usize)> {
    skip_ws(d, q)?;
    let a = *q;
    while d.get(*q)?.is_ascii_digit() {
        *q += 1;
    }
    Some((a, *q))
}

/// A subset Type 1 font program.
pub struct Subset {
    /// The clear, binary and trailer parts, and their lengths.
    pub data: Vec<u8>,
    pub l1: usize,
    pub l2: usize,
    pub l3: usize,
    /// The glyphs kept but .notdef, sorted: the font descriptor's /CharSet.
    pub charset: Vec<Vec<u8>>,
}

/// A subset of a Type 1 font program (the concatenated clear, binary and
/// trailer parts of a PFB). `None` if the
/// font cannot be parsed, in which case the caller embeds the whole font.
/// `encoding` replaces the font's built-in encoding (a font map's `.enc` file).
pub fn subset(data: &[u8], l1: usize, l2: usize, used: &CharSet, tag: &str, encoding: Option<&[Option<Vec<u8>>]>) -> Option<Subset> {
    let clear = data.get(..l1)?;
    let bin = data.get(l1..l1 + l2)?;
    let trailer = &data[l1 + l2..];
    let enc = match encoding {
        Some(e) => e.to_vec(),
        None => builtin_encoding(clear),
    };
    let dec = decrypt(bin, EEXEC_R);
    let len_iv = find(&dec, b"/lenIV")
        .and_then(|k| {
            let s = &dec[k + 6..];
            let t: Vec<u8> = s.iter().skip_while(|b| b.is_ascii_whitespace()).take_while(|b| b.is_ascii_digit()).copied().collect();
            std::str::from_utf8(&t).ok()?.parse().ok()
        })
        .unwrap_or(4usize);
    // Subroutines
    let ks = find(&dec, b"/Subrs")?;
    let mut p = ks + 6;
    let subr_count = parse_count(&dec, &mut p)?;
    let subr_begin = find(&dec[p..], b"array")? + p + 5;
    let subrs = entries(&dec, subr_begin, true)?;
    // Charstrings
    let k = find(&dec, b"/CharStrings")?;
    let mut p = k + 12;
    let (count_start, count_end) = parse_count(&dec, &mut p)?;
    let begin = find(&dec[p..], b"begin")? + p + 5;
    let glyphs = entries(&dec, begin, false)?;
    let first = glyphs.first()?.whole.0;
    let last = glyphs.last()?.whole.1;
    if subrs.first().is_some_and(|s| s.whole.0 > first) {
        return None; // Subrs after CharStrings: not the usual layout
    }
    // The glyph names to keep, and the subroutines they need.
    let mut keep: Vec<&[u8]> = vec![b".notdef"];
    for c in used.iter() {
        if let Some(n) = &enc[c as usize] {
            if !keep.contains(&n.as_slice()) {
                keep.push(n);
            }
        }
    }
    let by_name = |n: &[u8]| glyphs.iter().find(|g| &dec[g.key.0..g.key.1] == n);
    let subr_no = |e: &Entry| std::str::from_utf8(&dec[e.key.0..e.key.1]).ok().and_then(|s| s.parse::<usize>().ok());
    let mut called: Vec<usize> = vec![0, 1, 2, 3];
    let mut needed = std::collections::HashSet::new();
    let mut i = 0;
    while i < keep.len() || !called.is_empty() {
        while i < keep.len() {
            if let Some(g) = by_name(keep[i]) {
                if let Some((b, a)) = scan_charstring(&dec[g.cs.0..g.cs.1], len_iv, &mut called) {
                    for code in [b, a] {
                        let n = STANDARD_ENCODING[code as usize].as_bytes();
                        if !n.is_empty() && !keep.contains(&n) {
                            keep.push(n);
                        }
                    }
                }
            }
            i += 1;
        }
        while let Some(n) = called.pop() {
            if needed.insert(n) {
                if let Some(e) = subrs.iter().find(|e| subr_no(e) == Some(n)) {
                    if let Some((b, a)) = scan_charstring(&dec[e.cs.0..e.cs.1], len_iv, &mut called) {
                        for code in [b, a] {
                            let name = STANDARD_ENCODING[code as usize].as_bytes();
                            if !name.is_empty() && !keep.contains(&name) {
                                keep.push(name);
                            }
                        }
                    }
                }
            }
        }
    }
    let kept: Vec<&Entry> = glyphs.iter().filter(|g| keep.contains(&&dec[g.key.0..g.key.1])).collect();
    let mut charset: Vec<Vec<u8>> = kept.iter().map(|g| dec[g.key.0..g.key.1].to_vec()).filter(|n| n != b".notdef").collect();
    charset.sort();
    let mut out = Vec::with_capacity(dec.len());
    let subrs_first = subrs.first().map_or(subr_begin, |e| e.whole.0);
    let subrs_last = subrs.last().map_or(subr_begin, |e| e.whole.1);
    out.extend_from_slice(&dec[..subrs_first]);
    // An unused subroutine becomes a bare `return`, as in pdfTeX.
    let mut ret = vec![0u8; len_iv];
    ret.push(11);
    let ret = encrypt(&ret, CHARSTRING_R);
    for e in &subrs {
        let n = subr_no(e);
        if n.is_none_or(|n| needed.contains(&n)) {
            out.extend_from_slice(&dec[e.whole.0..e.whole.1]);
        } else {
            // keep the entry's own RD/NP spelling
            let w = &dec[e.whole.0..e.whole.1];
            let rd_end = e.cs.0 - e.whole.0;
            let mut q = e.key.1 - e.whole.0;
            skip_ws(w, &mut q)?;
            skip_word(w, &mut q)?; // the length
            out.extend_from_slice(&w[..e.key.1 - e.whole.0]);
            out.extend_from_slice(format!(" {}", ret.len()).as_bytes());
            out.extend_from_slice(&w[q..rd_end]);
            out.extend_from_slice(&ret);
            out.extend_from_slice(&w[e.cs.1 - e.whole.0..]);
        }
        out.push(b'\n');
    }
    let _ = subr_count;
    out.extend_from_slice(&dec[subrs_last..count_start]);
    out.extend_from_slice(kept.len().to_string().as_bytes());
    out.extend_from_slice(&dec[count_end..first]);
    for g in &kept {
        out.extend_from_slice(&dec[g.whole.0..g.whole.1]);
        out.push(b'\n');
    }
    out.extend_from_slice(&dec[last..]);
    let bin = encrypt(&out, EEXEC_R);
    // Tag the font name in the clear-text part, and keep only the used codes
    // of a built-in encoding.
    let mut clear = clear.to_vec();
    if let Some(k) = find(&clear, b"/Encoding 256 array") {
        if let Some(e) = find(&clear[k..], b"readonly def") {
            let mut enc_out = String::from("/Encoding 256 array\n0 1 255 {1 index exch /.notdef put} for\n");
            for c in used.iter() {
                if let Some(n) = &enc[c as usize] {
                    enc_out.push_str(&format!("dup {c} /{} put\n", String::from_utf8_lossy(n)));
                }
            }
            enc_out.push_str("readonly def");
            clear.splice(k..k + e + 12, enc_out.bytes());
        }
    }
    if let Some(k) = find(&clear, b"/FontName") {
        let mut p = k + 9;
        while clear.get(p).is_some_and(|b| b.is_ascii_whitespace()) {
            p += 1;
        }
        if clear.get(p) == Some(&b'/') {
            let ins = format!("{tag}+");
            clear.splice(p + 1..p + 1, ins.bytes());
        }
    }
    let (l1, l2, l3) = (clear.len(), bin.len(), trailer.len());
    let mut data = clear;
    data.extend_from_slice(&bin);
    data.extend_from_slice(trailer);
    Some(Subset { data, l1, l2, l3, charset })
}

const STANDARD_ENCODING: [&str; 256] = {
    let mut t = [""; 256];
    let names: [(usize, &str); 149] = [
        (32, "space"), (33, "exclam"), (34, "quotedbl"), (35, "numbersign"), (36, "dollar"), (37, "percent"), (38, "ampersand"), (39, "quoteright"),
        (40, "parenleft"), (41, "parenright"), (42, "asterisk"), (43, "plus"), (44, "comma"), (45, "hyphen"), (46, "period"), (47, "slash"),
        (48, "zero"), (49, "one"), (50, "two"), (51, "three"), (52, "four"), (53, "five"), (54, "six"), (55, "seven"), (56, "eight"), (57, "nine"),
        (58, "colon"), (59, "semicolon"), (60, "less"), (61, "equal"), (62, "greater"), (63, "question"), (64, "at"),
        (65, "A"), (66, "B"), (67, "C"), (68, "D"), (69, "E"), (70, "F"), (71, "G"), (72, "H"), (73, "I"), (74, "J"), (75, "K"), (76, "L"), (77, "M"),
        (78, "N"), (79, "O"), (80, "P"), (81, "Q"), (82, "R"), (83, "S"), (84, "T"), (85, "U"), (86, "V"), (87, "W"), (88, "X"), (89, "Y"), (90, "Z"),
        (91, "bracketleft"), (92, "backslash"), (93, "bracketright"), (94, "asciicircum"), (95, "underscore"), (96, "quoteleft"),
        (97, "a"), (98, "b"), (99, "c"), (100, "d"), (101, "e"), (102, "f"), (103, "g"), (104, "h"), (105, "i"), (106, "j"), (107, "k"), (108, "l"), (109, "m"),
        (110, "n"), (111, "o"), (112, "p"), (113, "q"), (114, "r"), (115, "s"), (116, "t"), (117, "u"), (118, "v"), (119, "w"), (120, "x"), (121, "y"), (122, "z"),
        (123, "braceleft"), (124, "bar"), (125, "braceright"), (126, "asciitilde"),
        (161, "exclamdown"), (162, "cent"), (163, "sterling"), (164, "fraction"), (165, "yen"), (166, "florin"), (167, "section"), (168, "currency"),
        (169, "quotesingle"), (170, "quotedblleft"), (171, "guillemotleft"), (172, "guilsinglleft"), (173, "guilsinglright"), (174, "fi"), (175, "fl"),
        (177, "endash"), (178, "dagger"), (179, "daggerdbl"), (180, "periodcentered"), (182, "paragraph"), (183, "bullet"), (184, "quotesinglbase"),
        (185, "quotedblbase"), (186, "quotedblright"), (187, "guillemotright"), (188, "ellipsis"), (189, "perthousand"), (191, "questiondown"),
        (193, "grave"), (194, "acute"), (195, "circumflex"), (196, "tilde"), (197, "macron"), (198, "breve"), (199, "dotaccent"), (200, "dieresis"),
        (202, "ring"), (203, "cedilla"), (205, "hungarumlaut"), (206, "ogonek"), (207, "caron"), (208, "emdash"),
        (225, "AE"), (227, "ordfeminine"), (232, "Lslash"), (233, "Oslash"), (234, "OE"), (235, "ordmasculine"),
        (241, "ae"), (245, "dotlessi"), (248, "lslash"), (249, "oslash"), (250, "oe"), (251, "germandbls"),
    ];
    let mut i = 0;
    while i < names.len() {
        t[names[i].0] = names[i].1;
        i += 1;
    }
    t
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_rejects_overflowing_length() {
        let huge = format!("/a {} RD x ND\n", usize::MAX);
        assert!(entries(huge.as_bytes(), 0, false).is_none());
        let subr_huge = format!("dup 0 {} RD x NP\n", usize::MAX);
        assert!(entries(subr_huge.as_bytes(), 0, true).is_none());
        let truncated = b"/a 100 RD short ND\n";
        assert!(entries(truncated, 0, false).is_none());
        let valid = b"/a 3 RD abc ND\nend";
        let parsed = entries(valid, 0, false).expect("valid entry should parse");
        assert_eq!(parsed.len(), 1);
        assert_eq!(&valid[parsed[0].key.0..parsed[0].key.1], b"a");
        assert_eq!(&valid[parsed[0].cs.0..parsed[0].cs.1], b"abc");
    }

    /// A charstring: `lenIV` zero bytes and the given plain bytes, encrypted.
    fn charstring(plain: &[u8]) -> Vec<u8> {
        let mut d = vec![0u8; 4];
        d.extend_from_slice(plain);
        encrypt(&d, CHARSTRING_R)
    }

    /// A tiny Type 1 font with glyphs A (which calls subroutine 4), B, and
    /// Aacute (a `seac` of A and acute), and subroutines 0 to 5.
    fn font() -> (Vec<u8>, usize, usize) {
        let hsbw_end = [139, 248, 136, 13, 14]; // 0 500 hsbw endchar
        let mut p: Vec<u8> = b"dup /Private 8 dict dup begin\n/lenIV 4 def\n/StdVW [ 72 ] def\n/Subrs 6 array\n".to_vec();
        for n in 0..6 {
            let cs = charstring(&[139 + n, 11]); // n return
            p.extend_from_slice(format!("dup {n} {} RD ", cs.len()).as_bytes());
            p.extend_from_slice(&cs);
            p.extend_from_slice(b" NP\n");
        }
        p.extend_from_slice(b"ND\n2 index /CharStrings 5 dict dup begin\n");
        let glyphs: [(&str, Vec<u8>); 5] = [
            (".notdef", hsbw_end.to_vec()),
            ("A", vec![139, 248, 136, 13, 143, 10, 14]), // ... 4 callsubr endchar
            ("B", hsbw_end.to_vec()),
            ("acute", hsbw_end.to_vec()),
            // 0 0 0 65 194 seac (acute is code 194 in StandardEncoding)
            ("Aacute", vec![139, 139, 139, 204, 248, 86, 12, 6]),
        ];
        for (name, plain) in glyphs {
            let cs = charstring(&plain);
            p.extend_from_slice(format!("/{name} {} RD ", cs.len()).as_bytes());
            p.extend_from_slice(&cs);
            p.extend_from_slice(b" ND\n");
        }
        p.extend_from_slice(b"end\nend\nreadonly put\nnoaccess put\ndup /FontName get exch definefont pop\nmark currentfile closefile\n");
        let mut plain = vec![0u8; 4];
        plain.extend_from_slice(&p);
        let bin = encrypt(&plain, EEXEC_R);
        let clear = b"%!PS-AdobeFont-1.0: Test\n/ItalicAngle -14.04 def\n /CapHeight 700 def\n/FontName /Test def\n/Encoding 256 array\n0 1 255 {1 index exch /.notdef put} for\ndup 65 /A put\ndup 66 /B put\ndup 201 /Aacute put\nreadonly def\ncurrentfile eexec\n";
        let mut all = clear.to_vec();
        all.extend_from_slice(&bin);
        all.extend_from_slice(&[b'0'; 64]);
        all.extend_from_slice(b"cleartomark\n");
        (all, clear.len(), bin.len())
    }

    /// The glyph names and subroutine bodies in a subset font's private part.
    fn contents(data: &[u8], l1: usize, l2: usize) -> (Vec<String>, String) {
        let dec = decrypt(&data[l1..l1 + l2], EEXEC_R);
        let k = find(&dec, b"/CharStrings").unwrap();
        let mut p = k + 12;
        parse_count(&dec, &mut p).unwrap();
        let begin = find(&dec[p..], b"begin").unwrap() + p + 5;
        let names = entries(&dec, begin, false).unwrap().iter().map(|g| String::from_utf8_lossy(&dec[g.key.0..g.key.1]).into_owned()).collect();
        let clear = String::from_utf8_lossy(&data[..l1]).into_owned();
        (names, clear)
    }

    #[test]
    fn font_keys_are_read_like_t1_scan_keys() {
        let (data, l1, _) = font();
        // ItalicAngle truncates; StdVW is read from the private part, inside
        // its array; CapHeight's line is indented.
        assert_eq!(font_keys(&data, l1), [None, Some(700), None, Some(-14), Some(72), None]);
    }

    #[test]
    fn subset_keeps_used_glyphs_and_their_parts() {
        let (data, l1, l2) = font();
        let mut used = CharSet::default();
        used.insert(65);
        let Subset { data: out, l1: n1, l2: n2, l3: n3, charset } = subset(&data, l1, l2, &used, "ABCDEF", None).unwrap();
        assert_eq!(n1 + n2 + n3, out.len());
        assert_eq!(charset, [b"A".to_vec()]);
        let (names, clear) = contents(&out, n1, n2);
        assert_eq!(names, [".notdef", "A"]);
        assert!(clear.contains("/FontName /ABCDEF+Test"));
        assert!(clear.contains("dup 65 /A put") && !clear.contains("/B put"));
        // Subroutines 0 to 3 (the hint machinery) and 4, which A calls, stay;
        // 5, which nothing calls, becomes a bare return.
        let dec = decrypt(&out[n1..n1 + n2], EEXEC_R);
        let subrs = entries(&dec, find(&dec, b"array").unwrap() + 5, true).unwrap();
        assert_eq!(subrs.len(), 6);
        for (n, e) in subrs.iter().enumerate() {
            let want = if n == 5 { charstring(&[11]) } else { charstring(&[139 + n as u8, 11]) };
            assert_eq!(dec[e.cs.0..e.cs.1], want[..], "subroutine {n}");
        }

        // An accented glyph brings the glyphs its `seac` combines.
        let mut used = CharSet::default();
        used.insert(201);
        let Subset { data: out, l1: n1, l2: n2, charset, .. } = subset(&data, l1, l2, &used, "ABCDEF", None).unwrap();
        assert_eq!(contents(&out, n1, n2).0, [".notdef", "A", "acute", "Aacute"]);
        // /CharSet sorts the names bytewise, capitals first.
        assert_eq!(charset, [b"A".to_vec(), b"Aacute".to_vec(), b"acute".to_vec()]);

        // A font map's encoding replaces the built-in one.
        let mut enc: Vec<Option<Vec<u8>>> = vec![None; 256];
        enc[66] = Some(b"A".to_vec());
        let mut used = CharSet::default();
        used.insert(66);
        let Subset { data: out, l1: n1, l2: n2, .. } = subset(&data, l1, l2, &used, "ABCDEF", Some(&enc)).unwrap();
        assert_eq!(contents(&out, n1, n2).0, [".notdef", "A"]);

        // Something that is not a Type 1 font is left to be embedded whole.
        assert!(subset(b"not a font", 3, 3, &used, "ABCDEF", None).is_none());
    }

    #[test]
    fn builtin_encoding_reads_names_without_spaces() {
        let clear = b"/Encoding 256 array\n0 1 255 {1 index exch /.notdef put} for\ndup 0/grave put\ndup 65 /A put\ndup 66/B put\nreadonly def\n";
        let enc = builtin_encoding(clear);
        assert_eq!(enc[0].as_deref(), Some(&b"grave"[..]));
        assert_eq!(enc[65].as_deref(), Some(&b"A"[..]));
        assert_eq!(enc[66].as_deref(), Some(&b"B"[..]));
        assert!(enc[1].is_none());
    }

    #[test]
    fn subset_tag_is_stable() {
        let mut used = CharSet::default();
        used.insert(65);
        let t = subset_tag("CMR10", &used);
        assert_eq!(t.len(), 6);
        assert!(t.bytes().all(|b| b.is_ascii_uppercase()));
        assert_eq!(t, subset_tag("CMR10", &used));
        used.insert(66);
        assert_ne!(t, subset_tag("CMR10", &used));
    }
}
