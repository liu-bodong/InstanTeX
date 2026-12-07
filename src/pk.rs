//! PK bitmap fonts, for fonts that have no Type 1 version (METAFONT-only
//! fonts such as the `tc*` text companion fonts). As pdfTeX does, they are
//! embedded as Type 3 fonts whose glyphs are image masks.

use std::path::PathBuf;

/// One glyph's bitmap: `w` by `h` pixels, rows padded to whole bytes, with
/// the reference point `hoff` pixels right of and `voff` pixels below the
/// top-left pixel.
pub struct Glyph {
    pub w: u32,
    pub h: u32,
    pub hoff: i32,
    pub voff: i32,
    pub bits: Vec<u8>,
}

struct Reader<'a> {
    d: &'a [u8],
    p: usize,
}

impl Reader<'_> {
    fn u(&mut self, n: usize) -> Option<u32> {
        let b = self.d.get(self.p..self.p + n)?;
        self.p += n;
        Some(b.iter().fold(0u32, |a, &x| (a << 8) | x as u32))
    }
    fn s(&mut self, n: usize) -> Option<i32> {
        let v = self.u(n)?;
        let shift = 32 - 8 * n as u32;
        Some(((v << shift) as i32) >> shift)
    }
}

/// Reads the glyphs of a PK file (indexed by character code, 0..=255).
pub fn parse(d: &[u8]) -> Option<Vec<Option<Glyph>>> {
    let mut r = Reader { d, p: 0 };
    if r.u(1)? != 247 || r.u(1)? != 89 {
        return None;
    }
    let k = r.u(1)? as usize;
    r.p += k + 16; // comment, design size, checksum, hppp, vppp
    let mut glyphs: Vec<Option<Glyph>> = (0..256).map(|_| None).collect();
    loop {
        let flag = r.u(1)?;
        match flag {
            240..=243 => {
                let n = r.u((flag - 239) as usize)? as usize;
                r.p += n;
                continue;
            }
            244 => {
                r.p += 4;
                continue;
            }
            245 => break,
            246 => continue,
            247..=255 => return None,
            _ => {}
        }
        let dyn_f = flag >> 4;
        let turn_on = flag & 8 != 0;
        // The packet length counts the bytes after the character code.
        let (end, cc, w, h, hoff, voff);
        match flag & 7 {
            0..=3 => {
                let pl = (((flag & 3) as usize) << 8) + r.u(1)? as usize;
                cc = r.u(1)?;
                let start = r.p;
                r.p += 3 + 1; // tfm width, dm
                w = r.u(1)?;
                h = r.u(1)?;
                hoff = r.s(1)?;
                voff = r.s(1)?;
                end = start + pl;
            }
            7 => {
                let pl = r.u(4)? as usize;
                cc = r.u(4)?;
                let start = r.p;
                r.p += 4 + 4 + 4; // tfm width, dx, dy
                w = r.u(4)?;
                h = r.u(4)?;
                hoff = r.s(4)?;
                voff = r.s(4)?;
                end = start + pl;
            }
            _ => {
                let pl = (((flag & 3) as usize) << 16) + r.u(2)? as usize;
                cc = r.u(1)?;
                let start = r.p;
                r.p += 3 + 2; // tfm width, dm
                w = r.u(2)?;
                h = r.u(2)?;
                hoff = r.s(2)?;
                voff = r.s(2)?;
                end = start + pl;
            }
        }
        let raster = d.get(r.p..end)?;
        r.p = end;
        let bits = if w == 0 || h == 0 { Vec::new() } else { decode(raster, dyn_f as u8, turn_on, w as usize, h as usize)? };
        if (cc as usize) < 256 {
            glyphs[cc as usize] = Some(Glyph { w, h, hoff, voff, bits });
        }
    }
    Some(glyphs)
}

/// Decodes a glyph's raster into rows of bits, padded to bytes.
fn decode(raster: &[u8], dyn_f: u8, turn_on: bool, w: usize, h: usize) -> Option<Vec<u8>> {
    let row_bytes = w.div_ceil(8);
    let mut out = vec![0u8; row_bytes * h];
    let set = |out: &mut Vec<u8>, row: usize, col: usize| out[row * row_bytes + col / 8] |= 0x80 >> (col % 8);
    if dyn_f == 14 {
        // a plain bitmap, without padding between rows
        for i in 0..w * h {
            if raster.get(i / 8)? & (0x80 >> (i % 8)) != 0 {
                set(&mut out, i / w, i % w);
            }
        }
        return Some(out);
    }
    let dyn_f = dyn_f as u32;
    let mut nyb = 0usize; // index of the next nybble
    let get_nyb = |nyb: &mut usize| -> Option<u32> {
        let b = *raster.get(*nyb / 2)?;
        let v = if (*nyb).is_multiple_of(2) { b >> 4 } else { b & 15 };
        *nyb += 1;
        Some(v as u32)
    };
    fn packed(get: &dyn Fn(&mut usize) -> Option<u32>, nyb: &mut usize, dyn_f: u32, repeat: &mut u32) -> Option<u32> {
        let i = get(nyb)?;
        if i == 0 {
            let mut j = 0;
            let mut v;
            loop {
                v = get(nyb)?;
                j += 1;
                if v != 0 {
                    break;
                }
            }
            for _ in 0..j {
                v = v * 16 + get(nyb)?;
            }
            Some(v - 15 + (13 - dyn_f) * 16 + dyn_f)
        } else if i <= dyn_f {
            Some(i)
        } else if i < 14 {
            Some((i - dyn_f - 1) * 16 + get(nyb)? + dyn_f + 1)
        } else {
            *repeat = if i == 14 { packed(get, nyb, dyn_f, repeat)? } else { 1 };
            packed(get, nyb, dyn_f, repeat)
        }
    }
    let mut row = vec![false; w];
    let mut col = 0usize;
    let mut rows_done = 0usize;
    let mut color = turn_on;
    let mut repeat = 0u32;
    while rows_done < h {
        let mut count = packed(&get_nyb, &mut nyb, dyn_f, &mut repeat)? as usize;
        while count > 0 && rows_done < h {
            let n = count.min(w - col);
            row[col..col + n].fill(color);
            col += n;
            count -= n;
            if col == w {
                for _ in 0..=repeat {
                    if rows_done < h {
                        for (c, &b) in row.iter().enumerate() {
                            if b {
                                set(&mut out, rows_done, c);
                            }
                        }
                        rows_done += 1;
                    }
                }
                repeat = 0;
                col = 0;
            }
        }
        color = !color;
    }
    Some(out)
}

