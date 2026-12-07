//! Serde helpers that write large flat vectors as one byte string, so a
//! format file loads them with a copy instead of element-by-element decoding.
//! Use as `#[serde(with = "crate::rawvec")]` on a `Vec<T: Raw>` field.

use serde::de::{Deserializer, Error, Visitor};
use serde::Serializer;
use std::marker::PhantomData;

pub trait Raw: Sized + Copy {
    const SIZE: usize;
    fn put(self, out: &mut Vec<u8>);
    fn get(b: &[u8]) -> Self;
}

macro_rules! raw_int {
    ($($t:ty),*) => {$(
        impl Raw for $t {
            const SIZE: usize = std::mem::size_of::<$t>();
            #[inline]
            fn put(self, out: &mut Vec<u8>) {
                out.extend_from_slice(&self.to_le_bytes());
            }
            #[inline]
            fn get(b: &[u8]) -> Self {
                <$t>::from_le_bytes(b.try_into().unwrap())
            }
        }
    )*};
}
raw_int!(u8, u16, u32, i32, u64);

impl Raw for usize {
    const SIZE: usize = 8;
    fn put(self, out: &mut Vec<u8>) {
        (self as u64).put(out)
    }
    fn get(b: &[u8]) -> Self {
        u64::get(b) as usize
    }
}

// eqtb glue: assignments went through trap_zero_glue, so own_spec need not be kept.
impl Raw for crate::node::Glue {
    const SIZE: usize = 14;
    fn put(self, out: &mut Vec<u8>) {
        self.width.put(out);
        self.stretch.put(out);
        self.shrink.put(out);
        out.push(self.stretch_order);
        out.push(self.shrink_order);
    }
    fn get(b: &[u8]) -> Self {
        crate::node::Glue { width: i32::get(&b[0..4]), stretch: i32::get(&b[4..8]), shrink: i32::get(&b[8..12]), stretch_order: b[12], shrink_order: b[13], own_spec: false }
    }
}

pub fn serialize<T: Raw, S: Serializer>(v: &[T], s: S) -> Result<S::Ok, S::Error> {
    let mut out = Vec::with_capacity(v.len() * T::SIZE);
    for &x in v {
        x.put(&mut out);
    }
    s.serialize_bytes(&out)
}

pub fn decode<T: Raw>(b: &[u8]) -> Option<Vec<T>> {
    if !b.len().is_multiple_of(T::SIZE) {
        return None;
    }
    Some(b.chunks_exact(T::SIZE).map(T::get).collect())
}

struct V<T>(PhantomData<T>);

impl<'de, T: Raw> Visitor<'de> for V<T> {
    type Value = Vec<T>;
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a byte string")
    }
    fn visit_bytes<E: Error>(self, b: &[u8]) -> Result<Vec<T>, E> {
        decode(b).ok_or_else(|| E::custom("bad length"))
    }
    fn visit_byte_buf<E: Error>(self, b: Vec<u8>) -> Result<Vec<T>, E> {
        self.visit_bytes(&b)
    }
}

pub fn deserialize<'de, T: Raw, D: Deserializer<'de>>(d: D) -> Result<Vec<T>, D::Error> {
    d.deserialize_bytes(V(PhantomData))
}

/// The same for an `Option<Vec<T>>`.
pub mod opt {
    use super::*;
    pub fn serialize<T: Raw, S: Serializer>(v: &Option<Vec<T>>, s: S) -> Result<S::Ok, S::Error> {
        match v {
            None => s.serialize_none(),
            Some(v) => s.serialize_some(&Wrap(v)),
        }
    }
    struct Wrap<'a, T>(&'a [T]);
    impl<T: Raw> serde::Serialize for Wrap<'_, T> {
        fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
            super::serialize(self.0, s)
        }
    }
    #[derive(serde::Deserialize)]
    struct Un<T: Raw>(#[serde(with = "super")] Vec<T>);
    pub fn deserialize<'de, T: Raw, D: Deserializer<'de>>(d: D) -> Result<Option<Vec<T>>, D::Error> {
        Ok(<Option<Un<T>> as serde::Deserialize>::deserialize(d)?.map(|u| u.0))
    }
}

/// A list of byte strings (the names in the hash table).
pub mod names {
    use super::*;
    pub fn serialize<S: Serializer>(v: &[Vec<u8>], s: S) -> Result<S::Ok, S::Error> {
        let mut out = Vec::new();
        for n in v {
            (n.len() as u32).put(&mut out);
            out.extend_from_slice(n);
        }
        s.serialize_bytes(&out)
    }
    struct N;
    impl<'de> Visitor<'de> for N {
        type Value = Vec<Vec<u8>>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a byte string")
        }
        fn visit_bytes<E: Error>(self, b: &[u8]) -> Result<Vec<Vec<u8>>, E> {
            let mut v = Vec::new();
            let mut p = 0;
            while p < b.len() {
                let n = u32::get(b.get(p..p + 4).ok_or_else(|| E::custom("bad name"))?) as usize;
                p += 4;
                v.push(b.get(p..p + n).ok_or_else(|| E::custom("bad name"))?.to_vec());
                p += n;
            }
            Ok(v)
        }
        fn visit_byte_buf<E: Error>(self, b: Vec<u8>) -> Result<Vec<Vec<u8>>, E> {
            self.visit_bytes(&b)
        }
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Vec<u8>>, D::Error> {
        d.deserialize_bytes(N)
    }
}

/// Fixed-size arrays longer than serde's built-in 32.
pub mod array {
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer, const N: usize>(v: &[i32; N], s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(v.iter())
    }
    pub fn deserialize<'de, D: Deserializer<'de>, const N: usize>(d: D) -> Result<[i32; N], D::Error> {
        let v = Vec::<i32>::deserialize(d)?;
        v.try_into().map_err(|_| serde::de::Error::custom("wrong array length"))
    }
}

impl Raw for crate::tfm::CharInfo {
    const SIZE: usize = 6;
    fn put(self, out: &mut Vec<u8>) {
        out.extend_from_slice(&[self.width_index, self.height_index, self.depth_index, self.italic_index, self.tag, self.remainder]);
    }
    fn get(b: &[u8]) -> Self {
        crate::tfm::CharInfo { width_index: b[0], height_index: b[1], depth_index: b[2], italic_index: b[3], tag: b[4], remainder: b[5] }
    }
}

impl Raw for crate::tfm::LigKern {
    const SIZE: usize = 4;
    fn put(self, out: &mut Vec<u8>) {
        out.extend_from_slice(&[self.skip, self.next, self.op, self.rem]);
    }
    fn get(b: &[u8]) -> Self {
        crate::tfm::LigKern { skip: b[0], next: b[1], op: b[2], rem: b[3] }
    }
}

impl Raw for [u8; 4] {
    const SIZE: usize = 4;
    fn put(self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self);
    }
    fn get(b: &[u8]) -> Self {
        [b[0], b[1], b[2], b[3]]
    }
}
