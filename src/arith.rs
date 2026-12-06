//! Fixed-point arithmetic exactly as in TeX (tex.web §99–§109).

pub type Scaled = i32;

pub const UNITY: Scaled = 0x10000;
pub const TWO: Scaled = 0x20000;
pub const INF_BAD: i32 = 10000;
pub const INF_PENALTY: i32 = 10000;
pub const EJECT_PENALTY: i32 = -10000;
pub const MAX_DIMEN: Scaled = 0x3FFF_FFFF;
pub const NULL_FLAG: Scaled = -0x4000_0000;
pub const AWFUL_BAD: i32 = 0x3FFF_FFFF;

#[inline]
pub fn half(x: i32) -> i32 {
    if x & 1 != 0 {
        (x + 1).div_euclid(2)
    } else {
        x / 2
    }
}

/// Converts the decimal fraction `.d0 d1 ... d(k-1)` into a scaled value.
pub fn round_decimals(digits: &[u8]) -> Scaled {
    let mut a: i32 = 0;
    for &d in digits.iter().rev() {
        a = (a + d as i32 * TWO) / 10;
    }
    (a + 1) / 2
}

pub fn print_scaled(out: &mut String, s: Scaled) {
    let mut s = s as i64;
    if s < 0 {
        out.push('-');
        s = -s;
    }
    out.push_str(&(s / UNITY as i64).to_string());
    out.push('.');
    s = 10 * (s % UNITY as i64) + 5;
    let mut delta: i64 = 10;
    loop {
        if delta > UNITY as i64 {
            s += 0o100000 - 50000;
        }
        out.push((b'0' + (s / UNITY as i64) as u8) as char);
        s = 10 * (s % UNITY as i64);
        delta *= 10;
        if s <= delta {
            break;
        }
    }
}

pub fn scaled_str(s: Scaled) -> String {
    let mut o = String::new();
    print_scaled(&mut o, s);
    o
}

/// Computes `n*x + y`, flagging overflow beyond `max_answer`.
pub fn mult_and_add(mut n: i32, mut x: i32, y: i32, max_answer: i32, err: &mut bool) -> i32 {
    if n < 0 {
        x = -x;
        n = -n;
    }
    if n == 0 {
        return y;
    }
    if x <= (max_answer - y) / n && -x <= (max_answer + y) / n {
        n * x + y
    } else {
        *err = true;
        0
    }
}

pub fn nx_plus_y(n: i32, x: i32, y: i32, err: &mut bool) -> i32 {
    mult_and_add(n, x, y, 0o7777777777, err)
}

pub fn mult_integers(n: i32, x: i32, err: &mut bool) -> i32 {
    mult_and_add(n, x, 0, 0o17777777777, err)
}

/// x div n with TeX's truncation toward zero; returns (quotient, remainder).
pub fn x_over_n(x: Scaled, n: i32, err: &mut bool) -> (Scaled, Scaled) {
    if n == 0 {
        *err = true;
        return (0, x);
    }
    let (mut x, mut n) = (x, n);
    let mut negative = false;
    if n < 0 {
        x = -x;
        n = -n;
        negative = true;
    }
    let (q, r) = if x >= 0 {
        (x / n, x % n)
    } else {
        (-((-x) / n), -((-x) % n))
    };
    if negative {
        (q, -r)
    } else {
        (q, r)
    }
}

/// x*n/d with a 64-bit intermediate, matching TeX's result; returns (q, remainder).
/// pdfTeX's `round_xn_over_d`: x*n/d, rounded.
pub fn round_xn_over_d(x: Scaled, n: i32, d: i32) -> Scaled {
    let neg = (x < 0) != (n < 0);
    let a = (x as i64).abs() * (n as i64).abs();
    let d = d as i64;
    let mut u = a / d;
    if 2 * (a % d) >= d {
        u += 1;
    }
    (if neg { -u } else { u }) as Scaled
}

pub fn xn_over_d(x: Scaled, n: i32, d: i32, err: &mut bool) -> (Scaled, Scaled) {
    let positive = x >= 0;
    let xa = (x as i64).abs();
    let t = (xa % 0o100000) * n as i64;
    let mut u = (xa / 0o100000) * n as i64 + (t / 0o100000);
    let v = (u % d as i64) * 0o100000 + (t % 0o100000);
    let q;
    let r;
    if u / d as i64 >= 0o100000 {
        *err = true;
        q = 0;
        r = 0;
    } else {
        u = 0o100000 * (u / d as i64) + (v / d as i64);
        q = u;
        r = v % d as i64;
    }
    if positive {
        (q as i32, r as i32)
    } else {
        (-(q as i32), -(r as i32))
    }
}

/// TeX's approximation of 100(t/s)^3.
pub fn badness(t: Scaled, s: Scaled) -> i32 {
    if t == 0 {
        return 0;
    }
    if s <= 0 {
        return INF_BAD;
    }
    let r: i32 = if t <= 7_230_584 {
        (t * 297) / s
    } else if s >= 1_663_497 {
        t / (s / 297)
    } else {
        t
    };
    if r > 1290 {
        INF_BAD
    } else {
        ((r * r * r) as i64 + 0o400000) as i32 >> 18
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scaled_printing() {
        assert_eq!(scaled_str(UNITY), "1.0");
        assert_eq!(scaled_str(-UNITY / 2), "-0.5");
        assert_eq!(scaled_str(218453), "3.33333");
        assert_eq!(scaled_str(0x3FFFFFFF), "16383.99998");
    }
    #[test]
    fn badness_values() {
        assert_eq!(badness(0, 100), 0);
        assert_eq!(badness(100, 100), 100);
        assert_eq!(badness(200, 100), 800);
        assert_eq!(badness(10, 0), INF_BAD);
    }
}
