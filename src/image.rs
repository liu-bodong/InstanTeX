//! Images for \pdfximage: PNG and JPEG files are read here and embedded
//! as image XObjects (pdftex.web's `read_image` and `scale_image`).

use crate::arith::{Scaled, NULL_FLAG};
use std::path::Path;

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub enum ImageData {
    /// JPEG data, embedded as is with /DCTDecode.
    Jpeg { data: Vec<u8>, components: u8 },
    /// PNG pixel data, re-encoded for PDF: `data` is zlib-compressed, with the
    /// PNG predictors when `predictor` is set.
    Png { data: Vec<u8>, colorspace: String, bpc: u8, colors: u8, predictor: bool, smask: Option<Vec<u8>>, palette: Option<Vec<u8>> },
    /// A page of a PDF file, embedded as a form XObject: the whole file, the
    /// page (from 1), its box in PDF units and its rotation.
    Pdf { data: std::rc::Rc<Vec<u8>>, page: i32, bbox: [f64; 4], rotate: i64, group: bool },
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct Image {
    pub width: Scaled,
    pub height: Scaled,
    pub depth: Scaled,
    pub px_width: u32,
    pub px_height: u32,
    pub pages: i32,
    pub colordepth: i32,
    pub attr: Option<Vec<u8>>,
    /// The bounding box for \pdfximagebbox (a PDF's chosen box, else 0 0 width height).
    pub bbox: [Scaled; 4],
    /// The file name, as found.
    pub name: String,
    pub data: ImageData,
}

const ONE_HUNDRED_INCH: i64 = 473628672;

/// pdfTeX's `ext_xn_over_d`: x*n/d rounded.
fn xn_over_d(x: i64, n: i64, d: i64) -> Scaled {
    let r = (x * n) as f64 / d as f64;
    r.round() as Scaled
}

fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

impl Image {
    /// Reads an image; `pdf_box` is the box to use for a PDF page and
    /// `warn` gets pdfTeX's warnings.
    #[allow(clippy::too_many_arguments)]
    pub fn read(path: &Path, page: i32, pdf_box: &str, max_minor: i32, attr: Option<Vec<u8>>, w: Scaled, h: Scaled, d: Scaled, default_res: i32, warn: &mut dyn FnMut(String)) -> Result<Image, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("cannot read image file: {e}"))?;
        if bytes.starts_with(b"%PDF") || bytes.windows(5).take(1024).any(|x| x == b"%PDF-") {
            return Self::read_pdf(bytes, page, pdf_box, max_minor, attr, w, h, d, warn);
        }
        let (px_w, px_h, xr, yr, colordepth, data) = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            read_png(&bytes)?
        } else if bytes.starts_with(&[0xFF, 0xD8]) {
            read_jpeg(&bytes)?
        } else {
            return Err("unknown graphics file format".into());
        };
        let mut im = Image { width: w, height: h, depth: d, px_width: px_w, px_height: px_h, pages: 1, colordepth, attr, bbox: [0; 4], name: String::new(), data };
        im.scale(xr, yr, default_res);
        im.bbox = [0, 0, im.width, im.height + im.depth];
        Ok(im)
    }

    #[allow(clippy::too_many_arguments)]
    fn read_pdf(bytes: Vec<u8>, page: i32, pdf_box: &str, max_minor: i32, attr: Option<Vec<u8>>, w: Scaled, h: Scaled, d: Scaled, warn: &mut dyn FnMut(String)) -> Result<Image, String> {
        let (pages, bbox, rotate, (major, minor), group) = crate::pdfread::page_info(&bytes, page, pdf_box)?;
        // `max_minor` is negative when \pdfinclusionerrorlevel silences the check.
        if max_minor >= 0 && (major > 1 || minor as i32 > max_minor) {
            warn(format!("PDF inclusion: found PDF version <{major}.{minor}>, but at most version <1.{max_minor}> allowed"));
        }
        // writeimg.c's `bp2int` of pdftoepdf.cc's single-precision origin and size.
        let sp = |x: f64| ((x as f32) as f64 * 65781.76).round() as Scaled;
        let (ox, bw) = if bbox[2] > bbox[0] { (bbox[0], bbox[2] - bbox[0]) } else { (bbox[2], bbox[0] - bbox[2]) };
        let (oy, bh) = if bbox[3] > bbox[1] { (bbox[1], bbox[3] - bbox[1]) } else { (bbox[3], bbox[1] - bbox[3]) };
        let (ox, oy, bw, bh) = (sp(ox), sp(oy), sp(bw), sp(bh));
        let (x, y) = if rotate % 180 == 90 { (bh, bw) } else { (bw, bh) };
        let mut im = Image {
            width: w,
            height: h,
            depth: d,
            px_width: 0,
            px_height: 0,
            pages,
            colordepth: 0,
            attr,
            // \pdfximagebbox: the origin, and the origin plus the size.
            bbox: [ox, oy, ox + bw, oy + bh],
            name: String::new(),
            data: ImageData::Pdf { data: std::rc::Rc::new(bytes), page: page.max(1), bbox, rotate, group },
        };
        im.scale_to(x as i64, y as i64);
        Ok(im)
    }

    /// pdfTeX's `scale_image` for an image whose natural size is `x` by `y`.
    fn scale_to(&mut self, x: i64, y: i64) {
        let running = |v: Scaled| v == NULL_FLAG;
        if x <= 0 || y <= 0 {
            for v in [&mut self.width, &mut self.height, &mut self.depth] {
                if running(*v) {
                    *v = 0;
                }
            }
            return;
        }
        let (wv, hv) = (x as Scaled, y as Scaled);
        self.fit(wv, hv, x, y);
    }

    /// pdfTeX's `scale_image`.
    fn scale(&mut self, mut xr: i32, mut yr: i32, default_res: i32) {
        let (x, y) = (self.px_width as i64, self.px_height as i64);
        if xr > 65535 || yr > 65535 {
            xr = 0;
            yr = 0;
        }
        if (xr != 0 || yr != 0) && (x * 65536 / 4736287 >= xr as i64 || y * 65536 / 4736287 >= yr as i64) {
            xr = 0;
            yr = 0;
        }
        let dr = default_res.clamp(0, 65535);
        if dr > 0 && (xr == 0 || yr == 0) {
            xr = dr;
            yr = dr;
        }
        let running = |v: Scaled| v == NULL_FLAG;
        let (mut wv, mut hv) = (0, 0);
        if running(self.width) && running(self.height) {
            if xr > 0 && yr > 0 {
                wv = xn_over_d(ONE_HUNDRED_INCH, x, 100 * xr as i64);
                hv = xn_over_d(ONE_HUNDRED_INCH, y, 100 * yr as i64);
            } else {
                wv = xn_over_d(ONE_HUNDRED_INCH, x, 7200);
                hv = xn_over_d(ONE_HUNDRED_INCH, y, 7200);
            }
        }
        self.fit(wv, hv, x, y);
    }

    /// The end of `scale_image`: fills in the running dimensions from the
    /// natural size `wv` by `hv`, keeping the aspect ratio `x`:`y`.
    fn fit(&mut self, wv: Scaled, hv: Scaled, x: i64, y: i64) {
        let running = |v: Scaled| v == NULL_FLAG;
        if running(self.width) && running(self.height) && running(self.depth) {
            self.width = wv;
            self.height = hv;
            self.depth = 0;
        } else if running(self.width) {
            if running(self.height) {
                self.width = xn_over_d(hv as i64, x, y);
                self.height = hv - self.depth;
            } else if running(self.depth) {
                self.width = xn_over_d(self.height as i64, x, y);
                self.depth = 0;
            } else {
                self.width = xn_over_d((self.height + self.depth) as i64, x, y);
            }
        } else if running(self.height) && running(self.depth) {
            self.height = xn_over_d(self.width as i64, y, x);
            self.depth = 0;
        } else if running(self.height) {
            self.height = xn_over_d(self.width as i64, y, x) - self.depth;
        } else if running(self.depth) {
            self.depth = 0;
        }
    }
}

