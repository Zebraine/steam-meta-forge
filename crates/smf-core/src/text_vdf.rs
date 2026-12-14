use std::str::Chars;

use crate::CoreError;

const MAX_DEPTH: usize = 128;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextVdfNode {
    Map(Vec<(String, TextVdfNode)>),
    String(String),
}

impl TextVdfNode {
    pub fn as_map(&self) -> Option<&[(String, Self)]> {
        match self {
            Self::Map(entries) => Some(entries),
            Self::String(_) => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Map(_) => None,
            Self::String(value) => Some(value),
        }
    }

    pub fn get(&self, key: &str) -> Option<&Self> {
        self.as_map()?
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
    }

    pub fn get_ignore_ascii_case(&self, key: &str) -> Option<&Self> {
        self.as_map()?
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v)
    }
}

pub fn parse_text_vdf(input: &str) -> Result<TextVdfNode, CoreError> {
    let mut parser = Parser {
        chars: input.strip_prefix('\u{feff}').unwrap_or(input).chars(),
        len: input.len(),
    };
    parser.map(0)
}

struct Parser<'a> {
    chars: Chars<'a>,
    len: usize,
}

impl Parser<'_> {
    fn error(&self, reason: &str) -> CoreError {
        let offset = self.len - self.chars.as_str().len();
        CoreError::InvalidTextVdf(format!("{reason} at byte {offset}"))
    }

    fn skip_trivia(&mut self) {
        loop {
            self.chars = self.chars.as_str().trim_start().chars();
            if !self.chars.as_str().starts_with("//") {
                break;
            }
            self.chars.find(|c| matches!(c, '\r' | '\n'));
        }
    }

    fn map(&mut self, depth: usize) -> Result<TextVdfNode, CoreError> {
        if depth > MAX_DEPTH {
            return Err(self.error("maximum nesting depth exceeded"));
        }
        let mut entries = Vec::new();
        loop {
            self.skip_trivia();
            match self.chars.clone().next() {
                None if depth == 0 => break,
                None => return Err(self.error("unclosed '{'")),
                Some('}') if depth == 0 => return Err(self.error("unexpected '}'")),
                Some('}') => {
                    self.chars.next();
                    break;
                }
                _ => {}
            }
            let key = self.token()?;
            self.skip_trivia();
            let value = if self.chars.as_str().starts_with('{') {
                self.chars.next();
                self.map(depth + 1)?
            } else {
                TextVdfNode::String(self.token()?)
            };
            entries.push((key, value));
        }
        Ok(TextVdfNode::Map(entries))
    }

    fn token(&mut self) -> Result<String, CoreError> {
        if self.chars.as_str().starts_with('"') {
            self.chars.next();
            let mut value = String::new();
            while let Some(c) = self.chars.next() {
                match c {
                    '"' => return Ok(value),
                    '\\' => match self.chars.next() {
                        Some('n') => value.push('\n'),
                        Some('t') => value.push('\t'),
                        Some('r') => value.push('\r'),
                        Some(c @ ('\\' | '"')) => value.push(c),
                        Some(other) => {
                            value.push('\\');
                            value.push(other);
                        }
                        None => break,
                    },
                    _ => value.push(c),
                }
            }
            return Err(self.error("unclosed quoted string"));
        }

        let start = self.chars.as_str();
        while let Some(c) = self.chars.clone().next() {
            if c.is_whitespace()
                || matches!(c, '{' | '}' | '"')
                || self.chars.as_str().starts_with("//")
            {
                break;
            }
            self.chars.next();
        }
        let len = start.len() - self.chars.as_str().len();
        if len == 0 {
            return Err(self.error("expected a key or value"));
        }
        Ok(start[..len].to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_mixed_tokens_escapes_comments_and_duplicates_in_order() {
        let input = r#"// header
            "Root" // comment
            {
                quoted "中文 // \"\\\n\t" // comment
                block{ flag true// comment
                     empty "" }
                flag first flag second
            }"#;
        let doc = parse_text_vdf(&format!("\u{feff}{input}")).unwrap();
        assert!(doc.get("root").is_none());
        let root = doc.get_ignore_ascii_case("root").unwrap();
        assert_eq!(
            root.get("quoted").unwrap().as_str(),
            Some("中文 // \"\\\n\t")
        );
        assert_eq!(root.get("flag").unwrap().as_str(), Some("first"));
        assert_eq!(root.as_map().unwrap()[3].1.as_str(), Some("second"));
        let block = root.get("block").unwrap();
        assert_eq!(block.get("flag").unwrap().as_str(), Some("true"));
        assert_eq!(block.get("empty").unwrap().as_str(), Some(""));
    }

    #[test]
    fn reports_incomplete_and_unbalanced_input() {
        for input in [
            "a {",
            "a { b }",
            "a b }",
            "{",
            "a // no value",
            "\"abc",
            "a \"b\\",
        ] {
            assert!(
                matches!(parse_text_vdf(input), Err(CoreError::InvalidTextVdf(s)) if s.contains("byte")),
                "{input}"
            );
        }
    }

    #[test]
    fn nesting_is_bounded() {
        let nested = |n| format!("{}{}", "k {".repeat(n), "}".repeat(n));
        assert!(parse_text_vdf(&nested(MAX_DEPTH)).is_ok());
        assert!(
            matches!(parse_text_vdf(&nested(MAX_DEPTH + 1)), Err(CoreError::InvalidTextVdf(s)) if s.contains("depth"))
        );
    }
}
