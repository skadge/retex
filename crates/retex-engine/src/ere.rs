//! POSIX extended regular expressions over bytes, for pdfTeX's
//! `\pdfmatch`.
//!
//! The syntax is that of POSIX EREs with the GNU additions pdfTeX
//! accepts: back references `\1` to `\9`, `\w`, `\W`, `\s`, `\S`, the
//! word boundaries `\b`, `\B`, `\<`, `\>` and the buffer anchors `` \` ``
//! and `\'`; another escaped character stands for itself. Character
//! classes and ranges are those of the C locale, over bytes.
//!
//! A match is the leftmost one, and of those starting there the longest.
//! The subexpressions are then those of the first way of matching that
//! text, trying alternatives from left to right and repetitions greedily;
//! a group keeps the text of the last iteration in which it took part.
//! This is what `pdftex` reports for the patterns tried (for
//! `(a|ab)(c|bcd)(d*)` against `abcd`, the groups are `a`, `bcd` and the
//! empty string), which differs from POSIX's rule of the longest
//! subexpressions.
//!
//! Errors carry the messages `pdftex` prints for an invalid pattern.

/// An invalid pattern: the message `pdftex` prints for it.
pub type Error = &'static str;

const E_BADRPT: Error = "Invalid preceding regular expression";
const E_PAREN: Error = "Unmatched ( or \\(";
const E_BRACK: Error = "Unmatched [, [^, [:, [., or [=";
const E_BRACE: Error = "Unmatched \\{";
const E_BADBR: Error = "Invalid content of \\{\\}";
const E_RANGE: Error = "Invalid range end";
const E_CTYPE: Error = "Invalid character class name";
const E_COLLATE: Error = "Invalid collation character";
const E_ESCAPE: Error = "Trailing backslash";
const E_SUBREG: Error = "Invalid back reference";
const E_SIZE: Error = "Regular expression too big";

/// The largest repetition count of an interval (`a{32767}`).
const DUP_MAX: u32 = 0x7FFF;
/// The largest compiled program.
const MAX_PROGRAM: usize = 1 << 21;
/// Steps of the backtracking search before it gives up.
const BUDGET: u64 = 1 << 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Assert {
    Bol,
    Eol,
    BufStart,
    BufEnd,
    WordBoundary,
    NotWordBoundary,
    WordStart,
    WordEnd,
}

#[derive(Clone, Debug)]
enum Node {
    Empty,
    Set(Box<[bool; 256]>),
    Assert(Assert),
    Group(Box<Node>, usize),
    Backref(usize),
    Concat(Vec<Node>),
    Alt(Vec<Node>),
    Repeat(Box<Node>, u32, Option<u32>),
}

#[derive(Clone, Debug)]
enum Inst {
    Set(Box<[bool; 256]>),
    Split(usize, usize),
    Jmp(usize),
    /// Records the position in a register (capture or loop start).
    Save(usize),
    /// The end of an iteration of the loop starting at the first field,
    /// whose start position is in the register: an iteration that
    /// consumed nothing ends the loop.
    LoopEnd(usize, usize, usize),
    Assert(Assert),
    Backref(usize),
    Match,
}

/// A compiled pattern.
#[derive(Debug)]
pub struct Regex {
    prog: Vec<Inst>,
    groups: usize,
    regs: usize,
    icase: bool,
    backrefs: bool,
}

fn is_word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

fn class(name: &[u8]) -> Option<fn(u8) -> bool> {
    Some(match name {
        b"alpha" => |c: u8| c.is_ascii_alphabetic(),
        b"upper" => |c: u8| c.is_ascii_uppercase(),
        b"lower" => |c: u8| c.is_ascii_lowercase(),
        b"digit" => |c: u8| c.is_ascii_digit(),
        b"xdigit" => |c: u8| c.is_ascii_hexdigit(),
        b"alnum" => |c: u8| c.is_ascii_alphanumeric(),
        b"space" => |c: u8| matches!(c, b' ' | b'\t' | b'\n' | 0x0B | 0x0C | b'\r'),
        b"blank" => |c: u8| c == b' ' || c == b'\t',
        b"punct" => |c: u8| c.is_ascii_punctuation(),
        b"print" => |c: u8| (32..127).contains(&c),
        b"graph" => |c: u8| (33..127).contains(&c),
        b"cntrl" => |c: u8| c < 32 || c == 127,
        _ => return None,
    })
}

