//! Virtual fonts (`.vf`), as pdfTeX's `vfpacket.c` uses them: a character
//! of a virtual font is a short DVI program that sets characters of other
//! (real) fonts and rules. PSNFSS's Times, Helvetica, Palatino and many other
//! fonts reach their Type 1 programs this way.

use crate::arith::Scaled;
use crate::files::FileFinder;
use crate::tfm::Font;
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Debug, Default)]
pub struct Vf {
    /// The fonts the packets select, by their number in the VF file, as
    /// indices into the font list; the first one defined is the default.
    pub fonts: Vec<(u32, usize)>,
    /// The DVI program of each character.
    pub packets: HashMap<u16, Vec<u8>>,
}

/// TeX's `store_scaled` (§571): a fix_word times the font size `z`.
pub fn scaled(fix: i32, z: Scaled) -> Scaled {
    let b = fix.to_be_bytes();
    let (a, b1, b2, b3) = (b[0] as i64, b[1] as i64, b[2] as i64, b[3] as i64);
    let mut z = z as i64;
    let mut alpha: i64 = 16;
    while z >= 0o40000000 {
        z /= 2;
        alpha += alpha;
    }
    let beta = 256 / alpha;
    let alpha = alpha * z;
    let sw = (((b3 * z) / 256 + b2 * z) / 256 + b1 * z) / beta;
    (match a {
        0 => sw,
        255 => sw - alpha,
        // DVI moves are not limited to fix_words.
        _ => return (fix as f64 * (z as f64 * (alpha / z.max(1)) as f64 / 16.0) / (1u64 << 20) as f64).round() as Scaled,
    }) as Scaled
}

struct Reader<'a> {
    d: &'a [u8],
    p: usize,
}

impl Reader<'_> {
    fn u(&mut self, n: usize) -> Option<u32> {
        let s = self.d.get(self.p..self.p + n)?;
        self.p += n;
        Some(s.iter().fold(0u32, |a, &b| a << 8 | b as u32))
    }
    fn i(&mut self, n: usize) -> Option<i32> {
        let v = self.u(n)?;
        let shift = 32 - 8 * n as u32;
        Some(((v << shift) as i32) >> shift)
    }
}

/// A font a VF file refers to: its number, name and scaled size.
struct FontDef {
    k: u32,
    name: String,
    size: Scaled,
}

fn parse(data: &[u8], size: Scaled) -> Option<(Vec<FontDef>, HashMap<u16, Vec<u8>>)> {
    let mut r = Reader { d: data, p: 0 };
    if r.u(1)? != 247 || r.u(1)? != 202 {
        return None;
    }
    let k = r.u(1)? as usize;
    r.p += k + 8;
    let mut defs = Vec::new();
    let mut packets = HashMap::new();
    loop {
        let op = r.u(1)?;
        match op {
            243..=246 => {
                let k = r.u(op as usize - 242)?;
                let _c = r.u(4)?;
                let s = r.i(4)?;
                let _d = r.u(4)?;
                let (a, l) = (r.u(1)? as usize, r.u(1)? as usize);
                let name = String::from_utf8_lossy(data.get(r.p + a..r.p + a + l)?).into_owned();
                r.p += a + l;
                defs.push(FontDef { k, name, size: scaled(s, size) });
            }
            242 => {
                let pl = r.u(4)? as usize;
                let cc = r.u(4)?;
                let _tfm = r.u(4)?;
                let pkt = data.get(r.p..r.p + pl)?.to_vec();
                r.p += pl;
                if cc < 65536 {
                    packets.insert(cc as u16, pkt);
                }
            }
            0..=241 => {
                let pl = op as usize;
                let cc = r.u(1)?;
                let _tfm = r.u(3)?;
                let pkt = data.get(r.p..r.p + pl)?.to_vec();
                r.p += pl;
                packets.insert(cc as u16, pkt);
            }
            _ => break, // post
        }
    }
    Some((defs, packets))
}

/// Loads the virtual fonts among `fonts` (and the real fonts they use,
/// appended to the list). Returns `None` when no font is virtual.
pub fn attach(fonts: &[Font], finder: &FileFinder) -> Option<Vec<Font>> {
    let mut out: Option<Vec<Font>> = None;
    let mut loaded: HashMap<(String, Scaled), usize> = HashMap::new();
    let mut i = 0;
    loop {
        let list: &[Font] = out.as_deref().unwrap_or(fonts);
        if i >= list.len() {
            break;
        }
        let f = &list[i];
        // Only TFM fonts that have a VF file (not \letterspacefont copies or the null font).
        if f.letterspace.is_some() || f.name.is_empty() || f.vf.is_some() || f.ex.blink != 0 {
            i += 1;
            continue;
        }
        let name = String::from_utf8_lossy(&f.name).into_owned();
        let size = f.size;
        let Some(path) = finder.find(&name, ".vf", "fonts/vf") else {
            i += 1;
            continue;
        };
        let Some((defs, packets)) = std::fs::read(&path).ok().and_then(|d| parse(&d, size)) else {
            i += 1;
            continue;
        };
        let list = out.get_or_insert_with(|| fonts.to_vec());
        let mut vf = Vf { fonts: Vec::new(), packets };
        for d in defs {
            let id = if let Some(&id) = loaded.get(&(d.name.clone(), d.size)) {
                id
            } else {
                let Some(font) = finder.find(&d.name, ".tfm", "fonts/tfm").and_then(|p| std::fs::read(p).ok()).and_then(|data| crate::tfm::read_tfm(&data, d.size).ok()) else { continue };
                let mut font = font;
                font.name = d.name.as_bytes().to_vec();
                list.push(font);
                loaded.insert((d.name.clone(), d.size), list.len() - 1);
                list.len() - 1
            };
            vf.fonts.push((d.k, id));
        }
        list[i].vf = Some(Arc::new(vf));
        i += 1;
    }
    out
}

