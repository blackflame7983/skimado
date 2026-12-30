//! 設定ファイルの中身を、コメントと並びを残したまま書き換える、共通の部品。

use crate::text;

use std::mem;

use toml_edit::{Document, DocumentMut, Item, TableLike, TomlError, Value};

use super::{ConfigError, explain::explain};

/// 表をたどる1歩。`[[key]]` と、`key = [{ … }]` のどちらの書き方でもたどれる。
#[derive(Debug, Clone, Copy)]
pub enum Step {
    Key(&'static str),
    Index(usize),
}

pub fn find<'a>(root: &'a Item, path: &[Step]) -> Option<&'a Item> {
    path.iter().try_fold(root, |item, step| match *step {
        Step::Key(key) => item.get(key),
        Step::Index(index) => item.get(index),
    })
}

pub fn find_mut<'a>(root: &'a mut Item, path: &[Step]) -> Result<&'a mut Item, ConfigError> {
    let found = path.iter().try_fold(root, |item, step| match *step {
        // Item::get_mut は、ないキーを足してしまう。
        Step::Key(key) => item.as_table_like_mut()?.get_mut(key),
        Step::Index(index) => item.get_mut(index),
    });
    found.ok_or_else(missing)
}

/// 書き換える前に、ほかのアプリがファイルを変えたときの誤り。
pub fn missing() -> ConfigError {
    ConfigError::new(text::config::place_lost())
}

pub fn unreadable(error: TomlError) -> ConfigError {
    ConfigError::new(explain(error.message()))
}

/// `text` に `act` を当てる。触らなかった所は、そのまま残る。
pub fn edit(
    text: &str,
    act: impl FnOnce(&mut Item) -> Result<(), ConfigError>,
) -> Result<String, ConfigError> {
    // toml_edit は、改行の CR を捨てる。空白とコメントの中には残るので、先に除いておく。
    let lines = text.replace("\r\n", "\n");
    let mut document: DocumentMut = lines.parse().map_err(unreadable)?;
    act(document.as_item_mut())?;
    let edited = document.to_string();
    Ok(match lines.len() == text.len() {
        true => edited,
        false => edited.replace('\n', "\r\n"),
    })
}

pub fn number(value: impl Into<i64>) -> Value {
    value.into().into()
}

/// 値だけを替える。前後の空白と、行末のコメントは残す。
pub fn set(table: &mut dyn TableLike, key: &str, value: impl Into<Value>) {
    let value = value.into();
    if let Some(Item::Value(old)) = table.get_mut(key) {
        replace(old, value);
    } else {
        table.insert(key, value.into());
    }
}

/// `old` を `value` に替える。前後の空白とコメントは残す。同じ文字列なら、`'` か `"` かも残す。
pub fn replace(old: &mut Value, mut value: Value) {
    let is_same_text = value.is_str() && old.as_str() == value.as_str();
    let is_same_number = value.is_integer() && old.as_integer() == value.as_integer();
    if is_same_text || is_same_number {
        return;
    }
    mem::swap(old.decor_mut(), value.decor_mut());
    *old = value;
}

/// `path` の表の `key` を、書いてある行ごと消す。上の行のコメントは、項目のものとは限らないので残す。
pub fn remove(text: &str, path: &[Step], key: &str) -> Result<String, ConfigError> {
    let document = Document::parse(text).map_err(unreadable)?;
    let table = find(document.as_item(), path);
    if table.is_some_and(Item::is_inline_table) {
        // 1行に、ほかの項目もある。
        return edit(text, |root| {
            let table = find_mut(root, path)?.as_table_like_mut();
            table.ok_or_else(missing)?.remove(key);
            Ok(())
        });
    }
    let entry = |table: &Item| {
        let (key, value) = table.as_table_like()?.get_key_value(key)?;
        Some((key.span()?.start, value.span()?.end))
    };
    let Some((start, end)) = table.and_then(entry) else {
        return Ok(text.to_owned());
    };
    let end = text[end..]
        .find('\n')
        .map_or(text.len(), |newline| end + newline + 1);
    Ok([&text[..line_start(text, start)], &text[end..]].concat())
}

/// `at` のある行の始まり。
pub fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |newline| newline + 1)
}

/// 表の並び。`[[key]]` と、`key = [{ … }]` のどちらの書き方でも読む。
pub fn tables(item: Option<&mut Item>) -> Vec<&mut dyn TableLike> {
    match item {
        Some(Item::ArrayOfTables(tables)) => tables
            .iter_mut()
            .map(|table| table as &mut dyn TableLike)
            .collect(),
        Some(Item::Value(Value::Array(values))) => values
            .iter_mut()
            .filter_map(Value::as_inline_table_mut)
            .map(|table| table as &mut dyn TableLike)
            .collect(),
        _ => Vec::new(),
    }
}
