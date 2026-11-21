//! Reading and writing Valve KeyValues text (the format used by `.vmf`, `.vmt`,
//! `.vdf`, `gameinfo.txt`, ...).
//!
//! The data model is deliberately simple: a [`Node`] has a name, an ordered list
//! of key/value pairs and an ordered list of child nodes. Order is preserved
//! because Hammer and VBSP care about it in a few places (e.g. `side` order).
//!
//! No dependencies, so it can be unit-tested anywhere.

use std::fmt;

/// One `name { "key" "value" ... child { ... } }` block.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Node {
    pub name: String,
    pub props: Vec<(String, String)>,
    pub children: Vec<Node>,
}

impl Node {
    pub fn new(name: impl Into<String>) -> Self {
        Node {
            name: name.into(),
            props: Vec::new(),
            children: Vec::new(),
        }
    }

    /// Builder-style: append a key/value pair.
    pub fn prop(mut self, key: impl Into<String>, value: impl ToString) -> Self {
        self.props.push((key.into(), value.to_string()));
        self
    }

    /// Builder-style: append a child block.
    pub fn child(mut self, child: Node) -> Self {
        self.children.push(child);
        self
    }

    /// Append a key/value pair (duplicates allowed, as in VMF `connections`).
    pub fn push_prop(&mut self, key: impl Into<String>, value: impl ToString) {
        self.props.push((key.into(), value.to_string()));
    }

    /// Set a key, replacing the first existing occurrence.
    pub fn set(&mut self, key: &str, value: impl ToString) {
        if let Some(p) = self.props.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case(key)) {
            p.1 = value.to_string();
        } else {
            self.props.push((key.to_string(), value.to_string()));
        }
    }

    pub fn add(&mut self, child: Node) {
        self.children.push(child);
    }

    /// Case-insensitive lookup of the first value for `key`.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.props
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.as_str())
    }

    pub fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> + 'a {
        self.children.iter().filter(move |c| c.name.eq_ignore_ascii_case(name))
    }

    pub fn first_child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|c| c.name.eq_ignore_ascii_case(name))
    }

    fn write_into(&self, out: &mut String, depth: usize) {
        let indent = "\t".repeat(depth);
        out.push_str(&indent);
        out.push_str(&self.name);
        out.push('\n');
        out.push_str(&indent);
        out.push_str("{\n");
        for (k, v) in &self.props {
            out.push_str(&indent);
            out.push('\t');
            out.push('"');
            out.push_str(&sanitize(k));
            out.push_str("\" \"");
            out.push_str(&sanitize(v));
            out.push_str("\"\n");
        }
        for c in &self.children {
            c.write_into(out, depth + 1);
        }
        out.push_str(&indent);
        out.push_str("}\n");
    }

    /// Serialize this node (and its children) as KeyValues text.
    pub fn to_text(&self) -> String {
        let mut s = String::new();
        self.write_into(&mut s, 0);
        s
    }
}

/// VMF/VDF strings can't contain double quotes or newlines.
fn sanitize(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '"' => '\'',
            '\n' | '\r' => ' ',
            c => c,
        })
        .collect()
}

