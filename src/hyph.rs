//! Liang hyphenation: \patterns, \hyphenation and word hyphenation (tex.web §919–§966).

use crate::cmd::*;
use crate::engine::Engine;
use crate::eqtb::int;
use crate::fxhash::FxHashMap as HashMap;
use std::rc::Rc;

/// Liang patterns for one language as a trie over lowercase letter codes
/// (0 stands for the word boundary `.`). Nodes are numbered from 0, the root.
/// \patterns builds it in nested form; it is stored flat, so that a format
/// with many languages loads with a few copies.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
#[serde(from = "FlatTrie", into = "FlatTrie")]
pub struct Trie {
    /// Children of each node, sorted by letter, while patterns are added.
    build: Option<Vec<Vec<(u16, u32)>>>,
    /// Digits of the pattern ending at each node (len = depth + 1), if any.
    build_digits: Vec<Option<Box<[u8]>>>,
    flat: FlatTrie,
}

/// A trie in flat arrays: node `n`'s children are `letters[first[n]..first[n + 1]]`
/// (sorted) and the same range of `targets`; its digits are
/// `digits[dfirst[n]..dfirst[n + 1]]`, empty if no pattern ends there.
#[derive(serde::Serialize, serde::Deserialize, Clone, Default, Debug)]
pub struct FlatTrie {
    #[serde(with = "crate::rawvec")]
    first: Vec<u32>,
    #[serde(with = "crate::rawvec")]
    letters: Vec<u16>,
    #[serde(with = "crate::rawvec")]
    targets: Vec<u32>,
    #[serde(with = "crate::rawvec")]
    dfirst: Vec<u32>,
    #[serde(with = "crate::rawvec")]
    digits: Vec<u8>,
}

impl From<FlatTrie> for Trie {
    fn from(flat: FlatTrie) -> Trie {
        Trie { build: None, build_digits: Vec::new(), flat }
    }
}

impl From<Trie> for FlatTrie {
    fn from(t: Trie) -> FlatTrie {
        let Some(children) = t.build else { return t.flat };
        let mut f = FlatTrie::default();
        for (ch, d) in children.iter().zip(&t.build_digits) {
            f.first.push(f.letters.len() as u32);
            f.letters.extend(ch.iter().map(|e| e.0));
            f.targets.extend(ch.iter().map(|e| e.1));
            f.dfirst.push(f.digits.len() as u32);
            f.digits.extend_from_slice(d.as_deref().unwrap_or(&[]));
        }
        f.first.push(f.letters.len() as u32);
        f.dfirst.push(f.digits.len() as u32);
        f
    }
}

impl Default for Trie {
    fn default() -> Trie {
        Trie::new()
    }
}

