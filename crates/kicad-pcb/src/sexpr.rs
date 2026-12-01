//! A lossless S-expression tree for `.kicad_pcb` files.
//!
//! `parse` then `print` gives back the input byte for byte: every node keeps the exact whitespace in front
//! of it, and every atom keeps its raw text (quotes and escapes included). Edits change nodes in
//! place; new nodes get KiCad-style whitespace from [`Node::list`] and [`List::push_child`].

/// Text of a token or of the whitespace before it. Short ones (nearly all) live inline, with no heap
/// allocation: a board takes a few times its file size in memory, not ~80 times.
pub type Str = compact_str::CompactString;

use std::fmt::Write as _;

/// One node: an atom or a list, with the whitespace that comes before it in the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    /// Whitespace (and nothing else) between the previous token and this node.
    pub pre: Str,
    pub kind: Kind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Atom(Atom),
    List(Box<List>),
}

/// An atom as written in the file. `raw` is the exact text, with quotes and escapes for a quoted string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Atom {
    pub raw: Str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct List {
    pub items: Vec<Node>,
    /// Whitespace before the closing `)`.
    pub close_pre: Str,
}

/// A whole file: one or more top-level nodes and the whitespace after the last one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    pub nodes: Vec<Node>,
    pub trailing: Str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub offset: usize,
    pub message: String,
}

impl From<ParseError> for crate::Error {
    fn from(e: ParseError) -> Self {
        crate::Error::Parse {
            offset: e.offset,
            message: e.message,
        }
    }
}

// ---------------------------------------------------------------- atoms

impl Atom {
    /// A bare symbol or number, written as is. Use [`Atom::string`] for text that may need quotes.
    pub fn symbol(s: impl Into<String>) -> Atom {
        Atom {
            raw: s.into().into(),
        }
    }

    /// A quoted string, escaped the way KiCad writes it.
    pub fn string(s: &str) -> Atom {
        let mut raw = String::with_capacity(s.len() + 2);
        raw.push('"');
        for c in s.chars() {
            match c {
                '"' => raw.push_str("\\\""),
                '\\' => raw.push_str("\\\\"),
                '\n' => raw.push_str("\\n"),
                '\r' => raw.push_str("\\r"),
                '\t' => raw.push_str("\\t"),
                c => raw.push(c),
            }
        }
        raw.push('"');
        Atom { raw: raw.into() }
    }

    /// A number in KiCad's style: up to 6 decimals (millimetres to the nanometre), no trailing zeros.
    pub fn number(v: f64) -> Atom {
        Atom {
            raw: fmt_number(v).into(),
        }
    }

    /// A length in nanometres, written in millimetres.
    pub fn mm(nm: i64) -> Atom {
        let sign = if nm < 0 { "-" } else { "" };
        let a = nm.unsigned_abs();
        let (int, frac) = (a / 1_000_000, a % 1_000_000);
        let raw = if frac == 0 {
            format!("{sign}{int}")
        } else {
            let f = format!("{frac:06}");
            format!("{sign}{int}.{}", f.trim_end_matches('0'))
        };
        Atom { raw: raw.into() }
    }

    pub fn is_quoted(&self) -> bool {
        self.raw.starts_with('"')
    }

    /// The text: unquoted and unescaped for a quoted string, the raw text otherwise.
    pub fn text(&self) -> String {
        if !self.is_quoted() {
            return self.raw.to_string();
        }
        let inner = &self.raw[1..self.raw.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut it = inner.chars();
        while let Some(c) = it.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            match it.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some(o) => out.push(o),
                None => out.push('\\'),
            }
        }
        out
    }

    pub fn as_f64(&self) -> Option<f64> {
        if self.is_quoted() {
            return None;
        }
        self.raw.parse().ok()
    }

    /// A millimetre number as integer nanometres, exactly (no float rounding for up to 6 decimals).
    pub fn as_nm(&self) -> Option<i64> {
        if self.is_quoted() {
            return None;
        }
        parse_fixed(&self.raw, 6)
    }

    /// A degrees number as integer tenths of a degree, rounded to nearest.
    pub fn as_decideg(&self) -> Option<i64> {
        let v = self.as_f64()?;
        Some((v * 10.0).round() as i64)
    }

    pub fn as_i64(&self) -> Option<i64> {
        if self.is_quoted() {
            return None;
        }
        self.raw.parse().ok()
    }
}