type Read = (u32, u32, i32, i32, i32, ImageData);

fn read_jpeg(b: &[u8]) -> Result<Read, String> {
    let mut i = 2;
    let (mut xr, mut yr) = (0, 0);
    while b.len().saturating_sub(i) >= 4 {
        if b[i] != 0xFF {
            i += 1;
            continue;
        }
        let m = b[i + 1];
        if m == 0xD8 || m == 0x01 || (0xD0..=0xD7).contains(&m) || m == 0xFF {
            i += if m == 0xFF { 1 } else { 2 };
            continue;
        }
        let len = u16::from_be_bytes([b[i + 2], b[i + 3]]) as usize;
        if len < 2 {
            return Err("reading JPEG image failed (bad segment length)".into());
        }
        let Some(next) = i.checked_add(2).and_then(|v| v.checked_add(len)) else {
            return Err("reading JPEG image failed (segment length overflow)".into());
        };
        let seg = &b[i + 4..next.min(b.len())];
        if m == 0xE0 && seg.starts_with(b"JFIF\0") && seg.len() >= 12 {
            let units = seg[7];
            let (dx, dy) = (u16::from_be_bytes([seg[8], seg[9]]) as i32, u16::from_be_bytes([seg[10], seg[11]]) as i32);
            match units {
                1 => {
                    xr = dx;
                    yr = dy;
                }
                2 => {
                    xr = (dx as f64 * 2.54).round() as i32;
                    yr = (dy as f64 * 2.54).round() as i32;
                }
                _ => {}
            }
        }
        if matches!(m, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF) && seg.len() >= 6 {
            let bpc = seg[0];
            let h = u16::from_be_bytes([seg[1], seg[2]]) as u32;
            let w = u16::from_be_bytes([seg[3], seg[4]]) as u32;
            let comps = seg[5];
            return Ok((w, h, xr, yr, bpc as i32, ImageData::Jpeg { data: b.to_vec(), components: comps }));
        }
        i = next;
    }
    Err("reading JPEG image failed (no marker found)".into())
}