/// The PK file for `name` at `dpi`: from the TeX installation's file index,
/// from the cache, or made by `mktexpk` (once; the result is cached).
pub fn find_pk(finder: &crate::files::FileFinder, name: &str, dpi: i32, base: i32, mode: &str) -> Option<PathBuf> {
    let file = format!("{name}.{dpi}pk");
    if let Some(p) = finder.find(&file, "", "fonts/pk") {
        return Some(p);
    }
    let cached = crate::files::cache_base().map(|b| b.join("pk").join(mode).join(&file));
    if let Some(c) = &cached {
        if c.is_file() {
            return Some(c.clone());
        }
    }
    // A font mktexpk could not make is not tried again.
    let failed = cached.as_ref().map(|c| c.with_extension(format!("{dpi}pk.none")));
    if failed.as_ref().is_some_and(|f| f.is_file()) {
        return None;
    }
    let made = make_pk(name, dpi, base, mode);
    if made.is_none() {
        if let Some(f) = &failed {
            if let Some(dir) = f.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(f, b"");
        }
    }
    let made = made?;
    if let Some(c) = &cached {
        if let Some(dir) = c.parent() {
            let _ = std::fs::create_dir_all(dir);
            let tmp = c.with_extension(format!("{}.tmp", std::process::id()));
            if std::fs::copy(&made, &tmp).is_ok() {
                let _ = std::fs::rename(&tmp, c);
                return Some(c.clone());
            }
        }
    }
    Some(made)
}

fn make_pk(name: &str, dpi: i32, base: i32, mode: &str) -> Option<PathBuf> {
    let out = std::process::Command::new("mktexpk")
        .args(["--mfmode", mode, "--bdpi", &base.to_string(), "--mag", &format!("{}+{}/{base}", dpi / base, dpi % base), "--dpi", &dpi.to_string(), name])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    let made = PathBuf::from(String::from_utf8_lossy(&out.stdout).lines().last()?.trim());
    made.is_file().then_some(made)
}

#[cfg(test)]
mod tests {
    use super::parse;

    /// A PK file with the given character packets.
    fn pk(packets: &[&[u8]]) -> Vec<u8> {
        let mut d = vec![247, 89, 0];
        d.extend_from_slice(&[0; 16]); // design size, checksum, hppp, vppp
        for p in packets {
            d.extend_from_slice(p);
        }
        d.push(245);
        d
    }

    #[test]
    fn reads_bitmap_and_run_length_glyphs() {
        // 'A': a 3x2 plain bitmap (dyn_f 14), rows 101 and 010.
        let bitmap: &[u8] = &[0xE0, 9, 65, 0, 0, 0, 0, 3, 2, 0, 1, 0b1010_1000];
        // 'B': 2x2, all black as one run of 4 (dyn_f 4, starting black).
        let runs: &[u8] = &[0x48, 9, 66, 0, 0, 0, 0, 2, 2, 0, 0, 0x40];
        // A special (xxx1) and a no-op between them are skipped.
        let glyphs = parse(&pk(&[bitmap, &[240, 2, b'h', b'i', 246], runs])).unwrap();
        let a = glyphs[65].as_ref().unwrap();
        assert_eq!((a.w, a.h, a.hoff, a.voff), (3, 2, 0, 1));
        assert_eq!(a.bits, [0b1010_0000, 0b0100_0000]);
        let b = glyphs[66].as_ref().unwrap();
        assert_eq!(b.bits, [0b1100_0000, 0b1100_0000]);
        assert!(glyphs[67].is_none());
    }

    #[test]
    fn rejects_bad_files() {
        assert!(parse(b"not pk").is_none());
        // A packet that runs past the end of the file.
        assert!(parse(&pk(&[&[0xE0, 200, 65, 0, 0, 0, 0, 3, 2, 0, 1]])).is_none());
        // A postamble opcode in the wrong place.
        assert!(parse(&pk(&[&[248]])).is_none());
    }
}

