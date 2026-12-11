//! A YAML 1.2 reader for factory files.
//!
//! Open Factory Spec §3 requires duplicate mapping keys to be rejected, and the blueprint orders
//! stages and gates by mapping key order. Common YAML-to-serde paths silently keep the last
//! duplicate or lose order, so this module builds its own tree from the parser's events. Every
//! node keeps its position, so diagnostics can name a line and column.

use serde_json::{Map, Number, Value};
use std::collections::HashMap;
use yaml_rust2::parser::{Event, MarkedEventReceiver, Parser, Tag};
use yaml_rust2::scanner::{Marker, TScalarStyle};

/// A 1-based line and column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Pos {
    pub line: usize,
    pub col: usize,
}

impl Pos {
    fn from_marker(m: &Marker) -> Self {
        Pos {
            line: m.line().max(1),
            col: m.col() + 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Seq(Vec<Node>),
    /// Entries in file order. Each entry keeps the key's position.
    Map(Vec<(String, Pos, Node)>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub kind: Kind,
    pub pos: Pos,
}

/// A problem found while reading YAML. `rule` is a diagnostic rule id.
#[derive(Debug, Clone, PartialEq)]
pub struct YamlError {
    pub rule: &'static str,
    pub message: String,
    pub pointer: String,
    pub pos: Pos,
}

/// Aliases may not expand a document past this many nodes. This stops alias bombs.
const MAX_NODES: usize = 200_000;

/// A parsed document and the position of every value, keyed by JSON pointer.
#[derive(Debug, Clone, Default)]
pub struct Document {
    pub value: Value,
    pub positions: HashMap<String, Pos>,
    /// Positions of mapping keys, keyed by the pointer of the value they introduce.
    pub key_positions: HashMap<String, Pos>,
}

impl Document {
    /// The best position for a pointer: the key that introduces it, else the value, else the
    /// nearest ancestor.
    pub fn pos(&self, pointer: &str) -> Option<Pos> {
        let mut p = pointer.to_string();
        loop {
            if let Some(pos) = self.key_positions.get(&p).or_else(|| self.positions.get(&p)) {
                return Some(*pos);
            }
            {
                let i = p.rfind('/')?;
                p.truncate(i)
            }
        }
    }
}

/// Parses one YAML document. An empty stream is `null`. More than one document is an error.
pub fn parse(text: &str) -> Result<Node, Vec<YamlError>> {
    let mut b = Builder::default();
    let mut parser = Parser::new_from_str(text);
    if let Err(e) = parser.load(&mut b, true) {
        return Err(vec![YamlError {
            rule: "yaml-syntax",
            message: format!("YAML syntax error: {}", e.info()),
            pointer: String::new(),
            pos: Pos::from_marker(e.marker()),
        }]);
    }
    if b.documents > 1 {
        b.errors.push(YamlError {
            rule: "yaml-syntax",
            message: "a factory file holds exactly one YAML document".into(),
            pointer: String::new(),
            pos: b.second_doc.unwrap_or_default(),
        });
    }
    if !b.errors.is_empty() {
        return Err(b.errors);
    }
    Ok(b.root.unwrap_or(Node {
        kind: Kind::Null,
        pos: Pos { line: 1, col: 1 },
    }))
}

/// Parses a document and converts it to JSON with a position index.
pub fn parse_document(text: &str) -> Result<Document, Vec<YamlError>> {
    let node = parse(text)?;
    Ok(to_document(&node))
}

pub fn to_document(node: &Node) -> Document {
    let mut doc = Document::default();
    doc.value = convert(node, "", &mut doc);
    doc
}

fn convert(node: &Node, pointer: &str, doc: &mut Document) -> Value {
    doc.positions.insert(pointer.to_string(), node.pos);
    match &node.kind {
        Kind::Null => Value::Null,
        Kind::Bool(b) => Value::Bool(*b),
        Kind::Int(i) => Value::Number((*i).into()),
        Kind::Float(f) => Number::from_f64(*f).map(Value::Number).unwrap_or(Value::Null),
        Kind::Str(s) => Value::String(s.clone()),
        Kind::Seq(items) => Value::Array(
            items
                .iter()
                .enumerate()
                .map(|(i, n)| convert(n, &format!("{pointer}/{i}"), doc))
                .collect(),
        ),
        Kind::Map(entries) => {
            let mut m = Map::new();
            for (k, kpos, v) in entries {
                let child = format!("{pointer}/{}", escape_pointer(k));
                doc.key_positions.insert(child.clone(), *kpos);
                let value = convert(v, &child, doc);
                m.insert(k.clone(), value);
            }
            Value::Object(m)
        }
    }
}

/// Escapes one JSON pointer reference token (RFC 6901).
pub fn escape_pointer(token: &str) -> String {
    token.replace('~', "~0").replace('/', "~1")
}

enum Frame {
    Seq {
        anchor: usize,
        pos: Pos,
        items: Vec<Node>,
    },
    Map {
        anchor: usize,
        pos: Pos,
        entries: Vec<(String, Pos, Node)>,
        pending_key: Option<(String, Pos)>,
        bad_key: bool,
    },
}

#[derive(Default)]
struct Builder {
    stack: Vec<Frame>,
    root: Option<Node>,
    anchors: HashMap<usize, Node>,
    errors: Vec<YamlError>,
    documents: usize,
    second_doc: Option<Pos>,
    nodes: usize,
}

impl Builder {
    fn pointer(&self) -> String {
        let mut p = String::new();
        for f in &self.stack {
            match f {
                Frame::Seq { items, .. } => p.push_str(&format!("/{}", items.len())),
                Frame::Map {
                    pending_key: Some((k, _)),
                    ..
                } => {
                    p.push('/');
                    p.push_str(&escape_pointer(k));
                }
                Frame::Map { .. } => {}
            }
        }
        p
    }

    fn count(&mut self, n: usize, pos: Pos) -> bool {
        self.nodes += n;
        if self.nodes > MAX_NODES {
            if !self.errors.iter().any(|e| e.rule == "yaml-too-large") {
                self.errors.push(YamlError {
                    rule: "yaml-too-large",
                    message: format!("the document expands to more than {MAX_NODES} nodes"),
                    pointer: String::new(),
                    pos,
                });
            }
            return false;
        }
        true
    }

    fn push_node(&mut self, node: Node) {
        let pointer = self.pointer();
        match self.stack.last_mut() {
            None => self.root = Some(node),
            Some(Frame::Seq { items, .. }) => items.push(node),
            Some(Frame::Map {
                entries,
                pending_key,
                bad_key,
                ..
            }) => match pending_key.take() {
                Some((k, kpos)) => {
                    if entries.iter().any(|(existing, _, _)| *existing == k) {
                        self.errors.push(YamlError {
                            rule: "yaml-duplicate-key",
                            message: format!("duplicate mapping key `{k}`"),
                            pointer,
                            pos: kpos,
                        });
                    } else {
                        entries.push((k, kpos, node));
                    }
                }
                None if *bad_key => *bad_key = false,
                None => {
                    // This node is a key.
                    let pos = node.pos;
                    match key_string(&node) {
                        Some(k) => *pending_key = Some((k, pos)),
                        None => {
                            *bad_key = true;
                            self.errors.push(YamlError {
                                rule: "yaml-syntax",
                                message: "mapping keys must be strings, numbers, or booleans".into(),
                                pointer,
                                pos,
                            });
                        }
                    }
                }
            },
        }
    }

    fn remember(&mut self, anchor: usize, node: &Node) {
        if anchor > 0 {
            self.anchors.insert(anchor, node.clone());
        }
    }
}

fn key_string(n: &Node) -> Option<String> {
    match &n.kind {
        Kind::Str(s) => Some(s.clone()),
        Kind::Int(i) => Some(i.to_string()),
        Kind::Bool(b) => Some(b.to_string()),
        Kind::Float(f) => Some(f.to_string()),
        _ => None,
    }
}

fn node_count(n: &Node) -> usize {
    match &n.kind {
        Kind::Seq(items) => 1 + items.iter().map(node_count).sum::<usize>(),
        Kind::Map(entries) => 1 + entries.iter().map(|(_, _, v)| node_count(v)).sum::<usize>(),
        _ => 1,
    }
}

impl MarkedEventReceiver for Builder {
    fn on_event(&mut self, ev: Event, mark: Marker) {
        let pos = Pos::from_marker(&mark);
        match ev {
            Event::DocumentStart => {
                self.documents += 1;
                if self.documents == 2 {
                    self.second_doc = Some(pos);
                }
            }
            Event::Scalar(value, style, anchor, tag) => {
                if !self.count(1, pos) {
                    return;
                }
                let kind = match resolve_scalar(&value, style, tag.as_ref()) {
                    Ok(k) => k,
                    Err(msg) => {
                        let pointer = self.pointer();
                        self.errors.push(YamlError {
                            rule: "yaml-syntax",
                            message: msg,
                            pointer,
                            pos,
                        });
                        Kind::Null
                    }
                };
                let node = Node { kind, pos };
                self.remember(anchor, &node);
                self.push_node(node);
            }
            Event::Alias(id) => {
                let node = match self.anchors.get(&id) {
                    Some(n) => n.clone(),
                    None => Node { kind: Kind::Null, pos },
                };
                if !self.count(node_count(&node), pos) {
                    return;
                }
                self.push_node(node);
            }
            Event::SequenceStart(anchor, tag) => {
                check_collection_tag(&mut self.errors, tag.as_ref(), "seq", pos);
                self.stack.push(Frame::Seq {
                    anchor,
                    pos,
                    items: Vec::new(),
                });
            }
            Event::MappingStart(anchor, tag) => {
                check_collection_tag(&mut self.errors, tag.as_ref(), "map", pos);
                self.stack.push(Frame::Map {
                    anchor,
                    pos,
                    entries: Vec::new(),
                    pending_key: None,
                    bad_key: false,
                });
            }
            Event::SequenceEnd => {
                if let Some(Frame::Seq { anchor, pos, items }) = self.stack.pop() {
                    let node = Node {
                        kind: Kind::Seq(items),
                        pos,
                    };
                    self.count(1, pos);
                    self.remember(anchor, &node);
                    self.push_node(node);
                }
            }
            Event::MappingEnd => {
                if let Some(Frame::Map {
                    anchor, pos, entries, ..
                }) = self.stack.pop()
                {
                    let node = Node {
                        kind: Kind::Map(entries),
                        pos,
                    };
                    self.count(1, pos);
                    self.remember(anchor, &node);
                    self.push_node(node);
                }
            }
            _ => {}
        }
    }
}

fn check_collection_tag(errors: &mut Vec<YamlError>, tag: Option<&Tag>, want: &str, pos: Pos) {
    if let Some(t) = tag
        && !(t.handle == "tag:yaml.org,2002:" && t.suffix == want)
    {
        errors.push(YamlError {
            rule: "yaml-syntax",
            message: format!("unsupported YAML tag `{}{}`", t.handle, t.suffix),
            pointer: String::new(),
            pos,
        });
    }
}

/// Resolves a scalar with the YAML 1.2 core schema. Quoted and block scalars are strings.
pub fn resolve_scalar(value: &str, style: TScalarStyle, tag: Option<&Tag>) -> Result<Kind, String> {
    if let Some(t) = tag {
        if t.handle != "tag:yaml.org,2002:" && t.handle != "!!" {
            return Err(format!("unsupported YAML tag `{}{}`", t.handle, t.suffix));
        }
        return match t.suffix.as_str() {
            "str" => Ok(Kind::Str(value.to_string())),
            "null" => plain_null(value)
                .then_some(Kind::Null)
                .ok_or_else(|| format!("`{value}` is not a null")),
            "bool" => plain_bool(value)
                .map(Kind::Bool)
                .ok_or_else(|| format!("`{value}` is not a boolean")),
            "int" => plain_int(value)
                .map(Kind::Int)
                .ok_or_else(|| format!("`{value}` is not an integer")),
            "float" => plain_float(value)
                .or_else(|| plain_int(value).map(|i| i as f64))
                .map(Kind::Float)
                .ok_or_else(|| format!("`{value}` is not a number")),
            other => Err(format!("unsupported YAML tag `!!{other}`")),
        }
        .and_then(finite);
    }
    if style != TScalarStyle::Plain {
        return Ok(Kind::Str(value.to_string()));
    }
    if plain_null(value) {
        return Ok(Kind::Null);
    }
    if let Some(b) = plain_bool(value) {
        return Ok(Kind::Bool(b));
    }
    if let Some(i) = plain_int(value) {
        return Ok(Kind::Int(i));
    }
    if let Some(f) = plain_float(value) {
        return finite(Kind::Float(f));
    }
    Ok(Kind::Str(value.to_string()))
}

fn finite(k: Kind) -> Result<Kind, String> {
    match k {
        Kind::Float(f) if !f.is_finite() => Err("infinite and NaN numbers cannot be represented in JSON".into()),
        k => Ok(k),
    }
}

fn plain_null(v: &str) -> bool {
    matches!(v, "" | "~" | "null" | "Null" | "NULL")
}

fn plain_bool(v: &str) -> Option<bool> {
    match v {
        "true" | "True" | "TRUE" => Some(true),
        "false" | "False" | "FALSE" => Some(false),
        _ => None,
    }
}

fn plain_int(v: &str) -> Option<i64> {
    if let Some(oct) = v.strip_prefix("0o") {
        return (!oct.is_empty() && oct.bytes().all(|b| (b'0'..=b'7').contains(&b)))
            .then(|| i64::from_str_radix(oct, 8).ok())
            .flatten();
    }
    if let Some(hex) = v.strip_prefix("0x") {
        return (!hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| i64::from_str_radix(hex, 16).ok())
            .flatten();
    }
    let digits = v.strip_prefix(['-', '+']).unwrap_or(v);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    v.parse().ok()
}

fn plain_float(v: &str) -> Option<f64> {
    let body = v.strip_prefix(['-', '+']).unwrap_or(v);
    let neg = v.starts_with('-');
    match body {
        ".inf" | ".Inf" | ".INF" => return Some(if neg { f64::NEG_INFINITY } else { f64::INFINITY }),
        ".nan" | ".NaN" | ".NAN" if body.len() == v.len() => return Some(f64::NAN),
        _ => {}
    }
    // [-+]? ( \. [0-9]+ | [0-9]+ ( \. [0-9]* )? ) ( [eE] [-+]? [0-9]+ )?
    let bytes = body.as_bytes();
    let mut i = 0;
    let int_start = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    let int_digits = i - int_start;
    let mut frac_digits = 0;
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        let s = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        frac_digits = i - s;
    }
    if int_digits == 0 && frac_digits == 0 {
        return None;
    }
    if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
        i += 1;
        if i < bytes.len() && (bytes[i] == b'-' || bytes[i] == b'+') {
            i += 1;
        }
        let s = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i == s {
            return None;
        }
    }
    if i != bytes.len() {
        return None;
    }
    v.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn keeps_key_order() {
        let d = parse_document("zeta: 1\nalpha: 2\nmid: 3\n").unwrap();
        let keys: Vec<_> = d.value.as_object().unwrap().keys().cloned().collect();
        assert_eq!(keys, ["zeta", "alpha", "mid"]);
    }

    #[test]
    fn rejects_duplicate_keys_with_position() {
        let e = parse("a: 1\nb:\n  c: 1\n  c: 2\n").unwrap_err();
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].rule, "yaml-duplicate-key");
        assert_eq!(e[0].pointer, "/b/c");
        assert_eq!(e[0].pos, Pos { line: 4, col: 3 });
    }

    #[test]
    fn core_schema_scalars() {
        let d = parse_document(
            "a: ~\nb: true\nc: 012\nd: 0x1f\ne: 1.5e3\nf: '1'\ng: yes\nh: \"null\"\ni: 0o17\nj: -.5\nk: 1.2.3\n",
        )
        .unwrap();
        assert_eq!(
            d.value,
            json!({"a": null, "b": true, "c": 12, "d": 31, "e": 1500.0, "f": "1",
                   "g": "yes", "h": "null", "i": 15, "j": -0.5, "k": "1.2.3"})
        );
    }

    #[test]
    fn non_finite_numbers_are_errors() {
        assert!(parse("a: .inf\n").is_err());
        assert!(parse("a: !!str .inf\n").is_ok());
    }

    #[test]
    fn aliases_expand_and_bombs_stop() {
        let d = parse_document("base: &b {x: 1}\nother: *b\n").unwrap();
        assert_eq!(d.value["other"], json!({"x": 1}));
        let mut bomb = String::from("a0: &a0 [x, x, x, x, x, x, x, x, x, x]\n");
        for i in 1..8 {
            let prev = i - 1;
            bomb.push_str(&format!(
                "a{i}: &a{i} [*a{prev}, *a{prev}, *a{prev}, *a{prev}, *a{prev}, *a{prev}, *a{prev}, *a{prev}, *a{prev}, *a{prev}]\n"
            ));
        }
        let e = parse(&bomb).unwrap_err();
        assert_eq!(e[0].rule, "yaml-too-large");
    }

    #[test]
    fn multiple_documents_are_rejected() {
        let e = parse("a: 1\n---\nb: 2\n").unwrap_err();
        assert_eq!(e[0].rule, "yaml-syntax");
    }

    #[test]
    fn syntax_errors_have_positions() {
        let e = parse("a: [1, 2\n").unwrap_err();
        assert_eq!(e[0].rule, "yaml-syntax");
        assert!(e[0].pos.line >= 1);
    }

    #[test]
    fn positions_point_at_keys() {
        let d = parse_document("a:\n  bb: 1\n").unwrap();
        assert_eq!(d.pos("/a/bb"), Some(Pos { line: 2, col: 3 }));
        assert_eq!(d.pos("/a/bb/missing"), Some(Pos { line: 2, col: 3 }));
    }

    #[test]
    fn empty_is_null() {
        assert_eq!(parse("").unwrap().kind, Kind::Null);
        assert_eq!(parse("# only a comment\n").unwrap().kind, Kind::Null);
    }
}
