//! TeX font metric files, loaded and scaled exactly as TeX does (tex.web §539–§582).

use crate::arith::Scaled;

pub const NON_CHAR: u16 = 256;
pub const NON_ADDRESS: usize = usize::MAX;

pub const NO_TAG: u8 = 0;
pub const LIG_TAG: u8 = 1;
pub const LIST_TAG: u8 = 2;
pub const EXT_TAG: u8 = 3;

pub const STOP_FLAG: u8 = 128;
pub const KERN_FLAG: u8 = 128;

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default)]
pub struct CharInfo {
    pub width_index: u8,
    pub height_index: u8,
    pub depth_index: u8,
    pub italic_index: u8,
    pub tag: u8,
    pub remainder: u8,
}

impl CharInfo {
    pub fn exists(&self) -> bool {
        self.width_index > 0
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug)]
pub struct LigKern {
    pub skip: u8,
    pub next: u8,
    pub op: u8,
    pub rem: u8,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct Font {
    /// File name as given to `\font` (without `.tfm`).
    pub name: Vec<u8>,
    pub area: Vec<u8>,
    pub check: [u8; 4],
    pub size: Scaled,
    pub dsize: Scaled,
    pub bc: u16,
    pub ec: u16,
    #[serde(with = "crate::rawvec")]
    pub info: Vec<CharInfo>,
    #[serde(with = "crate::rawvec")]
    pub width: Vec<Scaled>,
    #[serde(with = "crate::rawvec")]
    pub height: Vec<Scaled>,
    #[serde(with = "crate::rawvec")]
    pub depth: Vec<Scaled>,
    #[serde(with = "crate::rawvec")]
    pub italic: Vec<Scaled>,
    #[serde(with = "crate::rawvec")]
    pub lig_kern: Vec<LigKern>,
    #[serde(with = "crate::rawvec")]
    pub kern: Vec<Scaled>,
    #[serde(with = "crate::rawvec")]
    pub exten: Vec<[u8; 4]>,
    /// `params[k]` is `\fontdimen k`; index 0 unused.
    #[serde(with = "crate::rawvec")]
    pub params: Vec<Scaled>,
    pub hyphen_char: i32,
    pub skew_char: i32,
    pub bchar_label: usize,
    pub bchar: u16,
    pub false_bchar: u16,
    /// The frozen control sequence identifying this font; its text is the
    /// name of the control sequence last used to define it (for `\showbox`).
    pub id_cs: u32,
    pub used: bool,
    /// pdfTeX's per-character codes (\lpcode, \rpcode, \efcode, \knbscode,
    /// \stbscode, \shbscode, \knbccode, \knaccode), indexed by `PDF_CODE_*`.
    pub pdf_codes: [Option<Vec<i32>>; 8],
    /// A \letterspacefont: the font whose glyphs are drawn, shifted right by the amount.
    pub letterspace: Option<(usize, Scaled)>,
    /// The virtual font's packets, loaded when the PDF is written.
    #[serde(skip)]
    pub vf: Option<std::sync::Arc<crate::vf::Vf>>,
    /// pdfTeX's font expansion (\pdffontexpand).
    pub ex: Expansion,
}

/// pdfTeX's per-font expansion data. Font numbers are 0 (the null font) when unset.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default)]
pub struct Expansion {
    /// `pdf_font_step`, `pdf_font_auto_expand`.
    pub step: i32,
    pub auto: bool,
    /// The fonts expanded by the stretch and shrink limits (`pdf_font_stretch`, `pdf_font_shrink`).
    pub stretch: usize,
    pub shrink: usize,
    /// `pdf_font_expand_ratio`: how much this font is expanded, in thousandths.
    pub ratio: i32,
    /// `pdf_font_blink`: the base font of an expanded font.
    pub blink: usize,
    /// `pdf_font_elink`: the expanded versions of a base font.
    pub elink: Vec<usize>,
}

pub const LP_CODE: usize = 0;
pub const RP_CODE: usize = 1;
pub const EF_CODE: usize = 2;
pub const KN_BS_CODE: usize = 3;
pub const ST_BS_CODE: usize = 4;
pub const SH_BS_CODE: usize = 5;
pub const KN_BC_CODE: usize = 6;
pub const KN_AC_CODE: usize = 7;

impl Font {
    pub fn null_font() -> Font {
        Font {
            name: b"nullfont".to_vec(),
            area: Vec::new(),
            check: [0; 4],
            size: 0,
            dsize: 0,
            bc: 1,
            ec: 0,
            info: Vec::new(),
            width: vec![0],
            height: vec![0],
            depth: vec![0],
            italic: vec![0],
            lig_kern: Vec::new(),
            kern: Vec::new(),
            exten: Vec::new(),
            params: vec![0; 8],
            hyphen_char: b'-' as i32,
            skew_char: -1,
            bchar_label: NON_ADDRESS,
            bchar: NON_CHAR,
            false_bchar: NON_CHAR,
            id_cs: 0,
            used: false,
            pdf_codes: Default::default(),
            letterspace: None,
            vf: None,
            ex: Expansion::default(),
        }
    }