/// Undoes PNG's per-row filters: `h` rows of `stride` bytes, with `bpp` bytes per pixel (at least 1).
fn unfilter(raw: &[u8], h: usize, stride: usize, bpp: usize) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(h * stride);
    let mut prev = vec![0u8; stride];
    let mut pos = 0;
    for _ in 0..h {
        if pos + 1 + stride > raw.len() {
            return Err("reading PNG image failed (short data)".into());
        }
        let f = raw[pos];
        let mut line = raw[pos + 1..pos + 1 + stride].to_vec();
        pos += 1 + stride;
        for x in 0..stride {
            let a = if x >= bpp { line[x - bpp] as i32 } else { 0 };
            let up = prev[x] as i32;
            let c = if x >= bpp { prev[x - bpp] as i32 } else { 0 };
            let v = match f {
                1 => a,
                2 => up,
                3 => (a + up) / 2,
                4 => {
                    let p = a + up - c;
                    let (pa, pb, pc) = ((p - a).abs(), (p - up).abs(), (p - c).abs());
                    if pa <= pb && pa <= pc {
                        a
                    } else if pb <= pc {
                        up
                    } else {
                        c
                    }
                }
                _ => 0,
            };
            line[x] = (line[x] as i32 + v) as u8;
        }
        out.extend_from_slice(&line);
        prev = line;
    }
    Ok(out)
}