/// Parse a decimal number into an integer scaled by 10^`scale`, rounding beyond `scale` digits half away
/// from zero. Accepts an optional sign, digits, an optional fraction and an optional exponent.
pub(crate) fn parse_fixed(s: &str, scale: u32) -> Option<i64> {
    let (neg, s) = match s.as_bytes().first()? {
        b'-' => (true, &s[1..]),
        b'+' => (false, &s[1..]),
        _ => (false, s),
    };
    let (mant, exp) = match s.find(['e', 'E']) {
        Some(i) => (&s[..i], s[i + 1..].parse::<i32>().ok()?),
        None => (s, 0),
    };
    let (int, frac) = match mant.find('.') {
        Some(i) => (&mant[..i], &mant[i + 1..]),
        None => (mant, ""),
    };
    if int.is_empty() && frac.is_empty() {
        return None;
    }
    if !int.bytes().chain(frac.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let digits: String = format!("{int}{frac}");
    // value = digits * 10^(exp - frac.len()); scaled = value * 10^scale
    let shift = exp + scale as i32 - frac.len() as i32;
    let digits = digits.trim_start_matches('0');
    let mut v: i128 = 0;
    if shift >= 0 {
        for b in digits.bytes() {
            v = v.checked_mul(10)?.checked_add((b - b'0') as i128)?;
        }
        for _ in 0..shift {
            v = v.checked_mul(10)?;
        }
    } else {
        let cut = (-shift) as usize;
        let keep = digits.len().saturating_sub(cut);
        for b in digits[..keep].bytes() {
            v = v.checked_mul(10)?.checked_add((b - b'0') as i128)?;
        }
        let first_dropped = if digits.len() >= cut {
            digits.as_bytes()[keep]
        } else {
            b'0'
        };
        if digits.len() >= cut && first_dropped >= b'5' {
            v += 1;
        }
    }
    let v = if neg { -v } else { v };
    i64::try_from(v).ok()
}

fn fmt_number(v: f64) -> String {
    let mut s = format!("{v:.6}");
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    if s == "-0" {
        s = "0".into();
    }
    s
}

// ---------------------------------------------------------------- nodes

impl Node {
    pub fn atom(pre: impl Into<String>, a: Atom) -> Node {
        Node {
            pre: pre.into().into(),
            kind: Kind::Atom(a),
        }
    }

    /// A new one-line list `(head a b c)` with single spaces, and no whitespace in front.
    pub fn list(head: &str, atoms: Vec<Atom>) -> Node {
        let mut items = vec![Node::atom("", Atom::symbol(head))];
        items.extend(atoms.into_iter().map(|a| Node::atom(" ", a)));
        Node {
            pre: String::new().into(),
            kind: Kind::List(Box::new(List {
                items,
                close_pre: String::new().into(),
            })),
        }
    }

    pub fn as_atom(&self) -> Option<&Atom> {
        match &self.kind {
            Kind::Atom(a) => Some(a),
            Kind::List(_) => None,
        }
    }

    pub fn as_list(&self) -> Option<&List> {
        match &self.kind {
            Kind::List(l) => Some(l),
            Kind::Atom(_) => None,
        }
    }

    pub fn as_list_mut(&mut self) -> Option<&mut List> {
        match &mut self.kind {
            Kind::List(l) => Some(l),
            Kind::Atom(_) => None,
        }
    }

    /// The head symbol of a list, `None` for an atom or an empty list.
    pub fn head(&self) -> Option<&str> {
        self.as_list()?.head()
    }
}

impl List {
    pub fn head(&self) -> Option<&str> {
        match &self.items.first()?.kind {
            Kind::Atom(a) if !a.is_quoted() => Some(a.raw.as_str()),
            _ => None,
        }
    }

    /// Items after the head.
    pub fn args(&self) -> &[Node] {
        if self.items.is_empty() {
            &[]
        } else {
            &self.items[1..]
        }
    }

    /// The atom at argument position `i` (0 = first after the head).
    pub fn arg(&self, i: usize) -> Option<&Atom> {
        self.args().get(i)?.as_atom()
    }

    /// Child lists with this head.
    pub fn children<'a>(&'a self, head: &'a str) -> impl Iterator<Item = &'a List> + 'a {
        self.args()
            .iter()
            .filter_map(move |n| n.as_list().filter(|l| l.head() == Some(head)))
    }

    /// All child lists.
    pub fn lists(&self) -> impl Iterator<Item = &List> {
        self.args().iter().filter_map(|n| n.as_list())
    }

    /// The first child list with this head.
    pub fn child(&self, head: &str) -> Option<&List> {
        self.lists().find(|l| l.head() == Some(head))
    }

    pub fn child_mut(&mut self, head: &str) -> Option<&mut List> {
        self.items
            .iter_mut()
            .skip(1)
            .filter_map(|n| n.as_list_mut())
            .find(|l| l.head() == Some(head))
    }

    /// True when a bare symbol `flag` is an argument (e.g. `locked` in `(footprint "x" locked ...)`).
    pub fn has_flag(&self, flag: &str) -> bool {
        self.args()
            .iter()
            .any(|n| n.as_atom().is_some_and(|a| !a.is_quoted() && a.raw == flag))
    }

    /// Indentation of this list's child lists: the whitespace after the last newline in the `pre` of the
    /// first child that starts on a new line. `None` when every child is on the opening line.
    pub fn child_indent(&self) -> Option<&str> {
        self.items
            .iter()
            .find_map(|n| n.pre.rfind('\n').map(|i| &n.pre[i + 1..]))
    }

    /// Append `node` as a child on its own line, indented like the other children (or one tab deeper than
    /// `parent_indent` when there are none), and keep the closing parenthesis where it was.
    pub fn push_child(&mut self, mut node: Node, parent_indent: &str) {
        let indent = match self.child_indent() {
            Some(i) => i.to_string(),
            None => format!("{parent_indent}\t"),
        };
        node.pre = format!("\n{indent}").into();
        reindent(&mut node, &indent);
        if !self.close_pre.contains('\n') {
            self.close_pre = format!("\n{parent_indent}").into();
        }
        self.items.push(node);
    }

    /// Insert `node` on its own line before item `index` (an index into `items`).
    pub fn insert_child(&mut self, index: usize, mut node: Node, parent_indent: &str) {
        let indent = match self.child_indent() {
            Some(i) => i.to_string(),
            None => format!("{parent_indent}\t"),
        };
        node.pre = format!("\n{indent}").into();
        reindent(&mut node, &indent);
        self.items.insert(index, node);
    }
}

