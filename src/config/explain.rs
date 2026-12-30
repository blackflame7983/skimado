//! TOML を読むクレートの英語の文を、何を直せばよいかがわかる日本語にする。

/// 書き方の間違い。英語の文の始まりと、代わりに出す文。
use crate::text;

const SYNTAX: [(&str, text::Label); 19] = [
    (
        "string values must be quoted",
        text::explain::value_unreadable,
    ),
    ("invalid boolean", text::explain::boolean_case),
    ("key with no value", text::explain::equals_missing),
    ("extra `=`", text::explain::equals_extra),
    ("unexpected leading zero", text::explain::leading_zero),
    ("invalid basic string", text::explain::double_quote_open),
    ("invalid literal string", text::explain::single_quote_open),
    ("missing escaped value", text::explain::backslash),
    ("too few unicode value digits", text::explain::backslash),
    ("unclosed array table", text::explain::double_bracket_open),
    ("unclosed array", text::explain::bracket_open),
    ("unclosed table", text::explain::bracket_open),
    ("unclosed inline table", text::explain::brace_open),
    ("extra assignment between", text::explain::comma_missing),
    ("missing comma between", text::explain::comma_missing),
    ("extra comma", text::explain::comma_extra),
    ("unexpected key or value", text::explain::line_extra),
    ("invalid unquoted key", text::explain::key_letters),
    ("unquoted keys cannot be empty", text::explain::key_empty),
];

/// 言い換えられなければ、もとの文のまま。
pub fn explain(message: &str) -> String {
    let syntax = SYNTAX.iter().find(|(start, _)| message.starts_with(start));
    syntax
        .map(|(_, explained)| explained().to_owned())
        .or_else(|| unknown(message))
        .or_else(|| wrong_value(message))
        .or_else(|| miscounted(message))
        .unwrap_or_else(|| message.to_owned())
}

/// 使えない値と、知らない項目。
fn unknown(message: &str) -> Option<String> {
    if let Some(rest) = message.strip_prefix("unknown variant `") {
        let (written, known) = split(rest)?;
        return Some(text::explain::value_unknown(written, &known));
    }
    let (written, known) = split(message.strip_prefix("unknown field `")?)?;
    Some(text::explain::key_unknown(written, &known))
}

/// 書いてあるものと、使えるものの一覧。
fn split(rest: &str) -> Option<(&str, String)> {
    // 書いてあるものには、何でも入りうる。使えるものには、「`, expected」は入らない。
    let (written, known) = rest.rsplit_once("`, expected ")?;
    // `a`、`a` or `b`、one of `a`, `b` の3通り。
    let known: Vec<_> = known.split('`').skip(1).step_by(2).collect();
    (!known.is_empty()).then(|| (written, text::listed(&known)))
}

/// 型の違いと、範囲の外の数。
fn wrong_value(message: &str) -> Option<String> {
    if message == "wanted keys" {
        return Some(text::config::keys_format().into());
    }
    if message == "wanted string or table" {
        return Some(text::explain::text_wanted().into());
    }
    let rest = message
        .strip_prefix("invalid type: ")
        .or_else(|| message.strip_prefix("invalid value: "))?;
    let (written, wanted) = rest.rsplit_once(", expected ")?;
    let wanted = match wanted {
        "u32" => text::explain::kind_number(),
        "a boolean" => text::explain::kind_boolean(),
        "a string" => text::explain::kind_text(),
        "a sequence" => text::explain::kind_list(),
        _ if wanted.contains("struct ") || wanted.contains("enum ") => text::explain::kind_table(),
        _ => return None,
    };
    // 数は `` ` `` で、文字は `"` で囲んである。
    let value = match written.split_once(' ') {
        Some(("string", text)) => Some(text),
        _ => written.split('`').nth(1),
    };
    Some(match value {
        Some(value) => text::explain::value_wrong(value, wanted),
        None => text::explain::wanted(wanted),
    })
}

/// 項目が足りないか、多い。
fn miscounted(message: &str) -> Option<String> {
    if message == "duplicate key" {
        return Some(text::explain::key_twice().into());
    }
    if message.starts_with("wanted exactly 1 element") {
        return Some(text::explain::one_key().into());
    }
    let name = message.strip_prefix("missing field `")?.strip_suffix('`')?;
    Some(text::explain::key_missing(name))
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