impl Trie {
    fn new() -> Trie {
        Trie { build: Some(vec![Vec::new()]), build_digits: vec![None], flat: FlatTrie::default() }
    }
    /// Inserts a pattern; returns true if it was already present.
    fn insert(&mut self, letters: &[u16], digits: Vec<u8>) -> bool {
        if self.build.is_none() {
            // Back to nested form (patterns added after a format was loaded).
            let f = std::mem::take(&mut self.flat);
            let nodes = f.first.len().saturating_sub(1);
            self.build = Some((0..nodes).map(|n| (f.first[n] as usize..f.first[n + 1] as usize).map(|i| (f.letters[i], f.targets[i])).collect()).collect());
            self.build_digits = (0..nodes).map(|n| {
                let d = &f.digits[f.dfirst[n] as usize..f.dfirst[n + 1] as usize];
                (!d.is_empty()).then(|| d.into())
            }).collect();
        }
        let children = self.build.as_mut().unwrap();
        let mut n = 0usize;
        for &c in letters {
            n = match children[n].binary_search_by_key(&c, |e| e.0) {
                Ok(i) => children[n][i].1 as usize,
                Err(i) => {
                    children.push(Vec::new());
                    self.build_digits.push(None);
                    let id = (children.len() - 1) as u32;
                    children[n].insert(i, (c, id));
                    id as usize
                }
            };
        }
        self.build_digits[n].replace(digits.into_boxed_slice()).is_some()
    }
    #[inline]
    fn child(&self, n: usize, c: u16) -> Option<usize> {
        if let Some(children) = &self.build {
            let ch = &children[n];
            return ch.binary_search_by_key(&c, |e| e.0).ok().map(|i| ch[i].1 as usize);
        }
        let f = &self.flat;
        let (a, b) = (f.first[n] as usize, f.first[n + 1] as usize);
        let ls = &f.letters[a..b];
        let i = if ls.len() <= 8 { ls.iter().position(|&l| l == c) } else { ls.binary_search(&c).ok() };
        i.map(|i| f.targets[a + i] as usize)
    }
    /// The digits of the pattern that ends at node `n`.
    #[inline]
    fn digits(&self, n: usize) -> Option<&[u8]> {
        if self.build.is_some() {
            return self.build_digits[n].as_deref();
        }
        let f = &self.flat;
        let d = &f.digits[f.dfirst[n] as usize..f.dfirst[n + 1] as usize];
        (!d.is_empty()).then_some(d)
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Default, Debug)]
pub struct HyphData {
    pub patterns: HashMap<u8, Trie>,
    /// (language, word) -> hyphen positions
    pub exceptions: HashMap<(u8, Vec<u16>), Vec<usize>>,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Default, Debug)]
pub struct Hyphenator {
    pub data: Rc<HyphData>,
}

impl Hyphenator {
    pub fn new() -> Hyphenator {
        Hyphenator::default()
    }

    pub fn has_patterns(&self, lang: u8) -> bool {
        self.data.patterns.contains_key(&lang)
    }

    /// Computes `hyf[0..=hn]` for the word `hc[1..=hn]` (§923).
    /// Returns None if the language has no patterns and the word is no exception.
    pub fn hyphenate_word(&self, lang: u8, hc: &[u16], hn: usize, l_hyf: usize, r_hyf: usize) -> Option<Vec<u8>> {
        let mut hyf = vec![0u8; hn + 2];
        let word: Vec<u16> = hc[1..=hn].to_vec();
        if let Some(pos) = self.data.exceptions.get(&(lang, word)) {
            for &p in pos {
                if p <= hn {
                    hyf[p] = 1;
                }
            }
        } else {
            let trie = self.data.patterns.get(&lang)?;
            let mut w = [0u16; 68];
            w[1..=hn].copy_from_slice(&hc[1..=hn]);
            let wlen = hn + 2;
            let last = (hn as isize - r_hyf as isize + 1).max(-1);
            if last >= 0 {
                for j in 0..=(last as usize) {
                    let mut n = 0usize;
                    for k in j..wlen {
                        match trie.child(n, w[k]) {
                            Some(c) => n = c,
                            None => break,
                        }
                        if let Some(d) = trie.digits(n) {
                            for (i, &v) in d.iter().enumerate() {
                                if v == 0 {
                                    continue;
                                }
                                let pos = j as isize + i as isize - 1;
                                if pos >= 0 && (pos as usize) <= hn && v > hyf[pos as usize] {
                                    hyf[pos as usize] = v;
                                }
                            }
                        }
                    }
                }
            }
        }
        for j in 0..l_hyf.min(hyf.len()) {
            hyf[j] = 0;
        }
        for j in 0..r_hyf {
            if hn >= j {
                hyf[hn - j] = 0;
            }
        }
        Some(hyf)
    }
}

impl Engine {
    fn cur_lang(&self) -> u8 {
        let l = self.eq.int[int::LANGUAGE];
        if l <= 0 || l > 255 {
            0
        } else {
            l as u8
        }
    }