struct Parser<'a> {
    p: &'a [u8],
    i: usize,
    icase: bool,
    groups: usize,
    closed: usize,
    depth: usize,
    backrefs: bool,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.p.get(self.i).copied()
    }

    fn set_of(&self, f: impl Fn(u8) -> bool) -> Node {
        Node::Set(Box::new(std::array::from_fn(|c| f(c as u8))))
    }

    fn char_node(&self, c: u8) -> Node {
        let icase = self.icase;
        self.set_of(|x| x == c || (icase && x.eq_ignore_ascii_case(&c)))
    }

    fn alt(&mut self) -> Result<Node, Error> {
        let mut branches = vec![self.concat()?];
        while self.peek() == Some(b'|') {
            self.i += 1;
            branches.push(self.concat()?);
        }
        Ok(if branches.len() == 1 {
            branches.pop().unwrap()
        } else {
            Node::Alt(branches)
        })
    }

    fn concat(&mut self) -> Result<Node, Error> {
        let mut items: Vec<Node> = Vec::new();
        while let Some(c) = self.peek() {
            if c == b'|' || (c == b')' && self.depth > 0) {
                break;
            }
            match c {
                b'*' | b'+' | b'?' | b'{' => {
                    // A repetition needs something before it that can be
                    // repeated (not an anchor).
                    match items.last_mut() {
                        Some(last) if !matches!(last, Node::Assert(_)) => {
                            let (min, max) = self.repetition()?;
                            let inner = std::mem::replace(last, Node::Empty);
                            *last = Node::Repeat(Box::new(inner), min, max);
                        }
                        _ => return Err(E_BADRPT),
                    }
                }
                _ => {
                    let atom = self.atom()?;
                    items.push(atom);
                }
            }
        }
        Ok(match items.len() {
            0 => Node::Empty,
            1 => items.pop().unwrap(),
            _ => Node::Concat(items),
        })
    }

    /// `*`, `+`, `?` or an interval, at `self.i`.
    fn repetition(&mut self) -> Result<(u32, Option<u32>), Error> {
        let c = self.p[self.i];
        self.i += 1;
        match c {
            b'*' => return Ok((0, None)),
            b'+' => return Ok((1, None)),
            b'?' => return Ok((0, Some(1))),
            _ => {}
        }
        let number = |this: &mut Self| -> Option<u64> {
            let start = this.i;
            let mut v: u64 = 0;
            while let Some(d) = this.peek().filter(u8::is_ascii_digit) {
                v = (v * 10 + u64::from(d - b'0')).min(u64::from(u32::MAX));
                this.i += 1;
            }
            (this.i > start).then_some(v)
        };
        let min = number(self);
        let max = if self.peek() == Some(b',') {
            self.i += 1;
            number(self)
        } else {
            if min.is_none() {
                return Err(if self.peek().is_none() {
                    E_BRACE
                } else {
                    E_BADBR
                });
            }
            min
        };
        match self.peek() {
            None => return Err(E_BRACE),
            Some(b'}') => self.i += 1,
            Some(_) => return Err(E_BADBR),
        }
        let min = min.unwrap_or(0);
        if max.is_some_and(|m| m < min) {
            return Err(E_BADBR);
        }
        if min > u64::from(DUP_MAX) || max.is_some_and(|m| m > u64::from(DUP_MAX)) {
            return Err(E_SIZE);
        }
        Ok((min as u32, max.map(|m| m as u32)))
    }

    fn atom(&mut self) -> Result<Node, Error> {
        let c = self.p[self.i];
        self.i += 1;
        Ok(match c {
            b'(' => {
                self.groups += 1;
                let n = self.groups;
                self.depth += 1;
                let inner = self.alt()?;
                self.depth -= 1;
                if self.peek() != Some(b')') {
                    return Err(E_PAREN);
                }
                self.i += 1;
                self.closed = self.closed.max(n);
                Node::Group(Box::new(inner), n)
            }
            b'[' => self.bracket()?,
            b'.' => self.set_of(|_| true),
            b'^' => Node::Assert(Assert::Bol),
            b'$' => Node::Assert(Assert::Eol),
            b'\\' => {
                let Some(e) = self.peek() else {
                    return Err(E_ESCAPE);
                };
                self.i += 1;
                match e {
                    b'1'..=b'9' => {
                        let n = usize::from(e - b'0');
                        if n > self.closed {
                            return Err(E_SUBREG);
                        }
                        self.backrefs = true;
                        Node::Backref(n)
                    }
                    b'w' => self.set_of(is_word),
                    b'W' => self.set_of(|c| !is_word(c)),
                    b's' => self.set_of(class(b"space").unwrap()),
                    b'S' => {
                        let f = class(b"space").unwrap();
                        self.set_of(|c| !f(c))
                    }
                    b'b' => Node::Assert(Assert::WordBoundary),
                    b'B' => Node::Assert(Assert::NotWordBoundary),
                    b'<' => Node::Assert(Assert::WordStart),
                    b'>' => Node::Assert(Assert::WordEnd),
                    b'`' => Node::Assert(Assert::BufStart),
                    b'\'' => Node::Assert(Assert::BufEnd),
                    _ => self.char_node(e),
                }
            }
            _ => self.char_node(c),
        })
    }

    /// A bracket expression, after its `[`.
    fn bracket(&mut self) -> Result<Node, Error> {
        let mut set = [false; 256];
        let negate = self.peek() == Some(b'^');
        if negate {
            self.i += 1;
        }
        let mut first = true;
        loop {
            let Some(c) = self.peek() else {
                return Err(E_BRACK);
            };
            if c == b']' && !first {
                self.i += 1;
                break;
            }
            first = false;
            // An element: a class, an equivalence class, a collating
            // element or a character; the last two can start a range.
            let start = match self.bracket_element()? {
                Element::Class(f) => {
                    (0..=255u8)
                        .filter(|&b| f(b))
                        .for_each(|b| set[b as usize] = true);
                    self.no_range_after()?;
                    continue;
                }
                Element::Equiv(b) => {
                    set[b as usize] = true;
                    self.no_range_after()?;
                    continue;
                }
                Element::Char(b) => b,
            };
            if self.peek() == Some(b'-') && self.p.get(self.i + 1).is_some_and(|&n| n != b']') {
                self.i += 1;
                let end = match self.bracket_element()? {
                    Element::Char(b) => b,
                    _ => return Err(E_RANGE),
                };
                if end < start {
                    return Err(E_RANGE);
                }
                (start..=end).for_each(|b| set[b as usize] = true);
                self.no_range_after()?;
            } else {
                set[start as usize] = true;
            }
        }
        if self.icase {
            for b in 0..=255u8 {
                if set[b as usize] {
                    set[b.to_ascii_lowercase() as usize] = true;
                    set[b.to_ascii_uppercase() as usize] = true;
                }
            }
        }
        if negate {
            set.iter_mut().for_each(|x| *x = !*x);
        }
        Ok(Node::Set(Box::new(set)))
    }

    /// After a class or a range, `-` can only be the last character.
    fn no_range_after(&self) -> Result<(), Error> {
        if self.peek() == Some(b'-') && self.p.get(self.i + 1).is_some_and(|&n| n != b']') {
            return Err(E_RANGE);
        }
        Ok(())
    }

    fn bracket_element(&mut self) -> Result<Element, Error> {
        let Some(c) = self.peek() else {
            return Err(E_BRACK);
        };
        self.i += 1;
        if c == b'['
            && let Some(kind @ (b':' | b'.' | b'=')) = self.peek()
        {
            self.i += 1;
            let start = self.i;
            loop {
                match self.p.get(self.i..self.i + 2) {
                    None => return Err(E_BRACK),
                    Some([a, b']']) if *a == kind => break,
                    _ => self.i += 1,
                }
            }
            let name = &self.p[start..self.i];
            self.i += 2;
            return match kind {
                b':' => class(name).map(Element::Class).ok_or(E_CTYPE),
                _ if name.len() != 1 => Err(E_COLLATE),
                b'.' => Ok(Element::Char(name[0])),
                _ => Ok(Element::Equiv(name[0])),
            };
        }
        Ok(Element::Char(c))
    }
}

