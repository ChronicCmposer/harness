use std::path::Path;

#[derive(Debug, Clone)]
pub struct PluginEntry {
    pub name: String,
    pub archive: String,
    pub sha256: String,
    pub paths: Vec<String>,
}

enum Json {
    String(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            bytes: input.as_bytes(),
            pos: 0,
        }
    }

    fn parse(mut self) -> Result<Json, String> {
        let value = self.value()?;
        self.skip_ws();
        if self.pos != self.bytes.len() {
            return Err(format!("trailing JSON content at byte {}", self.pos));
        }
        Ok(value)
    }

    fn value(&mut self) -> Result<Json, String> {
        self.skip_ws();
        match self.peek() {
            Some(b'"') => Ok(Json::String(self.string()?)),
            Some(b'[') => self.array(),
            Some(b'{') => self.object(),
            Some(other) => Err(format!(
                "unsupported JSON token {:?} at byte {}",
                other as char, self.pos
            )),
            None => Err("unexpected end of JSON".to_string()),
        }
    }

    fn array(&mut self) -> Result<Json, String> {
        self.expect(b'[')?;
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(Json::Array(items));
        }
        loop {
            items.push(self.value()?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(Json::Array(items));
                }
                _ => return Err(format!("expected ',' or ']' at byte {}", self.pos)),
            }
        }
    }

    fn object(&mut self) -> Result<Json, String> {
        self.expect(b'{')?;
        let mut fields = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(Json::Object(fields));
        }
        loop {
            self.skip_ws();
            let key = self.string()?;
            self.skip_ws();
            self.expect(b':')?;
            let value = self.value()?;
            fields.push((key, value));
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(Json::Object(fields));
                }
                _ => return Err(format!("expected ',' or '}}' at byte {}", self.pos)),
            }
        }
    }

    fn string(&mut self) -> Result<String, String> {
        self.expect(b'"')?;
        let mut out = String::new();
        loop {
            let byte = *self
                .bytes
                .get(self.pos)
                .ok_or_else(|| "unterminated JSON string".to_string())?;
            self.pos += 1;
            match byte {
                b'"' => return Ok(out),
                b'\\' => {
                    let escaped = *self
                        .bytes
                        .get(self.pos)
                        .ok_or_else(|| "unterminated JSON escape".to_string())?;
                    self.pos += 1;
                    match escaped {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let first = self.take_hex4()?;
                            let scalar = if (0xD800..=0xDBFF).contains(&first) {
                                if self.bytes.get(self.pos..self.pos + 2) != Some(b"\\u") {
                                    return Err(format!(
                                        "unpaired high surrogate at byte {}",
                                        self.pos
                                    ));
                                }
                                self.pos += 2;
                                let second = self.take_hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&second) {
                                    return Err(format!(
                                        "invalid low surrogate at byte {}",
                                        self.pos
                                    ));
                                }
                                0x10000
                                    + (((first as u32) - 0xD800) << 10)
                                    + ((second as u32) - 0xDC00)
                            } else if (0xDC00..=0xDFFF).contains(&first) {
                                return Err(format!(
                                    "unpaired low surrogate at byte {}",
                                    self.pos
                                ));
                            } else {
                                first as u32
                            };
                            let ch = char::from_u32(scalar)
                                .ok_or_else(|| "invalid unicode escape".to_string())?;
                            out.push(ch);
                        }
                        _ => return Err(format!("invalid JSON escape at byte {}", self.pos - 1)),
                    }
                }
                byte if byte < 0x20 => {
                    return Err(format!("control byte in JSON string at byte {}", self.pos - 1))
                }
                _ => {
                    // Decode UTF-8 bytes directly for non-ASCII input.
                    self.pos -= 1;
                    let rest = std::str::from_utf8(&self.bytes[self.pos..])
                        .map_err(|_| "invalid UTF-8 in JSON".to_string())?;
                    let ch = rest
                        .chars()
                        .next()
                        .ok_or_else(|| "unexpected end of JSON string".to_string())?;
                    out.push(ch);
                    self.pos += ch.len_utf8();
                }
            }
        }
    }

    fn take_hex4(&mut self) -> Result<u16, String> {
        let slice = self
            .bytes
            .get(self.pos..self.pos + 4)
            .ok_or_else(|| "short unicode escape".to_string())?;
        self.pos += 4;
        let text = std::str::from_utf8(slice).map_err(|_| "bad unicode escape".to_string())?;
        u16::from_str_radix(text, 16).map_err(|_| "bad unicode escape".to_string())
    }

    fn expect(&mut self, expected: u8) -> Result<(), String> {
        if self.peek() == Some(expected) {
            self.pos += 1;
            Ok(())
        } else {
            Err(format!(
                "expected {:?} at byte {}",
                expected as char, self.pos
            ))
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\n' | b'\r' | b'\t')) {
            self.pos += 1;
        }
    }
}

fn as_object(value: Json) -> Result<Vec<(String, Json)>, String> {
    match value {
        Json::Object(fields) => Ok(fields),
        _ => Err("expected JSON object".to_string()),
    }
}