/// Fix up newlines inside a node that was built for another depth: every `pre` with a newline gets the
/// indentation `indent` plus one tab per level below the node.
fn reindent(node: &mut Node, indent: &str) {
    fn walk(l: &mut List, depth_indent: &str) {
        let child = format!("{depth_indent}\t");
        for n in l.items.iter_mut() {
            if n.pre.contains('\n') {
                n.pre = format!("\n{child}").into();
            }
            if let Kind::List(sub) = &mut n.kind {
                walk(sub, &child);
            }
        }
        if l.close_pre.contains('\n') {
            l.close_pre = format!("\n{depth_indent}").into();
        }
    }
    if let Kind::List(l) = &mut node.kind {
        walk(l, indent);
    }
}

// ---------------------------------------------------------------- parse

pub fn parse(text: &str) -> Result<Document, ParseError> {
    let b = text.as_bytes();
    let mut pos = 0;
    let mut nodes = Vec::new();
    // Stack of open lists: (pre, items).
    let mut stack: Vec<(String, Vec<Node>, usize)> = Vec::new();
    loop {
        let ws_start = pos;
        while pos < b.len() && is_ws(b[pos]) {
            pos += 1;
        }
        let pre = &text[ws_start..pos];
        if pos == b.len() {
            if let Some((_, _, open)) = stack.last() {
                return Err(ParseError {
                    offset: *open,
                    message: "unclosed list".into(),
                });
            }
            if nodes.is_empty() {
                return Err(ParseError {
                    offset: pos,
                    message: "empty document".into(),
                });
            }
            return Ok(Document {
                nodes,
                trailing: pre.to_string().into(),
            });
        }
        match b[pos] {
            b'(' => {
                stack.push((pre.to_string(), Vec::new(), pos));
                pos += 1;
            }
            b')' => {
                let Some((lpre, mut items, _)) = stack.pop() else {
                    return Err(ParseError {
                        offset: pos,
                        message: "unexpected ')'".into(),
                    });
                };
                pos += 1;
                items.shrink_to_fit();
                let node = Node {
                    pre: lpre.into(),
                    kind: Kind::List(Box::new(List {
                        items,
                        close_pre: pre.into(),
                    })),
                };
                match stack.last_mut() {
                    Some((_, items, _)) => items.push(node),
                    None => nodes.push(node),
                }
            }
            b'"' => {
                let start = pos;
                pos += 1;
                loop {
                    match b.get(pos) {
                        None => {
                            return Err(ParseError {
                                offset: start,
                                message: "unterminated string".into(),
                            })
                        }
                        Some(b'\\') => pos += 2,
                        Some(b'"') => {
                            pos += 1;
                            break;
                        }
                        Some(_) => pos += 1,
                    }
                }
                if pos > b.len() {
                    return Err(ParseError {
                        offset: start,
                        message: "unterminated string".into(),
                    });
                }
                push_atom(&mut stack, &mut nodes, pre, &text[start..pos], start)?;
            }
            _ => {
                let start = pos;
                while pos < b.len()
                    && !is_ws(b[pos])
                    && b[pos] != b'('
                    && b[pos] != b')'
                    && b[pos] != b'"'
                {
                    pos += 1;
                }
                push_atom(&mut stack, &mut nodes, pre, &text[start..pos], start)?;
            }
        }
    }
}