fn read_png(b: &[u8]) -> Result<Read, String> {
    let mut i = 8;
    let (mut w, mut h, mut bpc, mut ctype, mut interlace) = (0u32, 0u32, 8u8, 0u8, 0u8);
    let mut idat = Vec::new();
    let mut palette = None;
    let mut trns: Option<Vec<u8>> = None;
    let (mut xr, mut yr) = (0, 0);
    while b.len().saturating_sub(i) >= 8 {
        let len = be32(&b[i..]) as usize;
        let Some(data_end) = i.checked_add(8).and_then(|v| v.checked_add(len)) else {
            return Err("reading PNG image failed (chunk length overflow)".into());
        };
        if data_end > b.len() {
            return Err("reading PNG image failed (truncated chunk)".into());
        }
        let Some(next) = data_end.checked_add(4) else {
            return Err("reading PNG image failed (chunk length overflow)".into());
        };
        let typ = &b[i + 4..i + 8];
        let d = &b[i + 8..data_end];
        match typ {
            b"IHDR" if d.len() >= 13 => {
                w = be32(d);
                h = be32(&d[4..]);
                bpc = d[8];
                ctype = d[9];
                interlace = d[12];
            }
            b"PLTE" => palette = Some(d.to_vec()),
            b"tRNS" => trns = Some(d.to_vec()),
            b"IDAT" => idat.extend_from_slice(d),
            b"pHYs" if d.len() >= 9 && d[8] == 1 => {
                xr = (be32(d) as f64 * 0.0254).round() as i32;
                yr = (be32(&d[4..]) as f64 * 0.0254).round() as i32;
            }
            b"IEND" => break,
            _ => {}
        }
        i = next;
    }
    if w == 0 || h == 0 {
        return Err("reading PNG image failed".into());
    }
    let has_alpha = ctype == 4 || ctype == 6;
    let colors: u8 = match ctype {
        0 | 4 => 1,
        2 | 6 => 3,
        3 => 1,
        _ => 1,
    };
    let colorspace = match ctype {
        0 | 4 => "/DeviceGray".to_string(),
        3 => {
            let p = palette.as_deref().unwrap_or(&[]);
            let hival = (p.len() / 3).max(1) - 1;
            format!("[/Indexed /DeviceRGB {} <{}>]", hival, p.iter().map(|c| format!("{c:02X}")).collect::<String>())
        }
        _ => "/DeviceRGB".to_string(),
    };
    let trns = trns.filter(|t| !t.is_empty() && !has_alpha);
    if !has_alpha && trns.is_none() && interlace == 0 {
        // the IDAT stream is valid PDF data with PNG predictors
        let data = ImageData::Png { data: idat, colorspace, bpc, colors, predictor: true, smask: None, palette };
        return Ok((w, h, xr, yr, bpc as i32, data));
    }
    if interlace != 0 {
        return Err("interlaced PNG images are not supported yet".into());
    }
    let mut raw = Vec::new();
    {
        use std::io::Read as _;
        let mut z = flate2::read::ZlibDecoder::new(&idat[..]);
        z.read_to_end(&mut raw).map_err(|_| "reading PNG image failed (bad data)".to_string())?;
    }
    let chans = colors as usize + has_alpha as usize;
    let bits = chans * bpc as usize;
    let stride = (w as usize * bits).div_ceil(8);
    let pixels = unfilter(&raw, h as usize, stride, bits.div_ceil(8))?;
    let mut color = Vec::with_capacity(w as usize * h as usize * colors as usize);
    let mut alpha = Vec::with_capacity(w as usize * h as usize);
    let (mut bpc, mut colors, mut colorspace, mut palette) = (bpc, colors, colorspace, palette);
    if let Some(t) = trns {
        // pdfTeX turns tRNS transparency into an alpha channel (libpng's
        // png_set_tRNS_to_alpha), which also expands palettes and depths below 8 bits.
        let sample = |row: &[u8], i: usize| -> u16 {
            match bpc {
                16 => u16::from_be_bytes([row[2 * i], row[2 * i + 1]]),
                8 => row[i] as u16,
                b => {
                    let per = 8 / b as usize;
                    let byte = row[i / per];
                    let shift = 8 - b as usize * (i % per + 1);
                    ((byte >> shift) & ((1u8 << b) - 1)) as u16
                }
            }
        };
        let wide = bpc == 16;
        let scale = |v: u16| -> u16 {
            match bpc {
                1 => v * 255,
                2 => v * 85,
                4 => v * 17,
                _ => v,
            }
        };
        let push = |out: &mut Vec<u8>, v: u16| {
            if wide {
                out.extend_from_slice(&v.to_be_bytes());
            } else {
                out.push(v as u8);
            }
        };
        let key = |i: usize| -> u16 { t.get(2 * i..2 * i + 2).map_or(u16::MAX, |b| u16::from_be_bytes([b[0], b[1]])) };
        let opaque = if wide { 0xFFFF } else { 0xFF };
        for row in pixels.chunks(stride) {
            for x in 0..w as usize {
                match ctype {
                    3 => {
                        let idx = sample(row, x) as usize;
                        let p = palette.as_deref().unwrap_or(&[]);
                        color.extend_from_slice(p.get(3 * idx..3 * idx + 3).unwrap_or(&[0, 0, 0]));
                        alpha.push(t.get(idx).copied().unwrap_or(255));
                    }
                    0 => {
                        let v = sample(row, x);
                        push(&mut color, scale(v));
                        push(&mut alpha, if v == key(0) { 0 } else { opaque });
                    }
                    _ => {
                        let rgb: Vec<u16> = (0..3).map(|c| sample(row, 3 * x + c)).collect();
                        for &v in &rgb {
                            push(&mut color, v);
                        }
                        let clear = rgb.iter().enumerate().all(|(c, &v)| v == key(c));
                        push(&mut alpha, if clear { 0 } else { opaque });
                    }
                }
            }
        }
        if ctype == 3 {
            colors = 3;
            colorspace = "/DeviceRGB".to_string();
            palette = None;
        }
        if bpc < 8 {
            bpc = 8;
        }
    } else {
        // Split off the alpha channel.
        let bps = (bpc as usize / 8).max(1);
        for px in pixels.chunks(chans * bps) {
            color.extend_from_slice(&px[..colors as usize * bps]);
            alpha.extend_from_slice(&px[colors as usize * bps..]);
        }
    }
    let z = |d: &[u8]| {
        use std::io::Write as _;
        let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        let _ = e.write_all(d);
        e.finish().unwrap_or_default()
    };
    let data = ImageData::Png { data: z(&color), colorspace, bpc, colors, predictor: false, smask: Some(z(&alpha)), palette };
    Ok((w, h, xr, yr, bpc as i32, data))
}