    #[inline]
    pub fn char_info(&self, c: u16) -> CharInfo {
        if c < self.bc || c > self.ec {
            CharInfo::default()
        } else {
            self.info[(c - self.bc) as usize]
        }
    }
    #[inline]
    pub fn char_exists(&self, c: u16) -> bool {
        self.char_info(c).exists()
    }
    #[inline]
    pub fn char_width(&self, c: u16) -> Scaled {
        self.width[self.char_info(c).width_index as usize]
    }
    #[inline]
    pub fn char_height(&self, c: u16) -> Scaled {
        self.height[self.char_info(c).height_index as usize]
    }
    #[inline]
    pub fn char_depth(&self, c: u16) -> Scaled {
        self.depth[self.char_info(c).depth_index as usize]
    }
    #[inline]
    pub fn char_italic(&self, c: u16) -> Scaled {
        self.italic[self.char_info(c).italic_index as usize]
    }
    /// Maps a pdfTeX `assign_font_int` code (2..11, minus 5 and 6) to a `pdf_codes` index.
    pub fn pdf_code_index(n: u32) -> Option<usize> {
        Some(match n {
            2 => LP_CODE,
            3 => RP_CODE,
            4 => EF_CODE,
            7 => KN_BS_CODE,
            8 => ST_BS_CODE,
            9 => SH_BS_CODE,
            10 => KN_BC_CODE,
            11 => KN_AC_CODE,
            _ => return None,
        })
    }
    pub fn get_pdf_code(&self, k: usize, c: usize) -> i32 {
        match &self.pdf_codes[k] {
            Some(a) => a[c & 255],
            None if k == EF_CODE => 1000,
            None => 0,
        }
    }
    pub fn set_pdf_code(&mut self, k: usize, c: usize, v: i32) {
        let (lo, def) = if k == EF_CODE { (0, 1000) } else { (-1000, 0) };
        let a = self.pdf_codes[k].get_or_insert_with(|| vec![def; 256]);
        a[c & 255] = v.clamp(lo, 1000);
    }
    /// pdfTeX's `get_tag_code`.
    pub fn get_tag_code(&self, c: u16) -> i32 {
        if !self.char_exists(c) {
            return -1;
        }
        match self.char_info(c).tag {
            LIG_TAG => 1,
            LIST_TAG => 2,
            EXT_TAG => 4,
            _ => 0,
        }
    }
    /// pdfTeX's `set_tag_code`: a negative value removes the given tags.
    pub fn set_tag_code(&mut self, c: u16, i: i32) {
        if !self.char_exists(c) {
            return;
        }
        let fixed = i.clamp(-7, 0).abs();
        let idx = (c - self.bc) as usize;
        let t = self.info[idx].tag;
        if (fixed & 4 != 0 && t == EXT_TAG) || (fixed & 2 != 0 && t == LIST_TAG) || (fixed & 1 != 0 && t == LIG_TAG) {
            self.info[idx].tag = NO_TAG;
        }
    }
    /// pdfTeX's `test_no_ligatures`.
    pub fn test_no_ligatures(&self) -> i32 {
        if self.info.iter().any(|ci| ci.exists() && ci.tag & 1 == 1) {
            0
        } else {
            1
        }
    }
    /// pdfTeX's `set_no_ligatures`.
    pub fn set_no_ligatures(&mut self) {
        for ci in self.info.iter_mut() {
            if ci.exists() && ci.tag == LIG_TAG {
                ci.tag = NO_TAG;
            }
        }
    }
    pub fn param(&self, k: usize) -> Scaled {
        self.params.get(k).copied().unwrap_or(0)
    }
    /// Start of the lig/kern program for a character with `LIG_TAG`.
    pub fn lig_kern_start(&self, ci: CharInfo) -> usize {
        let k = ci.remainder as usize;
        let Some(&lk) = self.lig_kern.get(k) else {
            return NON_ADDRESS;
        };
        if lk.skip > STOP_FLAG {
            let restart = 256 * lk.op as usize + lk.rem as usize;
            if restart < self.lig_kern.len() { restart } else { NON_ADDRESS }
        } else {
            k
        }
    }
    /// pdfTeX's `get_kern`: the font kern between `lc` and `rc`, or 0.
    pub fn get_kern(&self, lc: u16, rc: u16) -> Scaled {
        let ci = self.char_info(lc);
        if ci.tag != LIG_TAG {
            return 0;
        }
        let mut k = self.lig_kern_start(ci);
        loop {
            let Some(&j) = self.lig_kern.get(k) else { return 0 };
            if j.next as u16 == rc && j.skip <= STOP_FLAG && j.op >= KERN_FLAG {
                return self.kern_value(j);
            }
            if j.skip == 0 {
                k += 1;
            } else {
                if j.skip >= STOP_FLAG {
                    return 0;
                }
                k += j.skip as usize + 1;
            }
        }
    }
    pub fn kern_value(&self, lk: LigKern) -> Scaled {
        let idx = 256 * (lk.op.saturating_sub(KERN_FLAG) as usize) + lk.rem as usize;
        self.kern.get(idx).copied().unwrap_or(0)
    }
}

#[derive(Debug)]
pub struct TfmError(pub &'static str);

/// Reads a TFM file at size `s` (`s > 0`: at size; `s < 0`: scaled `-s`/1000; `s == -1000`: design size).
pub fn read_tfm(data: &[u8], s: Scaled) -> Result<Font, TfmError> {
    let bad = |m| TfmError(m);
    let hw = |i: usize| -> Result<u16, TfmError> {
        if i + 1 >= data.len() {
            return Err(TfmError("truncated"));
        }
        let v = ((data[i] as u16) << 8) | data[i + 1] as u16;
        if v > 0x7fff {
            return Err(TfmError("bad header"));
        }
        Ok(v)
    };
    let lf = hw(0)? as usize;
    let lh = hw(2)? as usize;
    let bc0 = hw(4)?;
    let ec0 = hw(6)?;
    let (bc, ec) = if bc0 > ec0 + 1 || ec0 > 255 {
        return Err(bad("bad char range"));
    } else if bc0 > 255 {
        (1, 0)
    } else {
        (bc0, ec0)
    };
    let nw = hw(8)? as usize;
    let nh = hw(10)? as usize;
    let nd = hw(12)? as usize;
    let ni = hw(14)? as usize;
    let nl = hw(16)? as usize;
    let nk = hw(18)? as usize;
    let ne = hw(20)? as usize;
    let np = hw(22)? as usize;
    let nc = (ec as i32 - bc as i32 + 1).max(0) as usize;
    if lf != 6 + lh + nc + nw + nh + nd + ni + nl + nk + ne + np {
        return Err(bad("length mismatch"));
    }
    if nw == 0 || nh == 0 || nd == 0 || ni == 0 {
        return Err(bad("empty tables"));
    }
    if data.len() < 4 * lf {
        return Err(bad("truncated"));
    }
    let word = |w: usize| -> [u8; 4] {
        let i = 4 * w;
        [data[i], data[i + 1], data[i + 2], data[i + 3]]
    };
    if lh < 2 {
        return Err(bad("header too short"));
    }
    let check = word(6);
    let dsw = word(7);
    if dsw[0] > 127 {
        return Err(bad("bad design size"));
    }
    let mut z: i32 = (dsw[0] as i32) * 0x10000 + (dsw[1] as i32) * 0x100 + dsw[2] as i32;
    z = z * 16 + (dsw[3] as i32 >> 4);
    if z < UNITY_TFM {
        return Err(bad("design size too small"));
    }
    let dsize = z;
    if s != -1000 {
        if s >= 0 {
            z = s;
        } else {
            let Some(scale) = s.checked_neg() else {
                return Err(bad("bad scaled size"));
            };
            let mut e = false;
            z = crate::arith::xn_over_d(z, scale, 1000, &mut e).0;
            if e {
                return Err(bad("bad scaled size"));
            }
        }
    }
    if z < 0 || z >= 0o1000000000 {
        return Err(bad("bad scaled size"));
    }
    let size = z;

    let ci_base = 6 + lh;
    let mut info = Vec::with_capacity(nc);
    for k in 0..nc {
        let w = word(ci_base + k);
        let ci = CharInfo {
            width_index: w[0],
            height_index: w[1] >> 4,
            depth_index: w[1] & 15,
            italic_index: w[2] >> 2,
            tag: w[2] & 3,
            remainder: w[3],
        };
        if ci.width_index as usize >= nw
            || ci.height_index as usize >= nh
            || ci.depth_index as usize >= nd
            || ci.italic_index as usize >= ni
        {
            return Err(bad("bad char_info index"));
        }
        match ci.tag {
            LIG_TAG if ci.remainder as usize >= nl => return Err(bad("bad lig_tag remainder")),
            LIST_TAG if (ci.remainder as u16) < bc || (ci.remainder as u16) > ec => {
                return Err(bad("bad list_tag remainder"));
            }
            EXT_TAG if ci.remainder as usize >= ne => return Err(bad("bad ext_tag remainder")),
            _ => {}
        }
        info.push(ci);
    }
    // Scaling (§571–§572).
    let mut zz = z;
    let mut alpha: i32 = 16;
    while zz >= 0o40000000 {
        zz /= 2;
        alpha += alpha;
    }
    let beta: i32 = 256 / alpha;
    if beta == 0 {
        return Err(bad("bad scaled size"));
    }
    let alpha = alpha * zz;
    let store_scaled = |w: [u8; 4]| -> Result<Scaled, TfmError> {
        let (a, b, c, d) = (w[0] as i32, w[1] as i32, w[2] as i32, w[3] as i32);
        let sw = (((d * zz) / 256 + c * zz) / 256 + b * zz) / beta;
        if a == 0 {
            Ok(sw)
        } else if a == 255 {
            Ok(sw - alpha)
        } else {
            Err(TfmError("bad fix_word"))
        }
    };
    let mut base = ci_base + nc;
    let mut read_table = |n: usize| -> Result<Vec<Scaled>, TfmError> {
        let mut v = Vec::with_capacity(n);
        for k in 0..n {
            v.push(store_scaled(word(base + k))?);
        }
        base += n;
        Ok(v)
    };
    let width = read_table(nw)?;
    let height = read_table(nh)?;
    let depth = read_table(nd)?;
    let italic = read_table(ni)?;
    if width[0] != 0 || height[0] != 0 || depth[0] != 0 || italic[0] != 0 {
        return Err(bad("nonzero first entry"));
    }
    let lk_base = base;
    let mut lig_kern = Vec::with_capacity(nl);
    let mut bch_label: usize = 0o77777;
    let mut bchar: u16 = 256;
    for k in 0..nl {
        let w = word(lk_base + k);
        lig_kern.push(LigKern { skip: w[0], next: w[1], op: w[2], rem: w[3] });
        if w[0] > STOP_FLAG {
            if 256 * w[2] as usize + w[3] as usize >= nl {
                return Err(bad("bad lig/kern restart"));
            }
            if w[0] == 255 && k == 0 {
                bchar = w[1] as u16;
            }
        } else if w[2] >= KERN_FLAG {
            if 256 * (w[2] as usize - 128) + w[3] as usize >= nk {
                return Err(bad("bad kern index"));
            }
        }
        if k == nl - 1 && w[0] == 255 {
            bch_label = 256 * w[2] as usize + w[3] as usize;
        }
    }
    let mut kb = lk_base + nl;
    let mut kern = Vec::with_capacity(nk);
    for _ in 0..nk {
        kern.push(store_scaled(word(kb))?);
        kb += 1;
    }
    let mut exten = Vec::with_capacity(ne);
    for _ in 0..ne {
        exten.push(word(kb));
        kb += 1;
    }
    let mut params = vec![0; np.max(7) + 1];
    for k in 1..=np {
        let w = word(kb);
        kb += 1;
        if k == 1 {
            let mut sw = w[0] as i32;
            if sw > 127 {
                sw -= 256;
            }
            sw = sw * 0o400 + w[1] as i32;
            sw = sw * 0o400 + w[2] as i32;
            params[1] = sw * 0o20 + (w[3] as i32 >> 4);
        } else {
            params[k] = store_scaled(w)?;
        }
    }
    let bchar_label = if bch_label < nl { bch_label } else { NON_ADDRESS };
    let mut font = Font {
        name: Vec::new(),
        area: Vec::new(),
        check,
        size,
        dsize,
        bc,
        ec,
        info,
        width,
        height,
        depth,
        italic,
        lig_kern,
        kern,
        exten,
        params,
        hyphen_char: 0,
        skew_char: 0,
        bchar_label,
        bchar,
        false_bchar: bchar,
        id_cs: 0,
        used: false,
            pdf_codes: Default::default(),
            letterspace: None,
            vf: None,
        ex: Expansion::default(),
    };
    if bchar <= font.ec && bchar >= font.bc && font.char_exists(bchar) {
        font.false_bchar = NON_CHAR;
    }
    Ok(font)
}

const UNITY_TFM: i32 = 0o4000000 >> 4; // 1.0 as a fix_word >> 4

#[cfg(test)]
mod tests {
    use super::{read_tfm, CharInfo, Font, EXT_TAG, KERN_FLAG, LIG_TAG, LIST_TAG, NON_ADDRESS, STOP_FLAG};

    fn minimal_tfm() -> Vec<u8> {
        let mut d = Vec::with_capacity(64);
        // lf=16, lh=2, bc=65, ec=65, nw=2, nh=1, nd=1, ni=1, nl=1, nk=1, ne=0, np=0
        for h in [16u16, 2, 65, 65, 2, 1, 1, 1, 1, 1, 0, 0] {
            d.extend_from_slice(&h.to_be_bytes());
        }
        d.extend_from_slice(&[0, 0, 0, 0]); // word 6: checksum
        d.extend_from_slice(&[0x00, 0xA0, 0x00, 0x00]); // word 7: design size 10pt
        d.extend_from_slice(&[1, 0, 0, 0]); // word 8: char_info['A']
        d.extend_from_slice(&[0, 0, 0, 0]); // word 9: width[0]
        d.extend_from_slice(&[0, 0x80, 0, 0]); // word 10: width[1]
        d.extend_from_slice(&[0, 0, 0, 0]); // word 11: height[0]
        d.extend_from_slice(&[0, 0, 0, 0]); // word 12: depth[0]
        d.extend_from_slice(&[0, 0, 0, 0]); // word 13: italic[0]
        d.extend_from_slice(&[STOP_FLAG, 65, KERN_FLAG, 0]); // word 14: lig_kern[0]
        d.extend_from_slice(&[0, 0, 0, 0]); // word 15: kern[0]
        d
    }

    #[test]
    fn rejects_scaled_size_at_or_above_2048pt() {
        let d = minimal_tfm();
        assert!(read_tfm(&d, -1000).is_ok());
        assert!(read_tfm(&d, 0o1000000000).is_err());
        assert!(read_tfm(&d, -300_000).is_err());
        assert!(read_tfm(&d, i32::MIN).is_err());
    }

    #[test]
    fn rejects_out_of_range_table_indices() {
        let base = minimal_tfm();
        // width_index >= nw (2)
        let mut d = base.clone();
        d[32] = 2;
        assert!(read_tfm(&d, -1000).is_err());

        // height_index >= nh (1)
        let mut d = base.clone();
        d[33] = 1 << 4;
        assert!(read_tfm(&d, -1000).is_err());

        // depth_index >= nd (1)
        let mut d = base.clone();
        d[33] = 1;
        assert!(read_tfm(&d, -1000).is_err());

        // italic_index >= ni (1)
        let mut d = base.clone();
        d[34] = 1 << 2;
        assert!(read_tfm(&d, -1000).is_err());

        // LIG_TAG remainder >= nl (1)
        let mut d = base.clone();
        d[34] = LIG_TAG;
        d[35] = 1;
        assert!(read_tfm(&d, -1000).is_err());

        // LIST_TAG remainder outside [bc, ec] ([65, 65])
        let mut d = base.clone();
        d[34] = LIST_TAG;
        d[35] = 64;
        assert!(read_tfm(&d, -1000).is_err());

        // EXT_TAG remainder >= ne (0)
        let mut d = base.clone();
        d[34] = EXT_TAG;
        d[35] = 0;
        assert!(read_tfm(&d, -1000).is_err());

        // lig_kern kern index >= nk (1)
        let mut d = base.clone();
        d[59] = 1;
        assert!(read_tfm(&d, -1000).is_err());

        // lig_kern_start guard on empty lig_kern table
        assert_eq!(Font::null_font().lig_kern_start(CharInfo::default()), NON_ADDRESS);
    }

    #[test]
    fn reads_cmr10_if_available() {
        let p = "/usr/share/texlive/texmf-dist/fonts/tfm/public/cm/cmr10.tfm";
        if let Ok(d) = std::fs::read(p) {
            let f = read_tfm(&d, -1000).unwrap();
            assert_eq!(f.dsize, 10 * 65536);
            assert_eq!(crate::arith::scaled_str(f.char_width(b'A' as u16)), "7.50002");
            assert_eq!(crate::arith::scaled_str(f.param(2)), "3.33333");
        }
    }
}

