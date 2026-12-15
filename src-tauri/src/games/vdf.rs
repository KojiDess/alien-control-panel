//! Tiny parser for Valve's KeyValues text format (libraryfolders.vdf, appmanifest_*.acf).

use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq)]
pub enum Vdf {
    Str(String),
    Map(BTreeMap<String, Vdf>),
}

impl Vdf {
    pub fn get(&self, key: &str) -> Option<&Vdf> {
        match self {
            Vdf::Map(m) => m.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v),
            _ => None,
        }
    }
    pub fn str(&self, key: &str) -> Option<&str> {
        match self.get(key)? {
            Vdf::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn entries(&self) -> Vec<(&String, &Vdf)> {
        match self {
            Vdf::Map(m) => m.iter().collect(),
            _ => vec![],
        }
    }
}

fn tokens(src: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut it = src.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '"' => {
                let mut s = String::new();
                while let Some(c) = it.next() {
                    match c {
                        '\\' => {
                            if let Some(n) = it.next() {
                                s.push(match n { 'n' => '\n', 't' => '\t', other => other });
                            }
                        }
                        '"' => break,
                        _ => s.push(c),
                    }
                }
                out.push(format!("\"{s}"));
            }
            '{' | '}' => out.push(c.to_string()),
            '/' if it.peek() == Some(&'/') => {
                for c in it.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            c if c.is_whitespace() => {}
            _ => {
                let mut s = c.to_string();
                while let Some(&n) = it.peek() {
                    if n.is_whitespace() || n == '{' || n == '}' || n == '"' {
                        break;
                    }
                    s.push(n);
                    it.next();
                }
                out.push(format!("\"{s}"));
            }
        }
    }
    out
}

pub fn parse(src: &str) -> Vdf {
    let toks = tokens(src);
    let mut pos = 0;
    Vdf::Map(parse_map(&toks, &mut pos))
}

fn parse_map(t: &[String], pos: &mut usize) -> BTreeMap<String, Vdf> {
    let mut m = BTreeMap::new();
    while *pos < t.len() {
        let tok = &t[*pos];
        if tok == "}" {
            *pos += 1;
            break;
        }
        let key = tok.trim_start_matches('"').to_string();
        *pos += 1;
        match t.get(*pos).map(|s| s.as_str()) {
            Some("{") => {
                *pos += 1;
                m.insert(key, Vdf::Map(parse_map(t, pos)));
            }
            Some(v) => {
                m.insert(key, Vdf::Str(v.trim_start_matches('"').to_string()));
                *pos += 1;
            }
            None => break,
        }
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_library_folders() {
        let v = parse(
            r#""libraryfolders"
{
	"0"
	{
		"path"		"C:\\Program Files (x86)\\Steam"
		"apps"	{ "570" "123" }
	}
	"1" { "path" "D:\\SteamLibrary" } // comment
}"#,
        );
        let lf = v.get("libraryfolders").unwrap();
        assert_eq!(lf.get("0").unwrap().str("path"), Some(r"C:\Program Files (x86)\Steam"));
        assert_eq!(lf.get("1").unwrap().str("path"), Some(r"D:\SteamLibrary"));
        assert_eq!(lf.get("0").unwrap().get("apps").unwrap().str("570"), Some("123"));
    }
}
