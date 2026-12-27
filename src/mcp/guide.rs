//! 並べ方の手引き。スキルとしても、読むだけの道具としても、同じ文を渡す。
//!
//! MCP のスキルに対応していない AI もあるので、`get_layout_guide` でも読めるようにする。

use serde_json::{Value, json};

use super::Fault;
use crate::platform::hash::sha256;

/// 手引きの名前。スキルの一覧に名前しか出さない AI もあるので、名前だけで中身がわかるようにする。
const NAME: &str = "arrange-dock-tiles";
const URI: &str = "skill://arrange-dock-tiles/SKILL.md";

/// 作業ツリーの改行が変わっても、渡す文は変えない。ダイジェストも、この文から決める。
pub fn text() -> String {
    include_str!("arrange-dock-tiles.md").replace("\r\n", "\n")
}

/// 頭の表から取り出した、`key` の値。
fn front<'a>(text: &'a str, key: &str) -> &'a str {
    let mut lines = text.lines().skip(1).take_while(|line| *line != "---");
    let value = lines.find_map(|line| line.strip_prefix(key)?.strip_prefix(": "));
    value.unwrap_or_default()
}

fn describe() -> Value {
    let text = text();
    json!({
        "uri": URI,
        "frontmatter": { "name": NAME, "description": front(&text, "description") },
        "resources": [{
            "uri": URI,
            "digest": format!("sha256:{}", sha256(text.as_bytes())),
            "size": text.len(),
        }],
    })
}

pub fn skills() -> [Value; 1] {
    [describe()]
}

pub fn skill(uri: &str) -> Result<Value, Fault> {
    check(uri).map(|()| describe())
}

pub fn resources() -> [Value; 1] {
    let text = text();
    [json!({
        "uri": URI,
        "name": NAME,
        "title": "Skimado のタイルの並べ方",
        "description": front(&text, "description"),
        "mimeType": "text/markdown",
        "size": text.len(),
    })]
}

pub fn read(uri: &str) -> Result<[Value; 1], Fault> {
    check(uri).map(|()| [json!({ "uri": URI, "mimeType": "text/markdown", "text": text() })])
}

fn check(uri: &str) -> Result<(), Fault> {
    match uri == URI {
        true => Ok(()),
        false => Err(Fault::params(format!("{uri} はありません"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skill_is_named_after_its_folder() {
        let text = text();
        assert!(text.starts_with("---\n"));
        assert_eq!(front(&text, "name"), NAME);
        assert_eq!(URI.split('/').rev().nth(1), Some(NAME));
        assert!(front(&text, "description").contains("Skimado"));
        assert!(!text.contains('\r'));
    }

    #[test]
    fn digest_is_of_the_text_that_is_read() {
        let [read] = read(URI).unwrap();
        let text = read["text"].as_str().unwrap();
        let listed = &skills()[0]["resources"][0];
        assert_eq!(listed["size"], text.len());
        assert_eq!(
            listed["digest"],
            format!("sha256:{}", sha256(text.as_bytes()))
        );
        assert_eq!(skill(URI).unwrap(), skills()[0]);
        assert!(skill("skill://other/SKILL.md").is_err());
    }
}