fn push_atom(
    stack: &mut [(String, Vec<Node>, usize)],
    nodes: &mut Vec<Node>,
    pre: &str,
    raw: &str,
    offset: usize,
) -> Result<(), ParseError> {
    let node = Node::atom(
        pre,
        Atom {
            raw: raw.to_string().into(),
        },
    );
    match stack.last_mut() {
        Some((_, items, _)) => {
            items.push(node);
            Ok(())
        }
        None if nodes.is_empty() => Err(ParseError {
            offset,
            message: "atom outside any list".into(),
        }),
        None => {
            nodes.push(node);
            Ok(())
        }
    }
}

fn is_ws(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\r')
}

// ---------------------------------------------------------------- print

impl Document {
    pub fn print(&self) -> String {
        let mut out = String::new();
        for n in &self.nodes {
            print_node(n, &mut out);
        }
        out.push_str(&self.trailing);
        out
    }

    /// The first top-level list (the `(kicad_pcb ...)` of a board file).
    pub fn root(&self) -> Option<&List> {
        self.nodes.iter().find_map(|n| n.as_list())
    }

    pub fn root_mut(&mut self) -> Option<&mut List> {
        self.nodes.iter_mut().find_map(|n| n.as_list_mut())
    }
}

fn print_node(n: &Node, out: &mut String) {
    // Iterative printing keeps deep files off the call stack.
    enum Step<'a> {
        Open(&'a Node),
        Close(&'a List),
    }
    let mut todo = vec![Step::Open(n)];
    while let Some(step) = todo.pop() {
        match step {
            Step::Open(n) => {
                out.push_str(&n.pre);
                match &n.kind {
                    Kind::Atom(a) => out.push_str(&a.raw),
                    Kind::List(l) => {
                        out.push('(');
                        todo.push(Step::Close(l));
                        for c in l.items.iter().rev() {
                            todo.push(Step::Open(c));
                        }
                    }
                }
            }
            Step::Close(l) => {
                out.push_str(&l.close_pre);
                out.push(')');
            }
        }
    }
}

impl std::fmt::Display for Node {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut s = String::new();
        print_node(self, &mut s);
        f.write_str(s.trim_start())
    }
}

