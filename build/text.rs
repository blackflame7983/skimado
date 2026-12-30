//! 言語ごとのファイルから、文を返す関数を作る。
//!
//! `[board]` の `add-tile = "タイルを追加"` は、`text::board::add_tile()` になる。`{name}` のある文は、
//! `name` を受け取って `String` を返す。書き間違いも、使っていない文も、ビルドのときに見つかる。

use std::fmt::Write as _;

use toml::{Table, Value};

pub fn functions(source: &str) -> Result<String, String> {
    let sections: Table = source.parse().map_err(|error| format!("{error}"))?;
    let mut code = String::new();
    for (section, texts) in &sections {
        let texts = texts.as_table();
        let texts = texts.ok_or_else(|| format!("{section} は、表の中に書いてください"))?;
        let _ = writeln!(code, "pub mod {} {{", identifier(section)?);
        for (key, value) in texts {
            let function =
                function(key, value).map_err(|error| format!("{section}.{key}: {error}"))?;
            code.push_str(&function);
        }
        code.push_str("}\n");
    }
    Ok(code)
}

fn function(key: &str, value: &Value) -> Result<String, String> {
    let texts = match value {
        Value::String(text) => vec![text.as_str()],
        Value::Array(texts) => {
            let texts = texts.iter().map(Value::as_str);
            texts
                .collect::<Option<_>>()
                .ok_or("文だけを並べてください")?
        }
        _ => return Err("文か、文の並びを書いてください".into()),
    };
    let pieces: Vec<_> = texts.iter().map(|text| pieces(text)).collect();
    let mut names = Vec::new();
    for piece in pieces.iter().flatten() {
        if let Piece::Value(name) = piece
            && !names.contains(name)
        {
            names.push(*name);
        }
    }
    let bodies = texts
        .iter()
        .zip(&pieces)
        .map(|(text, pieces)| match names.is_empty() {
            true => format!("{text:?}"),
            false => format!("format!({:?})", template(pieces)),
        });
    let bodies: Vec<_> = bodies.collect();
    let one = if names.is_empty() {
        "&'static str"
    } else {
        "String"
    };
    let (kind, body) = match value {
        Value::Array(texts) => (
            format!("[{one}; {}]", texts.len()),
            format!("[{}]", bodies.join(", ")),
        ),
        _ => (one.to_owned(), bodies.concat()),
    };
    let values: Vec<_> = names
        .iter()
        .map(|name| format!("{name}: impl std::fmt::Display"))
        .collect();
    let (name, values) = (identifier(key)?, values.join(", "));
    Ok(format!("pub fn {name}({values}) -> {kind} {{ {body} }}\n"))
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
fn template(pieces: &[Piece]) -> String {
    let pieces = pieces.iter().map(|piece| match piece {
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