#[cfg(test)]
mod tests {
    use super::{read_jpeg, read_png};

    #[test]
    fn jpeg_rejects_segment_length_less_than_two() {
        assert!(read_jpeg(&[0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x00]).is_err());
        assert!(read_jpeg(&[0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x01]).is_err());
        assert!(read_jpeg(&[0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x00]).is_err());
    }

    /// A PNG file made of the given chunks after IHDR, with unfiltered rows.
    fn png(w: u32, h: u32, bpc: u8, ctype: u8, rows: &[&[u8]], extra: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
        use std::io::Write as _;
        let chunk = |out: &mut Vec<u8>, t: &[u8], d: &[u8]| {
            out.extend_from_slice(&(d.len() as u32).to_be_bytes());
            out.extend_from_slice(t);
            out.extend_from_slice(d);
            out.extend_from_slice(&[0; 4]);
        };
        let mut f = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut ihdr = w.to_be_bytes().to_vec();
        ihdr.extend_from_slice(&h.to_be_bytes());
        ihdr.extend_from_slice(&[bpc, ctype, 0, 0, 0]);
        chunk(&mut f, b"IHDR", &ihdr);
        for (t, d) in extra {
            chunk(&mut f, &t[..], d);
        }
        let mut raw = Vec::new();
        for r in rows {
            raw.push(0);
            raw.extend_from_slice(r);
        }
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        z.write_all(&raw).unwrap();
        chunk(&mut f, b"IDAT", &z.finish().unwrap());
        chunk(&mut f, b"IEND", &[]);
        f
    }