enum Element {
    Class(fn(u8) -> bool),
    Equiv(u8),
    Char(u8),
}

struct Compiler {
    prog: Vec<Inst>,
    regs: usize,
}

impl Compiler {
    fn emit(&mut self, i: Inst) -> Result<usize, Error> {
        if self.prog.len() >= MAX_PROGRAM {
            return Err(E_SIZE);
        }
        self.prog.push(i);
        Ok(self.prog.len() - 1)
    }

    fn node(&mut self, n: &Node) -> Result<(), Error> {
        match n {
            Node::Empty => {}
            Node::Set(s) => {
                self.emit(Inst::Set(s.clone()))?;
            }
            Node::Assert(a) => {
                self.emit(Inst::Assert(*a))?;
            }
            Node::Backref(g) => {
                self.emit(Inst::Backref(*g))?;
            }
            Node::Group(inner, g) => {
                self.emit(Inst::Save(2 * g))?;
                self.node(inner)?;
                self.emit(Inst::Save(2 * g + 1))?;
            }
            Node::Concat(items) => {
                for i in items {
                    self.node(i)?;
                }
            }
            Node::Alt(branches) => {
                let mut jumps = Vec::new();
                for (k, b) in branches.iter().enumerate() {
                    if k + 1 < branches.len() {
                        let split = self.emit(Inst::Split(0, 0))?;
                        self.node(b)?;
                        jumps.push(self.emit(Inst::Jmp(0))?);
                        let next = self.prog.len();
                        self.prog[split] = Inst::Split(split + 1, next);
                    } else {
                        self.node(b)?;
                    }
                }
                let end = self.prog.len();
                for j in jumps {
                    self.prog[j] = Inst::Jmp(end);
                }
            }
            Node::Repeat(inner, min, max) => {
                for _ in 0..*min {
                    self.node(inner)?;
                }
                match max {
                    None => {
                        let reg = self.regs;
                        self.regs += 1;
                        let top = self.emit(Inst::Save(reg))?;
                        let split = self.emit(Inst::Split(0, 0))?;
                        self.node(inner)?;
                        let end = self.emit(Inst::LoopEnd(top, reg, 0))?;
                        let exit = self.prog.len();
                        self.prog[split] = Inst::Split(split + 1, exit);
                        self.prog[end] = Inst::LoopEnd(top, reg, exit);
                    }
                    Some(max) => {
                        let mut splits = Vec::new();
                        for _ in *min..*max {
                            splits.push(self.emit(Inst::Split(0, 0))?);
                            self.node(inner)?;
                        }
                        let exit = self.prog.len();
                        for s in splits {
                            self.prog[s] = Inst::Split(s + 1, exit);
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

/// The matched text of each group: `(start, end)` byte offsets, `None`
/// for a group that took no part. Entry 0 is the whole match.
pub type Captures = Vec<Option<(usize, usize)>>;

enum Mode {
    /// The end of the longest match from the start.
    Longest,
    /// The first match (by priority) ending at this position.
    Exact(usize),
}

const UNSET: usize = usize::MAX;

impl Regex {
    /// Compiles `pattern`, case-insensitively with `icase`.
    pub fn new(pattern: &[u8], icase: bool) -> Result<Regex, Error> {
        let mut p = Parser {
            p: pattern,
            i: 0,
            icase,
            groups: 0,
            closed: 0,
            depth: 0,
            backrefs: false,
        };
        // Outside a group, `)` stands for itself: the whole pattern is
        // read.
        let node = p.alt()?;
        let groups = p.groups;
        let mut c = Compiler {
            prog: Vec::new(),
            regs: 2 * (groups + 1),
        };
        c.node(&Node::Group(Box::new(node), 0))?;
        c.emit(Inst::Match)?;
        Ok(Regex {
            prog: c.prog,
            groups,
            regs: c.regs,
            icase,
            backrefs: p.backrefs,
        })
    }

    /// The number of parenthesized subexpressions.
    pub fn groups(&self) -> usize {
        self.groups
    }

    /// The leftmost-longest match in `s`, with its subexpressions.
    pub fn exec(&self, s: &[u8]) -> Option<Captures> {
        for start in 0..=s.len() {
            let end = match self.run(s, start, Mode::Longest) {
                Ok(Some(regs)) => regs[1],
                Ok(None) => continue,
                Err(()) => return None,
            };
            let regs = match self.run(s, start, Mode::Exact(end)) {
                Ok(Some(regs)) => regs,
                // Too costly: the whole match only.
                _ => {
                    let mut r = vec![UNSET; self.regs];
                    r[0] = start;
                    r[1] = end;
                    r
                }
            };
            return Some(
                (0..=self.groups)
                    .map(|g| {
                        let (a, b) = (regs[2 * g], regs[2 * g + 1]);
                        (a != UNSET && b != UNSET).then_some((a, b))
                    })
                    .collect(),
            );
        }
        None
    }

    fn assert(a: Assert, s: &[u8], pos: usize) -> bool {
        let before = pos > 0 && is_word(s[pos - 1]);
        let after = pos < s.len() && is_word(s[pos]);
        match a {
            Assert::Bol | Assert::BufStart => pos == 0,
            Assert::Eol | Assert::BufEnd => pos == s.len(),
            Assert::WordBoundary => before != after,
            Assert::NotWordBoundary => before == after,
            Assert::WordStart => !before && after,
            Assert::WordEnd => before && !after,
        }
    }

    /// A backtracking search from `start`. In [`Mode::Longest`] the
    /// registers returned have the longest end in `regs[1]`; `Err` when
    /// the search took too long.
    fn run(&self, s: &[u8], start: usize, mode: Mode) -> Result<Option<Vec<usize>>, ()> {
        let n = s.len();
        let longest = matches!(mode, Mode::Longest);
        // Without back references, whether a state reaches the end does
        // not depend on the registers: the longest search visits each
        // (instruction, position) once.
        let memo = longest && !self.backrefs;
        let mut seen = if memo {
            vec![0u64; (self.prog.len() * (n + 1)).div_ceil(64)]
        } else {
            Vec::new()
        };
        let mut best: Option<Vec<usize>> = None;
        let mut steps: u64 = 0;
        let mut stack: Vec<(usize, usize, Vec<usize>)> = vec![(0, start, vec![UNSET; self.regs])];
        while let Some((mut pc, mut pos, mut regs)) = stack.pop() {
            loop {
                steps += 1;
                if steps > BUDGET {
                    return Err(());
                }
                if memo {
                    let k = pc * (n + 1) + pos;
                    if seen[k / 64] & (1 << (k % 64)) != 0 {
                        break;
                    }
                    seen[k / 64] |= 1 << (k % 64);
                }
                match &self.prog[pc] {
                    Inst::Set(set) => {
                        if pos < n && set[s[pos] as usize] {
                            pc += 1;
                            pos += 1;
                        } else {
                            break;
                        }
                    }
                    Inst::Split(a, b) => {
                        stack.push((*b, pos, regs.clone()));
                        pc = *a;
                    }
                    Inst::Jmp(a) => pc = *a,
                    Inst::Save(r) => {
                        regs[*r] = pos;
                        pc += 1;
                    }
                    Inst::LoopEnd(top, reg, exit) => {
                        if longest {
                            stack.push((*exit, pos, regs.clone()));
                            pc = *top;
                        } else if regs[*reg] == pos {
                            pc = *exit;
                        } else {
                            pc = *top;
                        }
                    }
                    Inst::Assert(a) => {
                        if Self::assert(*a, s, pos) {
                            pc += 1;
                        } else {
                            break;
                        }
                    }
                    Inst::Backref(g) => {
                        let (a, b) = (regs[2 * g], regs[2 * g + 1]);
                        if a == UNSET || b == UNSET {
                            break;
                        }
                        let len = b - a;
                        let same = pos + len <= n
                            && s[a..b].iter().zip(&s[pos..pos + len]).all(|(x, y)| {
                                if self.icase {
                                    x.eq_ignore_ascii_case(y)
                                } else {
                                    x == y
                                }
                            });
                        if !same {
                            break;
                        }
                        pos += len;
                        pc += 1;
                    }
                    Inst::Match => {
                        match mode {
                            Mode::Longest => {
                                if best.as_ref().is_none_or(|b| b[1] < pos) {
                                    best = Some(regs.clone());
                                }
                            }
                            Mode::Exact(end) => {
                                if pos == end {
                                    return Ok(Some(regs));
                                }
                            }
                        }
                        break;
                    }
                }
            }
        }
        Ok(best)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `pos->text` of each group, as `\pdflastmatch` prints them.
    fn m(p: &str, s: &str) -> Result<Vec<String>, Error> {
        let r = Regex::new(p.as_bytes(), false)?;
        Ok(match r.exec(s.as_bytes()) {
            None => vec![],
            Some(c) => c
                .iter()
                .map(|g| match g {
                    Some((a, b)) => format!("{a}->{}", &s[*a..*b]),
                    None => "-1->".into(),
                })
                .collect(),
        })
    }

    // The expected values are those `pdftex` 1.40.28 prints.
    #[test]
    fn matches_as_pdftex() {
        assert_eq!(m("b", "abc").unwrap(), ["1->b"]);
        assert!(m("x", "abc").unwrap().is_empty());
        assert_eq!(
            m("ab(cd)*ef(gh)(ij)", "abefghij").unwrap(),
            ["0->abefghij", "-1->", "4->gh", "6->ij"]
        );
        assert_eq!(
            m("(a|ab)(c|bcd)(d*)", "abcd").unwrap(),
            ["0->abcd", "0->a", "1->bcd", "4->"]
        );
        assert_eq!(m("(a*)*", "b").unwrap(), ["0->", "0->"]);
        assert_eq!(m("(a|b)*c", "abac").unwrap(), ["0->abac", "2->a"]);
        assert_eq!(m("((a)|b)+", "ab").unwrap(), ["0->ab", "1->b", "0->a"]);
        assert_eq!(m("(a(b)?)+", "aba").unwrap(), ["0->aba", "2->a", "1->b"]);
        assert_eq!(m("(aa|a)*", "aaa").unwrap(), ["0->aaa", "2->a"]);
        assert_eq!(m("(a?)(ab)?b?", "ab").unwrap(), ["0->ab", "0->a", "-1->"]);
        assert_eq!(m("(|a)", "a").unwrap(), ["0->a", "0->a"]);
        assert_eq!(m("(.)\\1", "abb").unwrap(), ["1->bb", "1->b"]);
        assert_eq!(
            m("(a|b){2,3}(c)", "ababc").unwrap(),
            ["1->babc", "3->b", "4->c"]
        );
        assert_eq!(m("a{,2}", "aaa").unwrap(), ["0->aa"]);
        assert_eq!(m("$", "abc").unwrap(), ["3->"]);
        assert!(m("a^b", "a^b").unwrap().is_empty());
        assert_eq!(m("[]a]", "x]").unwrap(), ["1->]"]);
        assert_eq!(m("[*--]+", "a+-,").unwrap(), ["1->+-,"]);
        assert_eq!(m("[[.a.]-c]+", "abcd").unwrap(), ["0->abc"]);
        assert_eq!(m("\\bfoo", "afoo foo").unwrap(), ["5->foo"]);
        assert_eq!(m("a)", "a)").unwrap(), ["0->a)"]);
        assert_eq!(m("a}", "a}").unwrap(), ["0->a}"]);
        assert!(m("a{32767}", "a").unwrap().is_empty());
    }

    #[test]
    fn errors_as_pdftex() {
        assert_eq!(m("(", "").unwrap_err(), E_PAREN);
        assert_eq!(m("[a", "").unwrap_err(), E_BRACK);
        assert_eq!(m("a{1", "").unwrap_err(), E_BRACE);
        assert_eq!(m("*a", "").unwrap_err(), E_BADRPT);
        assert_eq!(m("^*a", "").unwrap_err(), E_BADRPT);
        assert_eq!(m("a|*b", "").unwrap_err(), E_BADRPT);
        assert_eq!(m("{", "").unwrap_err(), E_BADRPT);
        assert_eq!(m("a{2,1}", "").unwrap_err(), E_BADBR);
        assert_eq!(m("a{x}", "").unwrap_err(), E_BADBR);
        assert_eq!(m("a{}", "").unwrap_err(), E_BADBR);
        assert_eq!(m("a{32768}", "").unwrap_err(), E_SIZE);
        assert_eq!(m("[z-a]", "").unwrap_err(), E_RANGE);
        assert_eq!(m("[a-c-e]", "").unwrap_err(), E_RANGE);
        assert_eq!(m("[[:alpha:]-z]", "").unwrap_err(), E_RANGE);
        assert_eq!(m("[[:foo:]]", "").unwrap_err(), E_CTYPE);
        assert_eq!(m("[[.hyphen.]]", "").unwrap_err(), E_COLLATE);
        assert_eq!(m("a\\", "").unwrap_err(), E_ESCAPE);
        assert_eq!(m("(a)\\2", "").unwrap_err(), E_SUBREG);
    }

    #[test]
    fn icase() {
        let r = Regex::new(b"[^a]+", true).unwrap();
        assert_eq!(r.exec(b"aAbB").unwrap()[0], Some((2, 4)));
        let r = Regex::new(b"(a)\\1", true).unwrap();
        assert_eq!(r.exec(b"aA").unwrap()[0], Some((0, 2)));
    }
}
