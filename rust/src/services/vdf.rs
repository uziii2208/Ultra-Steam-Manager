//! KeyValues (VDF) text parser.
//!
//! Clean-room port of `backend/Services/VdfTextParser.cs`: tokenizes quoted and
//! unquoted tokens, decodes `\n`, `\r`, `\t`, `\"` and `\\` escapes, skips `//`
//! line comments, and builds a nested key/value tree with case-insensitive
//! child lookup. Duplicate keys replace the previously stored node.

/// A node in a parsed VDF tree: either a scalar value or a container of
/// ordered `(key, child)` entries. Lookups match keys case-insensitively.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VdfNode {
    pub value: Option<String>,
    pub children: Vec<(String, VdfNode)>,
}

impl Drop for VdfNode {
    fn drop(&mut self) {
        // Tear down children iteratively so a deeply nested (possibly
        // malformed) tree cannot overflow the stack on drop.
        let mut pending = std::mem::take(&mut self.children);
        while let Some((_, mut child)) = pending.pop() {
            pending.append(&mut child.children);
        }
    }
}

impl VdfNode {
    /// Looks up a direct child by key, case-insensitively.
    pub fn get(&self, key: &str) -> Option<&VdfNode> {
        self.children
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, node)| node)
    }

    /// Returns the string value of a direct child, if present and scalar.
    pub fn get_string(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(|child| child.value.as_deref())
    }

    /// Parses a child's string value as `i64`, returning `fallback` otherwise.
    pub fn get_i64(&self, key: &str, fallback: i64) -> i64 {
        self.get_string(key)
            .and_then(|raw| raw.trim().parse::<i64>().ok())
            .unwrap_or(fallback)
    }

    /// Parses a child's string value as `i32`, returning `fallback` otherwise.
    pub fn get_i32(&self, key: &str, fallback: i32) -> i32 {
        self.get_string(key)
            .and_then(|raw| raw.trim().parse::<i32>().ok())
            .unwrap_or(fallback)
    }

    /// Reads a child as a boolean: `"1"` or case-insensitive `"true"` are
    /// true; any other present value is false; a missing child yields
    /// `fallback`.
    pub fn get_bool(&self, key: &str, fallback: bool) -> bool {
        let Some(raw) = self.get_string(key) else {
            return fallback;
        };
        raw == "1" || raw.eq_ignore_ascii_case("true")
    }

    /// Returns the ordered child entries.
    pub fn children(&self) -> &[(String, VdfNode)] {
        &self.children
    }
}

/// Parses VDF/ACF text into a tree. Empty or whitespace-only input yields an
/// empty root node.
pub fn parse(text: &str) -> VdfNode {
    if text.trim().is_empty() {
        return VdfNode::default();
    }

    let chars: Vec<char> = text.chars().collect();
    let mut reader = TokenReader { chars, idx: 0 };

    // Arena of nodes: index 0 is the root. Open containers live on `stack`
    // until their closing brace is seen (or EOF unwinds them), at which point
    // they are attached to their parent. This keeps parsing iterative so
    // arbitrarily deep malformed input cannot overflow the call stack.
    let mut nodes: Vec<VdfNode> = vec![VdfNode::default()];
    let mut stack: Vec<OpenBlock> = Vec::new();

    loop {
        reader.skip_whitespace_and_comments();
        let Some(ch) = reader.peek() else {
            break;
        };

        if ch == '}' {
            reader.idx += 1;
            close_block(&mut nodes, &mut stack);
            continue;
        }

        let Some(key) = reader.read_token() else {
            break;
        };

        reader.skip_whitespace_and_comments();
        let Some(ch) = reader.peek() else {
            break;
        };

        if ch == '{' {
            reader.idx += 1;
            let parent_idx = stack.last().map_or(0, |block| block.node_idx);
            let node_idx = nodes.len();
            nodes.push(VdfNode::default());
            stack.push(OpenBlock {
                node_idx,
                parent_idx,
                key,
            });
        } else if ch == '}' {
            reader.idx += 1;
            close_block(&mut nodes, &mut stack);
        } else {
            let value = reader.read_token().unwrap_or_default();
            let current_idx = stack.last().map_or(0, |block| block.node_idx);
            set_child(
                &mut nodes[current_idx],
                key,
                VdfNode {
                    value: Some(value),
                    children: Vec::new(),
                },
            );
        }
    }

    // Unclosed blocks at EOF: attach innermost-first so partial content under
    // a malformed block is retained rather than dropped.
    while !stack.is_empty() {
        close_block(&mut nodes, &mut stack);
    }

    nodes.swap_remove(0)
}

