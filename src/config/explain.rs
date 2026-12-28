//! TOML を読むクレートの英語の文を、何を直せばよいかがわかる日本語にする。

/// 書き方の間違い。英語の文の始まりと、代わりに出す文。
const SYNTAX: [(&str, &str); 19] = [
    (
        "string values must be quoted",
        "「=」の右を読めません。文字は半角の \" で囲み、数字は半角で書いてください",
    ),
    (
        "invalid boolean",
        "true か false と、小文字で書いてください",
    ),
    ("key with no value", "項目の名前のあとに、「=」がありません"),
    ("extra `=`", "「=」が多すぎます"),
    ("unexpected leading zero", "数字の前の 0 を消してください"),
    ("invalid basic string", "文字を閉じる \" がありません"),
    ("invalid literal string", "文字を閉じる ' がありません"),
    ("missing escaped value", BACKSLASH),
    ("too few unicode value digits", BACKSLASH),
    ("unclosed array table", "「[[」を閉じる「]]」がありません"),
    ("unclosed array", "「[」を閉じる「]」がありません"),
    ("unclosed table", "「[」を閉じる「]」がありません"),
    ("unclosed inline table", "「{」を閉じる「}」がありません"),
    ("extra assignment between", "「,」で区切ってください"),
    ("missing comma between", "「,」で区切ってください"),
    ("extra comma", "「,」が多すぎます"),
    (
        "unexpected key or value",
        "行の終わりに、余分なものがあります。1行に書ける項目は1つです",
    ),
    (
        "invalid unquoted key",
        "項目の名前に、使えない文字があります。全角の文字や空白が混ざっていないか、確かめてください",
    ),
    ("unquoted keys cannot be empty", "項目の名前がありません"),
];

const BACKSLASH: &str =
    "「\\」の書き方が違います。パスは、\" の代わりに ' で囲むか、「\\\\」と2つ重ねてください";

/// 言い換えられなければ、もとの文のまま。
pub fn explain(message: &str) -> String {
    let syntax = SYNTAX.iter().find(|(start, _)| message.starts_with(start));
    syntax
        .map(|&(_, japanese)| japanese.to_owned())
        .or_else(|| unknown(message))
        .or_else(|| wrong_value(message))
        .or_else(|| miscounted(message))
        .unwrap_or_else(|| message.to_owned())
}

/// 使えない値と、知らない項目。
fn unknown(message: &str) -> Option<String> {
    if let Some(rest) = message.strip_prefix("unknown variant `") {
        let (written, known) = split(rest)?;
        return Some(format!(
            "「{written}」は使えません。使えるのは、{known} です"
        ));
    }
    let (written, known) = split(message.strip_prefix("unknown field `")?)?;
    Some(format!(
        "「{written}」という項目はありません。ここに書けるのは、{known} です"
    ))
}

/// 書いてあるものと、使えるものの一覧。
fn split(rest: &str) -> Option<(&str, String)> {
    // 書いてあるものには、何でも入りうる。使えるものには、「`, expected」は入らない。
    let (written, known) = rest.rsplit_once("`, expected ")?;
    // `a`、`a` or `b`、one of `a`, `b` の3通り。
    let known: Vec<_> = known.split('`').skip(1).step_by(2).collect();
    (!known.is_empty()).then(|| (written, known.join("、")))
}

/// 型の違いと、範囲の外の数。
fn wrong_value(message: &str) -> Option<String> {
    if message == "wanted string or table" {
        return Some("ここには、\" で囲んだ文字を書いてください".into());
    }
    let rest = message
        .strip_prefix("invalid type: ")
        .or_else(|| message.strip_prefix("invalid value: "))?;
    let (written, wanted) = rest.rsplit_once(", expected ")?;
    let wanted = match wanted {
        "u32" => "0 以上の整数",
        "a boolean" => "true か false ",
        "f64" => "数",
        "a string" => "\" で囲んだ文字",
        "a sequence" => "[ ] で囲んだ並び",
        _ if wanted.contains("struct ") || wanted.contains("enum ") => "{ } で囲んだ項目",
        _ => return None,
    };
    // 数は `` ` `` で、文字は `"` で囲んである。
    let value = match written.split_once(' ') {
        Some(("string", text)) => Some(text),
        _ => written.split('`').nth(1),
    };
    Some(match value {
        Some(value) => format!("{value} は使えません。ここには、{wanted}を書いてください"),
        None => format!("ここには、{wanted}を書いてください"),
    })
}