    /// `\patterns{...}` (§960–§965).
    pub fn new_patterns(&mut self) {
        let lang = self.cur_lang();
        self.scan_left_brace();
        let mut hc: Vec<u16> = Vec::new();
        let mut hyf: Vec<u8> = vec![0];
        let mut digit_sensed = false;
        let mut new: Vec<(Vec<u16>, Vec<u8>)> = Vec::new();
        loop {
            self.get_x_token();
            if self.stop_requested {
                break;
            }
            match self.cur_cmd {
                LETTER | OTHER_CHAR => {
                    let c = self.cur_chr;
                    if digit_sensed || c < b'0' as u32 || c > b'9' as u32 {
                        let cc = if c == b'.' as u32 {
                            0
                        } else {
                            let l = self.eq.lc(c);
                            if l == 0 {
                                self.print_err("Nonletter");
                                self.help(&[r#"(See Appendix H.)"#]);
                                self.error();
                            }
                            l as u16
                        };
                        if hc.len() < 63 {
                            hc.push(cc);
                            hyf.push(0);
                            digit_sensed = false;
                        }
                    } else if hc.len() < 63 {
                        let k = hc.len();
                        hyf[k] = (c - b'0' as u32) as u8;
                        digit_sensed = true;
                    }
                }
                SPACER | RIGHT_BRACE => {
                    if !hc.is_empty() {
                        let k = hc.len();
                        if hc[0] == 0 {
                            hyf[0] = 0;
                        }
                        if hc[k - 1] == 0 {
                            hyf[k] = 0;
                        }
                        new.push((std::mem::take(&mut hc), std::mem::replace(&mut hyf, vec![0])));
                    }
                    if self.cur_cmd == RIGHT_BRACE {
                        break;
                    }
                    hc.clear();
                    hyf = vec![0];
                    digit_sensed = false;
                }
                _ => {
                    self.print_err("Bad ");
                    self.help(&[r#"(See Appendix H.)"#]);
                    self.print_esc("patterns");
                    self.error();
                }
            }
        }
        let data = Rc::make_mut(&mut self.hyph.data);
        let trie = data.patterns.entry(lang).or_insert_with(Trie::new);
        for (k, v) in new {
            // TeX reports "Duplicate pattern"; we keep the last one.
            let _ = trie.insert(&k, v);
        }
    }

    /// `\hyphenation{...}` (§934–§940).
    pub fn new_hyph_exceptions(&mut self) {
        self.scan_left_brace();
        let lang = self.cur_lang();
        let mut word: Vec<u16> = Vec::new();
        let mut pos: Vec<usize> = Vec::new();
        let mut new: Vec<(Vec<u16>, Vec<usize>)> = Vec::new();
        loop {
            self.get_x_token();
            if self.stop_requested {
                break;
            }
            let mut cmd = self.cur_cmd;
            if cmd == CHAR_NUM {
                self.scan_char_num();
                self.cur_chr = self.cur_val as u32;
                cmd = CHAR_GIVEN;
            }
            match cmd {
                LETTER | OTHER_CHAR | CHAR_GIVEN => {
                    if self.cur_chr == b'-' as u32 {
                        if word.len() < 63 {
                            pos.push(word.len());
                        }
                    } else {
                        let l = self.eq.lc(self.cur_chr);
                        if l == 0 {
                            self.print_err("Not a letter");
                            self.help(&[r#"Letters in \hyphenation words must have \lccode>0."#, r#"Proceed; I'll ignore the character I just read."#]);
                            self.error();
                        } else if word.len() < 63 {
                            word.push(l as u16);
                        }
                    }
                }
                SPACER | RIGHT_BRACE => {
                    if word.len() > 1 {
                        new.push((std::mem::take(&mut word), std::mem::take(&mut pos)));
                    }
                    if cmd == RIGHT_BRACE {
                        break;
                    }
                    word.clear();
                    pos.clear();
                }
                _ => {
                    self.print_err("Improper ");
                    self.help(&[r#"Hyphenation exceptions must contain only letters"#, r#"and hyphens. But continue; I'll forgive and forget."#]);
                    self.print_esc("hyphenation");
                    self.print(" will be flushed");
                    self.error();
                }
            }
        }
        let data = Rc::make_mut(&mut self.hyph.data);
        for (w, p) in new {
            data.exceptions.insert((lang, w), p);
        }
    }
}