/// The names of the fonts a virtual font uses (empty for a real font).
pub fn base_names(finder: &FileFinder, name: &str) -> Vec<String> {
    let Some(path) = finder.find(name, ".vf", "fonts/vf") else { return Vec::new() };
    match std::fs::read(path).ok().and_then(|d| parse(&d, 10 << 16)) {
        Some((defs, _)) => defs.into_iter().map(|d| d.name).collect(),
        None => Vec::new(),
    }
}

/// One step of a packet's DVI program, as the PDF writer acts on it.
pub enum Op {
    /// A character of font `font` at (h, v), advancing h when `set`.
    Char { font: usize, c: u16, h: Scaled, v: Scaled },
    /// A rule with its bottom left corner at (h, v).
    Rule { h: Scaled, v: Scaled, w: Scaled, ht: Scaled },
}

/// Runs the packet of character `c` of virtual font `vf` (at size `z`)
/// placed at (h, v). `width` gives the width of a character of a font.
pub fn run(vf: &Vf, c: u16, z: Scaled, h: Scaled, v: Scaled, width: &dyn Fn(usize, u16) -> Scaled, out: &mut dyn FnMut(Op)) {
    let Some(pkt) = vf.packets.get(&c) else { return };
    let mut r = Reader { d: pkt, p: 0 };
    let (mut h, mut v) = (h, v);
    let (mut w, mut x, mut y, mut zz) = (0, 0, 0, 0);
    let mut stack = Vec::new();
    let Some(&(_, mut font)) = vf.fonts.first() else { return };
    let sc = |n: i32| scaled(n, z);
    while r.p < pkt.len() {
        let Some(op) = r.u(1) else { break };
        match op {
            0..=127 | 128..=131 | 133..=136 => {
                let (set, ch) = match op {
                    0..=127 => (true, op),
                    128..=131 => (true, r.u(op as usize - 127).unwrap_or(0)),
                    _ => (false, r.u(op as usize - 132).unwrap_or(0)),
                };
                let ch = ch as u16;
                out(Op::Char { font, c: ch, h, v });
                if set {
                    h += width(font, ch);
                }
            }
            132 | 137 => {
                let (a, b) = (r.i(4).unwrap_or(0), r.i(4).unwrap_or(0));
                let (ht, wd) = (sc(a), sc(b));
                if ht > 0 && wd > 0 {
                    out(Op::Rule { h, v, w: wd, ht });
                }
                if op == 132 {
                    h += wd;
                }
            }
            138 => {}
            141 => stack.push((h, v, w, x, y, zz)),
            142 => {
                if let Some(s) = stack.pop() {
                    (h, v, w, x, y, zz) = s;
                }
            }
            143..=146 => h += sc(r.i(op as usize - 142).unwrap_or(0)),
            147 => h += w,
            148..=151 => {
                w = sc(r.i(op as usize - 147).unwrap_or(0));
                h += w;
            }
            152 => h += x,
            153..=156 => {
                x = sc(r.i(op as usize - 152).unwrap_or(0));
                h += x;
            }
            157..=160 => v += sc(r.i(op as usize - 156).unwrap_or(0)),
            161 => v += y,
            162..=165 => {
                y = sc(r.i(op as usize - 161).unwrap_or(0));
                v += y;
            }
            166 => v += zz,
            167..=170 => {
                zz = sc(r.i(op as usize - 166).unwrap_or(0));
                v += zz;
            }
            171..=234 | 235..=238 => {
                let k = if op <= 234 { op - 171 } else { r.u(op as usize - 234).unwrap_or(0) };
                if let Some(&(_, id)) = vf.fonts.iter().find(|(n, _)| *n == k) {
                    font = id;
                }
            }
            239..=242 => {
                let len = r.u(op as usize - 238).unwrap_or(0) as usize;
                r.p += len;
            }
            _ => break,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales_fix_words() {
        // 0.5 (as a fix_word) of 10pt is 5pt, and -0.25 is -2.5pt.
        assert_eq!(scaled(1 << 19, 10 << 16), 5 << 16);
        assert_eq!(scaled(-(1 << 18), 10 << 16), -(5 << 15));
    }
}
