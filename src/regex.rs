//! POSIX extended regular expressions for pdfTeX's `\pdfmatch`: literals,
//! `.`, bracket expressions (with ranges and `[:class:]`), `^`, `$`, groups,
//! `|`, and the `*`, `+`, `?` and `{m,n}` repetitions, on bytes. Matching
//! backtracks and prefers the longest alternative at each choice, which gives
//! POSIX's leftmost-longest match in the patterns packages use.

#[derive(Debug, Clone)]
enum Node {
    Byte(u8),
    Any,
    Set(Box<[bool; 256]>, bool),
    Start,
    End,
    Group(Box<Node>, usize),
    Alt(Vec<Node>),
    Seq(Vec<Node>),
    Repeat(Box<Node>, usize, Option<usize>),
}

pub struct Regex {
    node: Node,
    groups: usize,
    icase: bool,
    /// Steps left before matching gives up on finding a longer match.
    budget: std::cell::Cell<usize>,
}

struct Parser<'a> {
    s: &'a [u8],
    p: usize,
    groups: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.p).copied()
    }
    fn alt(&mut self) -> Result<Node, String> {
        let mut alts = vec![self.seq()?];
        while self.peek() == Some(b'|') {
            self.p += 1;
            alts.push(self.seq()?);
        }
        Ok(if alts.len() == 1 { alts.pop().unwrap() } else { Node::Alt(alts) })
    }
    fn seq(&mut self) -> Result<Node, String> {
        let mut items = Vec::new();
        while let Some(c) = self.peek() {
            if c == b'|' || c == b')' {
                break;
            }
            let atom = self.atom()?;
            items.push(self.repeat(atom)?);
        }
        Ok(Node::Seq(items))
    }
    fn repeat(&mut self, mut atom: Node) -> Result<Node, String> {
        loop {
            let (lo, hi) = match self.peek() {
                Some(b'*') => (0, None),
                Some(b'+') => (1, None),
                Some(b'?') => (0, Some(1)),
                Some(b'{') => {
                    let save = self.p;
                    self.p += 1;
                    let num = |p: &mut Parser| -> Option<usize> {
                        let st = p.p;
                        while p.peek().is_some_and(|c| c.is_ascii_digit()) {
                            p.p += 1;
                        }
                        std::str::from_utf8(&p.s[st..p.p]).ok()?.parse().ok()
                    };
                    let lo = num(self);
                    let hi = if self.peek() == Some(b',') {
                        self.p += 1;
                        num(self)
                    } else {
                        lo
                    };
                    if self.peek() != Some(b'}') || lo.is_none() {
                        self.p = save;
                        return Ok(atom);
                    }
                    (lo.unwrap(), hi)
                }
                _ => return Ok(atom),
            };
            self.p += 1;
            atom = Node::Repeat(Box::new(atom), lo, hi);
        }
    }
    fn atom(&mut self) -> Result<Node, String> {
        let c = self.peek().ok_or("unexpected end")?;
        self.p += 1;
        Ok(match c {
            b'.' => Node::Any,
            b'^' => Node::Start,
            b'$' => Node::End,
            b'(' => {
                self.groups += 1;
                let n = self.groups;
                let inner = self.alt()?;
                if self.peek() != Some(b')') {
                    return Err("unmatched (".into());
                }
                self.p += 1;
                Node::Group(Box::new(inner), n)
            }
            b'[' => self.bracket()?,
            b'\\' => {
                let e = self.peek().ok_or("trailing backslash")?;
                self.p += 1;
                Node::Byte(e)
            }
            b'*' | b'+' | b'?' => return Err("repetition without operand".into()),
            _ => Node::Byte(c),
        })
    }
    fn bracket(&mut self) -> Result<Node, String> {
        let mut set = Box::new([false; 256]);
        let neg = self.peek() == Some(b'^');
        if neg {
            self.p += 1;
        }
        let mut first = true;
        loop {
            let c = self.peek().ok_or("unmatched [")?;
            if c == b']' && !first {
                self.p += 1;
                break;
            }
            first = false;
            if c == b'[' && self.s.get(self.p + 1) == Some(&b':') {
                let end = self.s[self.p..].windows(2).position(|w| w == b":]").ok_or("bad class")? + self.p;
                let name = &self.s[self.p + 2..end];
                for b in 0..=255u8 {
                    let ok = match name {
                        b"alpha" => b.is_ascii_alphabetic(),
                        b"digit" => b.is_ascii_digit(),
                        b"alnum" => b.is_ascii_alphanumeric(),
                        b"upper" => b.is_ascii_uppercase(),
                        b"lower" => b.is_ascii_lowercase(),
                        b"space" => b.is_ascii_whitespace() || b == 11,
                        b"blank" => b == b' ' || b == b'\t',
                        b"punct" => b.is_ascii_punctuation(),
                        b"xdigit" => b.is_ascii_hexdigit(),
                        b"cntrl" => b.is_ascii_control(),
                        b"print" => (32..127).contains(&b),
                        b"graph" => (33..127).contains(&b),
                        _ => return Err("bad class".into()),
                    };
                    if ok {
                        set[b as usize] = true;
                    }
                }
                self.p = end + 2;
                continue;
            }
            self.p += 1;
            if self.peek() == Some(b'-') && self.s.get(self.p + 1).is_some_and(|&d| d != b']') {
                let hi = self.s[self.p + 1];
                self.p += 2;
                for b in c..=hi {
                    set[b as usize] = true;
                }
            } else {
                set[c as usize] = true;
            }
        }
        Ok(Node::Set(set, neg))
    }
}