/// Debug aid: a node on one line, whitespace collapsed.
pub fn compact(n: &Node) -> String {
    let mut out = String::new();
    fn go(n: &Node, out: &mut String) {
        match &n.kind {
            Kind::Atom(a) => {
                let _ = write!(out, "{}", a.raw);
            }
            Kind::List(l) => {
                out.push('(');
                for (i, c) in l.items.iter().enumerate() {
                    if i > 0 {
                        out.push(' ');
                    }
                    go(c, out);
                }
                out.push(')');
            }
        }
    }
    go(n, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rt(s: &str) {
        assert_eq!(parse(s).unwrap().print(), s);
    }

    #[test]
    fn round_trips_exactly() {
        rt("(a)");
        rt("(kicad_pcb\n\t(version 20260206)\n\t(generator \"pcbnew\")\n)\n");
        rt("  ( a  b\t\"c d\"  ( e ) )  \n\n");
        rt("(s \"esc \\\" \\\\ \\n (\" x)");
        rt("(a)(b)");
        rt("(a\r\n\t(b 1.5 -2e-3)\r\n)\r\n");
        rt("(fp_text user \"${REFERENCE}\" (at 0 0))");
    }

    #[test]
    fn errors_have_offsets() {
        assert_eq!(parse("(a (b)").unwrap_err().offset, 0);
        assert_eq!(parse("(a))").unwrap_err().offset, 3);
        assert_eq!(parse("(a \"x)").unwrap_err().offset, 3);
        assert!(parse("").is_err());
        assert!(parse("x (a)").is_err());
    }

    #[test]
    fn atoms_decode() {
        let d = parse("(x \"a\\\"b\\\\c\\nd\" 1.25 -0.000001 1e-3 90 \"\")").unwrap();
        let l = d.root().unwrap();
        assert_eq!(l.head(), Some("x"));
        assert_eq!(l.arg(0).unwrap().text(), "a\"b\\c\nd");
        assert_eq!(l.arg(1).unwrap().as_nm(), Some(1_250_000));
        assert_eq!(l.arg(2).unwrap().as_nm(), Some(-1));
        assert_eq!(l.arg(3).unwrap().as_nm(), Some(1_000));
        assert_eq!(l.arg(4).unwrap().as_decideg(), Some(900));
        assert_eq!(l.arg(5).unwrap().text(), "");
        assert_eq!(Atom::string("a\"b\\c\nd").raw, l.arg(0).unwrap().raw);
    }

    #[test]
    fn fixed_point() {
        assert_eq!(parse_fixed("0.1234565", 6), Some(123_457));
        assert_eq!(parse_fixed("-0.1234565", 6), Some(-123_457));
        assert_eq!(parse_fixed("12", 6), Some(12_000_000));
        assert_eq!(parse_fixed(".5", 6), Some(500_000));
        assert_eq!(parse_fixed("5.", 6), Some(5_000_000));
        assert_eq!(parse_fixed("abc", 6), None);
        assert_eq!(parse_fixed("-", 6), None);
        assert_eq!(parse_fixed("0.0000004", 6), Some(0));
    }

    #[test]
    fn numbers_print_like_kicad() {
        assert_eq!(Atom::mm(1_250_000).raw, "1.25");
        assert_eq!(Atom::mm(-1).raw, "-0.000001");
        assert_eq!(Atom::mm(3_000_000).raw, "3");
        assert_eq!(Atom::mm(0).raw, "0");
        assert_eq!(Atom::number(-0.0).raw, "0");
        assert_eq!(Atom::number(90.0).raw, "90");
    }

    #[test]
    fn push_child_indents() {
        let mut d = parse("(kicad_pcb\n\t(version 1)\n)\n").unwrap();
        let mut seg = Node::list("segment", vec![]);
        seg.as_list_mut().unwrap().push_child(
            Node::list("start", vec![Atom::mm(1_000_000), Atom::mm(0)]),
            "\t",
        );
        d.root_mut().unwrap().push_child(seg, "");
        assert_eq!(
            d.print(),
            "(kicad_pcb\n\t(version 1)\n\t(segment\n\t\t(start 1 0)\n\t)\n)\n"
        );
    }
}