/// 項目が足りないか、多い。
fn miscounted(message: &str) -> Option<String> {
    if message == "duplicate key" {
        return Some("同じ項目が、2回書いてあります。どちらかを消してください".into());
    }
    if message.starts_with("wanted exactly 1 element") {
        return Some("{ } の中には、項目を1つだけ書いてください".into());
    }
    let name = message.strip_prefix("missing field `")?.strip_suffix('`')?;
    Some(format!("「{name}」がありません。書き足してください"))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::config::parse;

    #[test]
    fn common_mistakes_are_told_in_japanese_with_their_line() {
        const PAGE: &str = "version = 1\n[[pages]]\nid = \"main\"\n";
        const TILE: &str =
            "version = 1\n[[pages]]\nid = \"main\"\n[[pages.tiles]]\nwidget = \"button\"\n";
        for (head, lines, line, part) in [
            // 使えない値。
            (
                PAGE,
                "[dock]\nedge = \"sita\"",
                5,
                "「sita」は使えません。使えるのは、bottom、top、left、right です",
            ),
            (PAGE, "[look]\ncolors = \"red\"", 5, "「red」は使えません"),
            (TILE, "icon = \"a\"", 6, "使えるのは、glyph、file です"),
            // 知らない項目。
            (
                PAGE,
                "[dock]\nthicknes = 240",
                5,
                "「thicknes」という項目はありません。ここに書けるのは、edge、thickness、grid です",
            ),
            (PAGE, "[dok]", 4, "「dok」という項目はありません"),
            // 型の違い。
            (
                PAGE,
                "[dock]\nthickness = \"240\"",
                5,
                "\"240\" は使えません。ここには、0 以上の整数を",
            ),
            (PAGE, "[dock]\nthickness = 8.5", 5, "8.5 は使えません"),
            (PAGE, "[dock]\nthickness = -1", 5, "-1 は使えません"),
            (
                PAGE,
                "[dock]\nthickness = 99999999999999999999999",
                5,
                "0 以上の整数",
            ),
            (PAGE, "[dock]\nedge = 3", 5, "\" で囲んだ文字"),
            (
                PAGE,
                "[dock]\ngrid = 3",
                5,
                "3 は使えません。ここには、{ } で囲んだ項目",
            ),
            (PAGE, "[swipe]\npages = \"true\"", 5, "true か false"),
            (PAGE, "[look]\naccent = 5", 5, "\" で囲んだ文字"),
            (TILE, "pos = 3", 6, "[ ] で囲んだ並び"),
            (
                TILE,
                "pos = [1, 1]\naction = \"launch\"",
                7,
                "{ } で囲んだ項目",
            ),
            // 書き方の間違い。
            (PAGE, "[dock]\nedge = bottom", 5, "半角の \" で囲み"),
            (PAGE, "[dock]\nthickness =", 5, "「=」の右"),
            (PAGE, "[dock]\nthickness = ２４０", 5, "半角"),
            (PAGE, "[dock]\nthickness: 240", 5, "「=」がありません"),
            (PAGE, "[dock]\nthickness = = 240", 5, "「=」が多すぎます"),
            (PAGE, "[dock]\nthickness = 0240", 5, "前の 0"),
            (PAGE, "[dock]\n\u{3000}thickness = 240", 5, "全角"),
            (PAGE, "[dock]\n= 240", 5, "名前がありません"),
            (PAGE, "[dock]\nedge = \"top", 5, "閉じる \""),
            (PAGE, "[dock]\nedge = 'top", 5, "閉じる '"),
            (
                PAGE,
                "[dock]\nedge = \"top\", thickness = 240",
                5,
                "1行に書ける項目は1つ",
            ),
            (PAGE, "[dock\nthickness = 240", 4, "閉じる「]」"),
            (PAGE, "[[pages\nid = \"b\"", 4, "閉じる「]]」"),
            (
                PAGE,
                "[dock]\ngrid = { columns = 3 rows = 2 }",
                5,
                "「,」で区切って",
            ),
            (
                PAGE,
                "[dock]\ngrid = { columns = 3, rows = 2",
                5,
                "閉じる「}」",
            ),
            (PAGE, "[swipe]\npages = True", 5, "小文字"),
            (TILE, "pos = [1, 1", 6, "閉じる「]」"),
            (TILE, "pos = [1,, 1]", 6, "「,」が多すぎます"),
            (
                TILE,
                "action = { type = \"launch\", path = \"C:\\Apps\\a\" }",
                6,
                "2つ重ねて",
            ),
            (
                TILE,
                "action = { type = \"launch\", path = \"C:\\Users\\a\" }",
                6,
                "2つ重ねて",
            ),
            // 項目の数。
            (
                PAGE,
                "[dock]\ngrid = { columns = 3 }",
                5,
                "「rows」がありません",
            ),
            (PAGE, "[[pages]]", 4, "「id」がありません"),
            (PAGE, "[dock]\nedge = \"top\"\nedge = \"left\"", 6, "2回"),
            (TILE, "icon = {}", 6, "1つだけ"),
        ] {
            let error = parse(&format!("{head}{lines}\n"), Path::new("")).expect_err(lines);
            assert_eq!(error.line(), Some(line), "{lines}: {error}");
            assert!(error.message().contains(part), "{lines}: {error}");
            assert!(!error.message().contains("expected"), "{lines}: {error}");
        }
    }

    #[test]
    fn what_cannot_be_reworded_is_kept() {
        for message in [
            "",
            "recursion limit",
            "unknown variant `a`, there are no variants",
            "invalid type: map, expected something else",
            "keys は \"Ctrl+M\" のように書いてください",
        ] {
            assert_eq!(explain(message), message);
        }
    }

    #[test]
    fn written_text_may_look_like_the_message_itself() {
        let message = "unknown variant `a`, expected `b`, expected `top` or `left`";
        assert!(explain(message).ends_with("使えるのは、top、left です"));
        let message = "invalid type: string \"a, expected u32\", expected a boolean";
        let expected = "\"a, expected u32\" は使えません。ここには、true か false を書いてください";
        assert_eq!(explain(message), expected);
    }
}