/// Serialize a list of top-level blocks (a whole `.vmf` file).
pub fn write_document(nodes: &[Node]) -> String {
    let mut s = String::new();
    for n in nodes {
        n.write_into(&mut s, 0);
    }
    s
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParseError {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for ParseError {}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Str(String),
    Open,
    Close,
}

fn tokenize(text: &str) -> Result<Vec<(Tok, usize)>, ParseError> {
    let mut toks = Vec::new();
    let mut chars = text.chars().peekable();
    let mut line = 1usize;
    while let Some(&c) = chars.peek() {
        match c {
            '\n' => {
                line += 1;
                chars.next();
            }
            c if c.is_whitespace() => {
                chars.next();
            }
            '{' => {
                chars.next();
                toks.push((Tok::Open, line));
            }
            '}' => {
                chars.next();
                toks.push((Tok::Close, line));
            }
            '/' => {
                chars.next();
                if chars.peek() == Some(&'/') {
                    // line comment
                    while let Some(&c) = chars.peek() {
                        if c == '\n' {
                            break;
                        }
                        chars.next();
                    }
                } else {
                    // a bare word starting with '/'
                    let mut s = String::from("/");
                    while let Some(&c) = chars.peek() {
                        if c.is_whitespace() || c == '{' || c == '}' || c == '"' {
                            break;
                        }
                        s.push(c);
                        chars.next();
                    }
                    toks.push((Tok::Str(s), line));
                }
            }
            '[' => {
                // platform conditional like [$WIN32]; ignore it
                for c in chars.by_ref() {
                    if c == ']' {
                        break;
                    }
                }
            }
            '"' => {
                chars.next();
                let start = line;
                let mut s = String::new();
                loop {
                    match chars.next() {
                        None => {
                            return Err(ParseError {
                                line: start,
                                message: "unterminated string".into(),
                            })
                        }
                        Some('"') => break,
                        Some('\\') => match chars.peek() {
                            Some('"') => {
                                s.push('"');
                                chars.next();
                            }
                            Some('\\') => {
                                s.push('\\');
                                chars.next();
                            }
                            _ => s.push('\\'),
                        },
                        Some('\n') => {
                            line += 1;
                            s.push('\n');
                        }
                        Some(c) => s.push(c),
                    }
                }
                toks.push((Tok::Str(s), start));
            }
            _ => {
                let mut s = String::new();
                while let Some(&c) = chars.peek() {
                    if c.is_whitespace() || c == '{' || c == '}' || c == '"' {
                        break;
                    }
                    s.push(c);
                    chars.next();
                }
                toks.push((Tok::Str(s), line));
            }
        }
    }
    Ok(toks)
}

/// Parse KeyValues text. Returns a synthetic root node (empty name) whose
/// props/children are the top-level entries of the file.
pub fn parse(text: &str) -> Result<Node, ParseError> {
    let toks = tokenize(text)?;
    let mut stack: Vec<Node> = vec![Node::new("")];
    let mut i = 0;
    while i < toks.len() {
        match &toks[i].0 {
            Tok::Str(key) => match toks.get(i + 1).map(|t| &t.0) {
                Some(Tok::Open) => {
                    stack.push(Node::new(key.clone()));
                    i += 2;
                }
                Some(Tok::Str(val)) => {
                    stack.last_mut().unwrap().props.push((key.clone(), val.clone()));
                    i += 2;
                }
                _ => {
                    return Err(ParseError {
                        line: toks[i].1,
                        message: format!("key '{key}' has no value"),
                    })
                }
            },
            Tok::Close => {
                if stack.len() < 2 {
                    return Err(ParseError {
                        line: toks[i].1,
                        message: "unbalanced '}'".into(),
                    });
                }
                let n = stack.pop().unwrap();
                stack.last_mut().unwrap().children.push(n);
                i += 1;
            }
            Tok::Open => {
                // anonymous block; treat as child named ""
                stack.push(Node::new(""));
                i += 1;
            }
        }
    }
    if stack.len() != 1 {
        return Err(ParseError {
            line: toks.last().map(|t| t.1).unwrap_or(0),
            message: "missing '}'".into(),
        });
    }
    Ok(stack.pop().unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let n = Node::new("entity")
            .prop("id", 2)
            .prop("classname", "info_player_teamspawn")
            .child(Node::new("editor").prop("color", "220 30 220"));
        let text = write_document(std::slice::from_ref(&n));
        let root = parse(&text).unwrap();
        assert_eq!(root.children.len(), 1);
        assert_eq!(root.children[0], n);
    }

    #[test]
    fn parses_unquoted_comments_and_conditionals() {
        let text = r#"
            // comment
            "libraryfolders"
            {
                "0" { "path" "/home/jb/.local/share/Steam" "apps" { "440" "123" } }
                key value [$WIN32]
            }
        "#;
        let root = parse(text).unwrap();
        let lf = root.first_child("libraryfolders").unwrap();
        assert_eq!(lf.get("key"), Some("value"));
        let zero = lf.first_child("0").unwrap();
        assert_eq!(zero.get("path"), Some("/home/jb/.local/share/Steam"));
        assert_eq!(zero.first_child("apps").unwrap().get("440"), Some("123"));
    }

    #[test]
    fn sanitizes_quotes() {
        let n = Node::new("x").prop("k", "say \"hi\"");
        assert!(n.to_text().contains("\"say 'hi'\""));
    }

    #[test]
    fn errors_on_unbalanced() {
        assert!(parse("a { \"b\" \"c\"").is_err());
        assert!(parse("}").is_err());
    }
}