/// Parses a VDF/ACF file. A missing or unreadable file yields an empty root.
pub fn parse_file(path: &std::path::Path) -> VdfNode {
    let Ok(bytes) = std::fs::read(path) else {
        return VdfNode::default();
    };
    let text = String::from_utf8_lossy(&bytes);
    // Match .NET's File.ReadAllText, which strips a UTF-8 BOM.
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    parse(text)
}

struct OpenBlock {
    node_idx: usize,
    parent_idx: usize,
    key: String,
}

fn close_block(nodes: &mut [VdfNode], stack: &mut Vec<OpenBlock>) {
    if let Some(block) = stack.pop() {
        let node = std::mem::take(&mut nodes[block.node_idx]);
        set_child(&mut nodes[block.parent_idx], block.key, node);
    }
}

/// Inserts or replaces a child by case-insensitive key. Replacing keeps the
/// original entry position, matching the reference dictionary behavior.
fn set_child(container: &mut VdfNode, key: String, node: VdfNode) {
    if let Some(entry) = container
        .children
        .iter_mut()
        .find(|(existing, _)| existing.eq_ignore_ascii_case(&key))
    {
        entry.1 = node;
    } else {
        container.children.push((key, node));
    }
}

struct TokenReader {
    chars: Vec<char>,
    idx: usize,
}

