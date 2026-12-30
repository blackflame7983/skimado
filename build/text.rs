//! 言語ごとのファイルから、文を返す関数を作る。
//!
//! `[board]` の `add-tile = "タイルを追加"` は、`text::board::add_tile()` になる。`{name}` のある文は、
//! `name` を受け取って `String` を返す。書き間違いも、訳していない文も、使っていない文も、ビルドのときに
//! 見つかる。

use std::{collections::BTreeMap, fmt::Write as _};

use toml::{Table, Value};

/// 表の名前と、項目の名前で引く文。
type Texts = BTreeMap<(String, String), Text>;

pub enum Text {
    One(String),
    /// 長い順の言い方か、番号で引く言葉。
    Several(Vec<String>),
    /// `{count}` が1のときと、ほかのとき。
    Counted {
        one: String,
        other: String,
    },
}

pub fn read(source: &str) -> Result<Texts, String> {
    let sections: Table = source.parse().map_err(|error| format!("{error}"))?;
    let mut texts = Texts::new();
    for (section, keys) in sections {
        let Value::Table(keys) = keys else {
            return Err(format!("{section} は、表の中に書いてください"));
        };
        for (key, value) in keys {
            let text =
                text(value).ok_or_else(|| format!("{section}.{key} は、文ではありません"))?;
            texts.insert((section.clone(), key), text);
        }
    }
    Ok(texts)
}

fn text(value: Value) -> Option<Text> {
    let string = |value| match value {
        Value::String(text) => Some(text),
        _ => None,
    };
    Some(match value {
        Value::String(text) => Text::One(text),
        Value::Array(texts) => Text::Several(texts.into_iter().map(string).collect::<Option<_>>()?),
        Value::Table(mut forms) if forms.len() == 2 => Text::Counted {
            one: forms.remove("one").and_then(string)?,
            other: forms.remove("other").and_then(string)?,
        },
        _ => return None,
    })
}

/// `languages` は、言語の名前と、その文。最初の言語にある文が、ほかの全部にもなければならない。
pub fn functions(languages: &[(&str, Texts)]) -> Result<String, String> {
    let [(_, first), rest @ ..] = languages else {
        return Err("言語がありません".into());
    };
    for (language, texts) in rest {
        let missing = first.keys().filter(|key| !texts.contains_key(*key));
        let extra = texts.keys().filter(|key| !first.contains_key(*key));
        for (keys, problem) in [
            (missing.collect::<Vec<_>>(), "ない文"),
            (extra.collect(), "余分な文"),
        ] {
            if !keys.is_empty() {
                let keys = keys.iter().map(|(section, key)| format!("{section}.{key}"));
                let keys = keys.collect::<Vec<_>>().join(" ");
                return Err(format!("{language} に{problem}があります: {keys}"));
            }
        }
    }
    let mut code = String::new();
    let mut open = None;
    for name in first.keys() {
        let (section, key) = name;
        if open != Some(section) {
            if open.is_some() {
                code.push_str("}\n");
            }
            let _ = writeln!(code, "pub mod {} {{", identifier(section)?);
            open = Some(section);
        }
        let texts: Vec<_> = languages
            .iter()
            .map(|(language, texts)| (*language, &texts[name]))
            .collect();
        let function =
            function(key, &texts).map_err(|error| format!("{section}.{key}: {error}"))?;
        code.push_str(&function);
    }
    code.push_str("}\n");
    Ok(code)
}