fn field(fields: &[(String, Json)], name: &str) -> Result<Json, String> {
    let mut found = fields.iter().filter(|(key, _)| key == name);
    let first = found.next().ok_or_else(|| format!("missing JSON field {name}"))?;
    if found.next().is_some() {
        return Err(format!("duplicate JSON field {name}"));
    }
    Ok(clone_json(&first.1))
}

fn clone_json(value: &Json) -> Json {
    match value {
        Json::String(s) => Json::String(s.clone()),
        Json::Array(items) => Json::Array(items.iter().map(clone_json).collect()),
        Json::Object(fields) => Json::Object(
            fields
                .iter()
                .map(|(k, v)| (k.clone(), clone_json(v)))
                .collect(),
        ),
    }
}

fn as_string(value: Json) -> Result<String, String> {
    match value {
        Json::String(s) => Ok(s),
        _ => Err("expected JSON string".to_string()),
    }
}

fn parse_paths(value: Json) -> Result<Vec<String>, String> {
    match value {
        Json::Array(items) => items.into_iter().map(as_string).collect(),
        _ => Err("expected paths array".to_string()),
    }
}

pub fn parse_index_str(text: &str) -> Result<Vec<PluginEntry>, String> {
    let root = Parser::new(text).parse()?;
    let fields = as_object(root)?;
    let plugins = match field(&fields, "plugins")? {
        Json::Array(items) => items,
        _ => return Err("plugins must be an array".to_string()),
    };
    let mut entries = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for item in plugins {
        let fields = as_object(item)?;
        let name = as_string(field(&fields, "name")?)?;
        if name.is_empty() {
            return Err("plugin name must not be empty".to_string());
        }
        if !seen.insert(name.clone()) {
            return Err(format!("duplicate plugin name {name:?}"));
        }
        let archive = as_string(field(&fields, "archive")?)?;
        let sha256 = as_string(field(&fields, "sha256")?)?;
        let paths = parse_paths(field(&fields, "paths")?)?;
        for path in &paths {
            validate_index_path(path)?;
        }
        entries.push(PluginEntry {
            name,
            archive,
            sha256,
            paths,
        });
    }
    Ok(entries)
}

fn validate_index_path(path: &str) -> Result<(), String> {
    if path.is_empty() || path.starts_with('/') || path.contains('\\') {
        return Err(format!("invalid plugin path {path:?}"));
    }
    for component in path.split('/') {
        if component.is_empty() || component == "." || component == ".." {
            return Err(format!("invalid plugin path {path:?}"));
        }
    }
    Ok(())
}

pub fn parse_index(path: &Path) -> Result<Vec<PluginEntry>, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| format!("read {}: {error}", path.display()))?;
    parse_index_str(&text).map_err(|error| format!("parse {}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
    {
      "plugins": [
        {
          "name": "brave-search",
          "archive": "brave-search.tar.gz",
          "sha256": "abc123",
          "paths": ["a.ts", "dir/b.ts"]
        },
        {
          "name": "current-time",
          "archive": "current-time.tar.gz",
          "sha256": "def456",
          "paths": []
        }
      ]
    }
    "#;

    #[test]
    fn parses_settled_index_schema() {
        let entries = parse_index_str(SAMPLE).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].name, "brave-search");
        assert_eq!(entries[0].archive, "brave-search.tar.gz");
        assert_eq!(entries[0].sha256, "abc123");
        assert_eq!(entries[0].paths, vec!["a.ts", "dir/b.ts"]);
        assert_eq!(entries[1].paths, Vec::<String>::new());
    }

    #[test]
    fn parses_unicode_escapes_including_surrogate_pairs() {
        let entries = parse_index_str(
            r#"{"plugins":[{"name":"\u0073mile\ud83d\ude00","archive":"a.tar.gz","sha256":"00","paths":["\u00e9.txt"]}]}"#,
        )
        .unwrap();
        assert_eq!(entries[0].name, "smile😀");
        assert_eq!(entries[0].paths, vec!["é.txt"]);
    }

    #[test]
    fn rejects_malformed_indexes() {
        assert!(parse_index_str("[]").is_err());
        assert!(parse_index_str(r#"{"plugins":[] } trailing"#).is_err());
        assert!(parse_index_str(r#"{"plugins":[{"name":"a"}]}"#).is_err());
        assert!(parse_index_str(
            r#"{"plugins":[{"name":"a","archive":"a","sha256":"x","paths":[]},{"name":"a","archive":"b","sha256":"y","paths":[]}]}"#
        )
        .is_err());
        assert!(parse_index_str(
            r#"{"plugins":[{"name":"a","archive":"a","sha256":"x","paths":["../x"]}]}"#
        )
        .is_err());
        assert!(parse_index_str(
            r#"{"plugins":[{"name":"a","archive":"a","sha256":"x","paths":["/x"]}]}"#
        )
        .is_err());
        assert!(parse_index_str(r#"{"plugins":[{"name":"\ud800","archive":"a","sha256":"x","paths":[]}]}"#).is_err());
    }
}