    fn inflate(d: &[u8]) -> Vec<u8> {
        use std::io::Read as _;
        let mut out = Vec::new();
        flate2::read::ZlibDecoder::new(d).read_to_end(&mut out).unwrap();
        out
    }

    /// tRNS transparency becomes an alpha channel (a soft mask), as libpng's
    /// png_set_tRNS_to_alpha does for pdfTeX.
    #[test]
    fn png_trns_becomes_soft_mask() {
        // A palette image: index 0 is fully transparent, index 1 half, 2 opaque.
        let f = png(3, 1, 8, 3, &[&[0, 1, 2]], &[(b"PLTE", &[255, 0, 0, 0, 255, 0, 0, 0, 255]), (b"tRNS", &[0, 128])]);
        let (_, _, _, _, bpc, data) = read_png(&f).unwrap();
        let super::ImageData::Png { data, colorspace, colors, smask, palette, .. } = data else { panic!() };
        assert_eq!((bpc, colors, colorspace.as_str(), palette), (8, 3, "/DeviceRGB", None));
        assert_eq!(inflate(&data), [255, 0, 0, 0, 255, 0, 0, 0, 255]);
        assert_eq!(inflate(&smask.unwrap()), [0, 128, 255]);

        // A 2-bit grey image whose key colour (3, white) is transparent.
        let f = png(4, 1, 2, 0, &[&[0b00_01_10_11]], &[(b"tRNS", &[0, 3])]);
        let (_, _, _, _, _, data) = read_png(&f).unwrap();
        let super::ImageData::Png { data, bpc, smask, .. } = data else { panic!() };
        assert_eq!(bpc, 8);
        assert_eq!(inflate(&data), [0, 85, 170, 255]);
        assert_eq!(inflate(&smask.unwrap()), [255, 255, 255, 0]);

        // An RGB image whose key colour (white) is transparent.
        let f = png(2, 1, 8, 2, &[&[255, 255, 255, 1, 2, 3]], &[(b"tRNS", &[0, 255, 0, 255, 0, 255])]);
        let (_, _, _, _, _, data) = read_png(&f).unwrap();
        let super::ImageData::Png { data, smask, .. } = data else { panic!() };
        assert_eq!(inflate(&data), [255, 255, 255, 1, 2, 3]);
        assert_eq!(inflate(&smask.unwrap()), [0, 255]);

        // Without tRNS an opaque image is copied with its PNG predictors.
        let f = png(2, 1, 8, 2, &[&[255, 255, 255, 1, 2, 3]], &[]);
        let (_, _, _, _, _, data) = read_png(&f).unwrap();
        let super::ImageData::Png { predictor, smask, .. } = data else { panic!() };
        assert!(predictor && smask.is_none());
    }

    #[test]
    fn png_rejects_malformed_chunk_length() {
        let mut bad_hdr = b"\x89PNG\r\n\x1a\n".to_vec();
        bad_hdr.extend_from_slice(&u32::MAX.to_be_bytes());
        bad_hdr.extend_from_slice(b"IHDR");
        assert!(read_png(&bad_hdr).is_err());

        let mut bad_after_ihdr = b"\x89PNG\r\n\x1a\n".to_vec();
        bad_after_ihdr.extend_from_slice(&13u32.to_be_bytes());
        bad_after_ihdr.extend_from_slice(b"IHDR");
        bad_after_ihdr.extend_from_slice(&[0, 0, 0, 1, 0, 0, 0, 1, 8, 2, 0, 0, 0]);
        bad_after_ihdr.extend_from_slice(&[0, 0, 0, 0]);
        bad_after_ihdr.extend_from_slice(&u32::MAX.to_be_bytes());
        bad_after_ihdr.extend_from_slice(b"IDAT");
        assert!(read_png(&bad_after_ihdr).is_err());
    }
}