fn function(key: &str, texts: &[(&str, &Text)]) -> Result<String, String> {
    let mut all = texts
        .iter()
        .map(|(language, text)| (*language, names(text)));
    let (_, names) = all.next().unwrap_or_default();
    for (language, others) in all {
        let is_same = names.len() == others.len() && names.iter().all(|name| others.contains(name));
        if !is_same {
            return Err(format!("{language} の {{}} の名前が違います"));
        }
    }
    let one = if names.is_empty() {
        "&'static str"
    } else {
        "String"
    };
    let mut kinds = Vec::new();
    let mut arms = String::new();
    for (language, text) in texts {
        let has_value = |text: &str| pieces(text).len() > 1;
        let body = |text: &String| match (names.is_empty(), has_value(text)) {
            (true, _) => format!("{text:?}"),
            (false, true) => format!("format!({:?})", template(text)),
            (false, false) => format!("{text:?}.to_owned()"),
        };
        let (kind, body) = match text {
            Text::One(text) => (one.to_owned(), body(text)),
            Text::Several(texts) => {
                let bodies: Vec<_> = texts.iter().map(body).collect();
                let kind = format!("[{one}; {}]", texts.len());
                (kind, format!("[{}]", bodies.join(", ")))
            }
            Text::Counted { one: single, other } => {
                if !names.contains(&"count") {
                    return Err("数で変わる文には、{count} が要ります".into());
                }
                let (single, other) = (body(single), body(other));
                let choice = format!(
                    "match count.to_string() == \"1\" {{ true => {single}, false => {other} }}"
                );
                (one.to_owned(), choice)
            }
        };
        kinds.push(kind);
        let _ = write!(arms, "crate::text::Language::{language} => {body}, ");
    }
    if kinds.windows(2).any(|pair| pair[0] != pair[1]) {
        return Err("文の数が、言語で違います".into());
    }
    let values: Vec<_> = names
        .iter()
        .map(|name| format!("{name}: impl std::fmt::Display"))
        .collect();
    let (name, values, kind) = (identifier(key)?, values.join(", "), &kinds[0]);
    Ok(format!(
        "pub fn {name}({values}) -> {kind} {{ match crate::text::language() {{ {arms}}} }}\n"
    ))
}

/// 受け取る値の名前。出てくる順。
fn names(text: &Text) -> Vec<&str> {
    let texts = match text {
        Text::One(text) => vec![text],
        Text::Several(texts) => texts.iter().collect(),
        Text::Counted { one, other } => vec![other, one],
    };
    let mut names = Vec::new();
    for piece in texts.into_iter().flat_map(|text| pieces(text)) {
        if let Piece::Value(name) = piece
            && !names.contains(&name)
        {
            names.push(name);
        }
    }
    names
}

enum Piece<'a> {
    Text(&'a str),
    /// `{名前}`。
    Value(&'a str),
}

/// 小文字の名前を囲んだものだけを、値とみなす。ほかの `{` と `}` は、そのまま出す。
fn pieces(text: &str) -> Vec<Piece<'_>> {
    let mut pieces = Vec::new();
    let (mut rest, mut from) = (text, 0);
    while let Some(start) = rest[from..].find('{').map(|at| at + from) {
        let name = rest[start + 1..].split_once('}').map(|(name, _)| name);
        let is_name = |name: &&str| {
            !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c == '_')
        };
        match name.filter(is_name) {
            Some(name) => {
                pieces.extend([Piece::Text(&rest[..start]), Piece::Value(name)]);
                rest = &rest[start + name.len() + 2..];
                from = 0;
            }
            None => from = start + 1,
        }
    }
    pieces.push(Piece::Text(rest));
    pieces
}

/// `format!` に渡す形。
fn template(text: &str) -> String {
    let pieces = pieces(text).into_iter().map(|piece| match piece {
        Piece::Text(text) => text.replace('{', "{{").replace('}', "}}"),
        Piece::Value(name) => format!("{{{name}}}"),
    });
    pieces.collect()
}

fn identifier(key: &str) -> Result<String, String> {
    let is_right = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    match key.starts_with(|c: char| c.is_ascii_lowercase()) && key.chars().all(is_right) {
        true => Ok(key.replace('-', "_")),
        false => Err(format!("{key} は、小文字と「-」だけで書いてください")),
    }
}
