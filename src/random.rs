//! MetaPost's random number generator as used by pdfTeX
//! (\pdfuniformdeviate, \pdfnormaldeviate; pdftex.web part 7a).

const FRACTION_HALF: i32 = 0o1000000000;
const FRACTION_ONE: i32 = 0o2000000000;
const FRACTION_FOUR: i32 = 0o10000000000;
const EL_GORDO: i32 = 0o17777777777;

#[derive(serde::Serialize, serde::Deserialize, Clone)]
pub struct Randoms {
    #[serde(with = "crate::rawvec::array")]
    randoms: [i32; 55],
    j: usize,
}

fn halfp(x: i32) -> i32 {
    ((x as u32) >> 1) as i32
}

pub fn make_frac(mut p: i32, mut q: i32) -> i32 {
    let mut negative = false;
    if p < 0 {
        p = -p;
        negative = true;
    }
    if q <= 0 {
        q = -q;
        negative = !negative;
    }
    if q == 0 {
        return if negative { -EL_GORDO } else { EL_GORDO };
    }
    let n = p / q;
    p %= q;
    if n >= 8 {
        return if negative { -EL_GORDO } else { EL_GORDO };
    }
    let n = (n - 1) * FRACTION_ONE;
    let mut f: i32 = 1;
    loop {
        let be_careful = p - q;
        p = be_careful + p;
        if p >= 0 {
            f = f + f + 1;
        } else {
            f += f;
            p += q;
        }
        if f >= FRACTION_ONE {
            break;
        }
    }
    let be_careful = p - q;
    if be_careful + p >= 0 {
        f += 1;
    }
    if negative { -(f + n) } else { f + n }
}

pub fn take_frac(mut q: i32, mut f: i32) -> i32 {
    let mut negative = false;
    if f < 0 {
        f = -f;
        negative = true;
    }
    if q < 0 {
        q = -q;
        negative = !negative;
    }
    let mut n;
    if f < FRACTION_ONE {
        n = 0;
    } else {
        n = f / FRACTION_ONE;
        f %= FRACTION_ONE;
        if q <= EL_GORDO / n {
            n *= q;
        } else {
            n = EL_GORDO;
        }
    }
    f += FRACTION_ONE;
    let mut p: i32 = FRACTION_HALF;
    if q < FRACTION_FOUR {
        loop {
            p = if f & 1 != 0 { halfp(p + q) } else { halfp(p) };
            f = halfp(f);
            if f == 1 {
                break;
            }
        }
    } else {
        loop {
            p = if f & 1 != 0 { p + halfp(q - p) } else { halfp(p) };
            f = halfp(f);
            if f == 1 {
                break;
            }
        }
    }
    let be_careful = n.wrapping_sub(EL_GORDO);
    if be_careful.wrapping_add(p) > 0 {
        n = EL_GORDO - p;
    }
    if negative { -(n + p) } else { n + p }
}

const SPEC_LOG: [i32; 29] = [
    0, 93032640, 38612034, 17922280, 8662214, 4261238, 2113709, 1052693, 525315, 262400, 131136, 65552, 32772, 16385, 8192, 4096, 2048, 1024, 512, 256, 128, 64, 32, 16, 8, 4, 2, 1, 1,
];

/// `m_log` for positive `x` (the caller never passes anything else).
fn m_log(mut x: i32) -> i32 {
    if x <= 0 {
        return 0;
    }
    let mut y: i32 = 1302456956 + 4 - 100;
    let mut z: i32 = 27595 + 6553600;
    while x < FRACTION_FOUR {
        x += x;
        y -= 93032639;
        z -= 48782;
    }
    y += z / 65536;
    let mut k: usize = 2;
    while x > FRACTION_FOUR + 4 {
        let mut z = ((x - 1) / (1 << k)) + 1;
        while x < FRACTION_FOUR + z {
            z = halfp(z + 1);
            k += 1;
        }
        y += SPEC_LOG[k];
        x -= z;
    }
    y / 8
}