impl TokenReader {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.idx).copied()
    }

    fn skip_whitespace_and_comments(&mut self) {
        while let Some(ch) = self.peek() {
            if ch.is_whitespace() {
                self.idx += 1;
                continue;
            }
            if ch == '/' && self.chars.get(self.idx + 1) == Some(&'/') {
                self.idx += 2;
                while let Some(comment_ch) = self.peek() {
                    if comment_ch == '\n' || comment_ch == '\r' {
                        break;
                    }
                    self.idx += 1;
                }
                continue;
            }
            break;
        }
    }

    fn read_token(&mut self) -> Option<String> {
        self.skip_whitespace_and_comments();
        let first = self.peek()?;

        if first == '"' {
            self.idx += 1;
            let mut out = String::new();
            while let Some(ch) = self.peek() {
                self.idx += 1;
                if ch == '\\' {
                    if let Some(next) = self.peek() {
                        self.idx += 1;
                        out.push(match next {
                            'n' => '\n',
                            'r' => '\r',
                            't' => '\t',
                            '"' => '"',
                            '\\' => '\\',
                            other => other,
                        });
                    }
                } else if ch == '"' {
                    break;
                } else {
                    out.push(ch);
                }
            }
            return Some(out);
        }

        let start = self.idx;
        while let Some(ch) = self.peek() {
            if ch.is_whitespace() || ch == '{' || ch == '}' || ch == '"' {
                break;
            }
            self.idx += 1;
        }

        if self.idx > start {
            let token: String = self.chars[start..self.idx].iter().collect();
            Some(token)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // Brief's verbatim test uses `assert_eq!(..., false)`.
    #[allow(clippy::bool_assert_comparison)]
    fn parses_nested_vdf_with_escapes_and_comments() {
        let src = r#"
        // comment
        "users"
        {
            "76561198000000000"
            {
                "AccountName"   "player_one"
                "PersonaName"   "Nguyễn \"An\""
                "MostRecent"    "1"
                "Timestamp"     "1700000000"
            }
            "76561198000000001"
            {
                "AccountName" "second"
                "MostRecent" "0"
            }
        }
        "#;
        let root = parse(src);
        let users = root.get("USERS").unwrap();
        assert_eq!(users.children().len(), 2);
        let u = users.get("76561198000000000").unwrap();
        assert_eq!(u.get_string("accountname"), Some("player_one"));
        assert_eq!(u.get_string("PersonaName"), Some("Nguyễn \"An\""));
        assert_eq!(u.get_i64("timestamp", 0), 1700000000);
        assert!(u.get_bool("mostrecent", false));
        assert_eq!(
            users
                .get("76561198000000001")
                .unwrap()
                .get_bool("MostRecent", true),
            false
        );
    }

    #[test]
    fn handles_unquoted_tokens_and_missing_file() {
        let root = parse("AppState { appid 730 name \"Counter-Strike 2\" }");
        let st = root.get("appstate").unwrap();
        assert_eq!(st.get_i32("appid", 0), 730);
        assert_eq!(st.get_string("name"), Some("Counter-Strike 2"));
        assert_eq!(parse("").children().len(), 0);
        assert_eq!(
            parse_file(std::path::Path::new("/definitely/missing.vdf"))
                .children()
                .len(),
            0
        );
    }

    #[test]
    fn decodes_all_escape_sequences() {
        let root = parse(r#""k" "line1\nline2\r\t\\ \"q\"""#);
        assert_eq!(root.get_string("k"), Some("line1\nline2\r\t\\ \"q\""));
    }

    #[test]
    fn get_bool_accepts_true_case_insensitive_and_falls_back() {
        let root = parse(r#""a" "TRUE" "b" "1" "c" "yes""#);
        assert!(root.get_bool("a", false));
        assert!(root.get_bool("b", false));
        assert!(!root.get_bool("c", true));
        assert!(root.get_bool("missing", true));
        assert_eq!(root.get_i32("missing", 42), 42);
        assert_eq!(root.get_i64("missing", -7), -7);
    }

    #[test]
    fn duplicate_key_replaces_previous_node() {
        let root = parse(r#""k" "first" "k" "second""#);
        assert_eq!(root.children().len(), 1);
        assert_eq!(root.get_string("k"), Some("second"));

        let root = parse(r#""blk" { "a" "1" } "BLK" { "b" "2" }"#);
        assert_eq!(root.children().len(), 1);
        let blk = root.get("blk").unwrap();
        assert!(blk.get("a").is_none());
        assert_eq!(blk.get_string("b"), Some("2"));
    }

    #[test]
    fn malformed_input_terminates_gracefully() {
        // Unterminated quote, unclosed braces, stray braces/tokens.
        let root = parse(r#""a" "unterminated"#);
        assert_eq!(root.get_string("a"), Some("unterminated"));

        let root = parse(r#""a" { "b" "c""#);
        assert_eq!(root.get("a").unwrap().get_string("b"), Some("c"));

        let root = parse(r#"} } "a" "1""#);
        assert_eq!(root.get_string("a"), Some("1"));

        // A stray opening brace is not a token: parsing stops without panicking.
        let root = parse(r#"{ "a" "1""#);
        assert!(root.children().is_empty());

        let root = parse(r#""trailing_key""#);
        assert_eq!(root.children().len(), 0);

        // Deeply nested unclosed blocks are unwound iteratively.
        let deep = r#""k" {"#.repeat(10_000);
        let root = parse(&deep);
        assert!(root.get("k").is_some());
    }

    #[test]
    fn parses_existing_file_and_ignores_crlf_comments() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("libraryfolders.vdf");
        std::fs::write(
            &path,
            "\"libraryfolders\"\r\n{\r\n// comment\r\n\"0\" { \"path\" \"/games\" }\r\n}\r\n",
        )
        .unwrap();
        let root = parse_file(&path);
        let lib = root.get("libraryfolders").unwrap();
        assert_eq!(lib.get("0").unwrap().get_string("path"), Some("/games"));
    }
}