type Caps = Vec<Option<(usize, usize)>>;

impl Regex {
    pub fn new(pat: &[u8], icase: bool) -> Result<Regex, String> {
        let mut p = Parser { s: pat, p: 0, groups: 0 };
        let node = p.alt()?;
        if p.p < pat.len() {
            return Err("unmatched )".into());
        }
        Ok(Regex { node, groups: p.groups, icase, budget: std::cell::Cell::new(0) })
    }

    /// The leftmost match: the span of the whole match and of each group.
    pub fn find(&self, s: &[u8]) -> Option<Caps> {
        for start in 0..=s.len() {
            let mut caps: Caps = vec![None; self.groups + 1];
            let mut best: Option<(usize, Caps)> = None;
            self.budget.set(200_000);
            self.m(&self.node, s, start, &mut caps, &mut |end, caps| {
                if best.as_ref().map_or(true, |(e, _)| end > *e) {
                    best = Some((end, caps.clone()));
                }
                // Out of steps: settle for the longest match found so far.
                self.budget.get() == 0
            });
            if let Some((end, mut caps)) = best {
                caps[0] = Some((start, end));
                return Some(caps);
            }
        }
        None
    }

    fn eq(&self, a: u8, b: u8) -> bool {
        a == b || self.icase && a.eq_ignore_ascii_case(&b)
    }

    /// Matches `n` at `i`, calling `k` with each end; stops when `k` says so.
    fn m(&self, n: &Node, s: &[u8], i: usize, caps: &mut Caps, k: &mut dyn FnMut(usize, &mut Caps) -> bool) -> bool {
        let b = self.budget.get();
        if b == 0 {
            return false;
        }
        self.budget.set(b - 1);
        match n {
            Node::Byte(b) => i < s.len() && self.eq(s[i], *b) && k(i + 1, caps),
            Node::Any => i < s.len() && k(i + 1, caps),
            Node::Set(set, neg) => {
                if i >= s.len() {
                    return false;
                }
                let c = s[i];
                let inside = set[c as usize] || self.icase && (set[c.to_ascii_lowercase() as usize] || set[c.to_ascii_uppercase() as usize]);
                inside != *neg && k(i + 1, caps)
            }
            Node::Start => i == 0 && k(i, caps),
            Node::End => i == s.len() && k(i, caps),
            Node::Group(inner, g) => {
                let g = *g;
                let old = caps[g];
                let r = self.m(inner, s, i, caps, &mut |e, caps| {
                    let save = caps[g];
                    caps[g] = Some((i, e));
                    let r = k(e, caps);
                    if !r {
                        caps[g] = save;
                    }
                    r
                });
                if !r {
                    caps[g] = old;
                }
                r
            }
            Node::Alt(alts) => alts.iter().any(|a| self.m(a, s, i, caps, k)),
            Node::Seq(items) => self.seq(items, s, i, caps, k),
            Node::Repeat(inner, lo, hi) => self.rep(inner, *lo, *hi, 0, s, i, caps, k),
        }
    }

    fn seq(&self, items: &[Node], s: &[u8], i: usize, caps: &mut Caps, k: &mut dyn FnMut(usize, &mut Caps) -> bool) -> bool {
        match items.split_first() {
            None => k(i, caps),
            Some((first, rest)) => self.m(first, s, i, caps, &mut |e, caps| self.seq(rest, s, e, caps, k)),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn rep(&self, inner: &Node, lo: usize, hi: Option<usize>, count: usize, s: &[u8], i: usize, caps: &mut Caps, k: &mut dyn FnMut(usize, &mut Caps) -> bool) -> bool {
        // Greedy: one more repetition first (never an empty one), then stop.
        if hi.map_or(true, |h| count < h) && self.m(inner, s, i, caps, &mut |e, caps| e > i && self.rep(inner, lo, hi, count + 1, s, e, caps, k)) {
            return true;
        }
        count >= lo && k(i, caps)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find(p: &str, s: &str) -> Option<(usize, usize)> {
        Regex::new(p.as_bytes(), false).unwrap().find(s.as_bytes()).map(|c| c[0].unwrap())
    }

    #[test]
    fn matches() {
        assert_eq!(find("b+", "abbbc"), Some((1, 4)));
        assert_eq!(find("^a|b$", "xb"), Some((1, 2)));
        assert_eq!(find("[[:digit:]]{2,3}", "a12345"), Some((1, 4)));
        assert_eq!(find("^ *([0-9]+\\.?[0-9]*|[0-9]*\\.?[0-9]+) *$", " 0.5 "), Some((0, 5)));
        assert_eq!(find("x(a|ab)c", "xabc"), Some((0, 4)));
        assert_eq!(find("z", "abc"), None);
        let r = Regex::new(b"(a+)(b*)", false).unwrap().find(b"caab").unwrap();
        assert_eq!(r[1], Some((1, 3)));
        assert_eq!(r[2], Some((3, 4)));
    }
}