fn ab_vs_cd(mut a: i32, mut b: i32, mut c: i32, mut d: i32) -> i32 {
    if a < 0 {
        a = -a;
        b = -b;
    }
    if c < 0 {
        c = -c;
        d = -d;
    }
    if d <= 0 {
        if b >= 0 {
            return if (a == 0 || b == 0) && (c == 0 || d == 0) { 0 } else { 1 };
        }
        if d == 0 {
            return if a == 0 { 0 } else { -1 };
        }
        let q = a;
        a = c;
        c = q;
        let q = -b;
        b = -d;
        d = q;
    } else if b <= 0 {
        if b < 0 && a > 0 {
            return -1;
        }
        return if c == 0 { 0 } else { -1 };
    }
    loop {
        let q = a / d;
        let r = c / b;
        if q != r {
            return if q > r { 1 } else { -1 };
        }
        let q = a % d;
        let r = c % b;
        if r == 0 {
            return if q == 0 { 0 } else { 1 };
        }
        if q == 0 {
            return -1;
        }
        a = b;
        b = q;
        c = d;
        d = r;
    }
}

impl Randoms {
    pub fn new(seed: i32) -> Randoms {
        let mut r = Randoms { randoms: [0; 55], j: 0 };
        r.init(seed);
        r
    }

    fn new_randoms(&mut self) {
        for k in 0..24 {
            let mut x = self.randoms[k] - self.randoms[k + 31];
            if x < 0 {
                x += FRACTION_ONE;
            }
            self.randoms[k] = x;
        }
        for k in 24..55 {
            let mut x = self.randoms[k] - self.randoms[k - 24];
            if x < 0 {
                x += FRACTION_ONE;
            }
            self.randoms[k] = x;
        }
        self.j = 54;
    }

    pub fn init(&mut self, seed: i32) {
        let mut j = seed.wrapping_abs();
        while j >= FRACTION_ONE {
            j = halfp(j);
        }
        let mut k: i32 = 1;
        for i in 0..55 {
            let jj = k;
            k = j - k;
            j = jj;
            if k < 0 {
                k += FRACTION_ONE;
            }
            self.randoms[(i * 21) % 55] = j;
        }
        self.new_randoms();
        self.new_randoms();
        self.new_randoms();
    }

    fn next(&mut self) -> i32 {
        if self.j == 0 {
            self.new_randoms();
        } else {
            self.j -= 1;
        }
        self.randoms[self.j]
    }

    pub fn unif_rand(&mut self, x: i32) -> i32 {
        let r = self.next();
        let y = take_frac(x.wrapping_abs(), r);
        if y == x.wrapping_abs() {
            0
        } else if x > 0 {
            y
        } else {
            -y
        }
    }

    pub fn norm_rand(&mut self) -> i32 {
        loop {
            let (mut x, mut u);
            loop {
                let r = self.next();
                x = take_frac(112429, r - FRACTION_HALF);
                u = self.next();
                if x.abs() < u {
                    break;
                }
            }
            x = make_frac(x, u);
            let l = 139548960 - m_log(u);
            if ab_vs_cd(1024, l, x, x) >= 0 {
                return x;
            }
        }
    }
}

/// MD5 (RFC 1321), for \pdfmdfivesum.
pub fn md5(data: &[u8]) -> [u8; 16] {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    let k: Vec<u32> = (0..64).map(|i| ((i as f64 + 1.0).sin().abs() * 4294967296.0) as u32).collect();
    let (mut a0, mut b0, mut c0, mut d0) = (0x67452301u32, 0xefcdab89u32, 0x98badcfeu32, 0x10325476u32);
    let mut msg = data.to_vec();
    let bitlen = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bitlen.to_le_bytes());
    for chunk in msg.chunks(64) {
        let m: Vec<u32> = chunk.chunks(4).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]])).collect();
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let f = f.wrapping_add(a).wrapping_add(k[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f.rotate_left(S[i]));
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }
    let mut out = [0u8; 16];
    out[..4].copy_from_slice(&a0.to_le_bytes());
    out[4..8].copy_from_slice(&b0.to_le_bytes());
    out[8..12].copy_from_slice(&c0.to_le_bytes());
    out[12..].copy_from_slice(&d0.to_le_bytes());
    out
}
