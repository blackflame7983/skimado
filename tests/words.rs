//! 利用者が読む文が、言語ごとのファイルにあり、`DESIGN.md` の用語の表とそろっているかを確かめる。

use std::{fs, path::Path};

use proc_macro2::{Delimiter, TokenStream, TokenTree};

const ROOT: &str = env!("CARGO_MANIFEST_DIR");
/// 用語の表がある見出し。
const HEADING: &str = "### 用語";
/// 利用者が読む文書。
const PAGES: [&str; 4] = [
    "README.md",
    "docs/privacy.md",
    "packaging/store/listing.md",
    "src/config/example.toml",
];
/// 画面の文。
const TEXT: &str = "locales/ja.toml";
/// 文字の種類。
type Letters = fn(char) -> bool;
/// 訳した画面の文と、その中に残っていてはいけない文字。
const TRANSLATED: [(&str, Letters); 2] = [
    ("locales/en.toml", is_japanese),
    ("locales/zh-CN.toml", is_kana),
];
/// 直に書いてよいもの。AI に渡す説明と、試験と、その言語で書く言語の名前。
const HIDDEN: [&str; 4] = ["src/mcp", "src/advice", "src/design.rs", "src/text.rs"];
/// 使わない言葉を含むが、別の意味の言葉。
const OTHERS: [&str; 1] = ["取り消"];

/// 表の1行。
struct Term {
    word: String,
    /// 使わない言葉。
    avoided: Vec<String>,
}

#[test]
fn words_follow_the_glossary() {
    let terms = terms();
    let mut found = Vec::new();
    let mut check = |place: &str, text: &str| {
        for (avoided, word) in avoided(text, &terms) {
            found.push(format!(
                "{place}: 「{avoided}」ではなく「{word}」: {}",
                text.trim()
            ));
        }
    };
    for page in PAGES {
        for (index, line) in read(&Path::new(ROOT).join(page)).lines().enumerate() {
            check(&format!("{page}:{}", index + 1), line);
        }
    }
    for (key, text) in texts(TEXT) {
        check(&key, &text);
    }
    assert!(
        found.is_empty(),
        "DESIGN.md の用語とそろっていません:\n{}",
        found.join("\n")
    );
}

#[test]
fn nothing_is_left_untranslated() {
    for (file, is_left) in TRANSLATED {
        let texts = texts(file).into_iter();
        let found: Vec<_> = texts.filter(|(_, text)| text.contains(is_left)).collect();
        assert!(found.is_empty(), "訳していない文があります: {found:?}");
    }
}

/// 直に書いた文は、訳せない。
#[test]
fn texts_are_kept_in_the_file_of_the_language() {
    let mut found = Vec::new();
    sources(&Path::new(ROOT).join("src"), &mut |place, source| {
        let tokens = source.parse().unwrap_or_else(|error| {
            panic!("{place} を読めません: {error}");
        });
        let mut texts = Vec::new();
        collect(tokens, &mut texts);
        found.extend(texts.iter().map(|text| format!("{place}: {text}")));
    });
    assert!(
        found.is_empty(),
        "{TEXT} に移してください:\n{}",
        found.join("\n")
    );
}

#[test]
fn verbs_are_found_in_every_form() {
    let terms = [Term {
        word: "削除".into(),
        avoided: vec!["消す".into(), "引っぱる".into()],
    }];
    let is_found = |text| !avoided(text, &terms).is_empty();
    let forms = ["消す", "消して", "消せません", "引っぱって", "引っぱります"];
    assert!(forms.into_iter().all(is_found));
    // 別の言葉、別の意味、ほかのアプリの画面の言葉。
    let others = ["消音", "消えました", "取り消し", "［消す］を押す"];
    assert!(!others.into_iter().any(is_found));
}

#[test]
fn only_texts_for_users_are_collected() {
    let source = r##"
        /// 説明
        #[doc = "説明"]
        const A: &str = "画\
            面";
        fn f() { log::warn!("ログ"); g(r#"生"#, 'あ', "ascii").expect("ない"); }
        #[cfg(test)]
        mod tests { const B: &str = "試験"; }
    "##;
    let mut texts = Vec::new();
    collect(source.parse().unwrap(), &mut texts);
    assert_eq!(texts, ["画面", "生"]);
}

fn read(path: &Path) -> String {
    let text = fs::read_to_string(path);
    text.unwrap_or_else(|error| panic!("{} を読めません: {error}", path.display()))
}

/// `file` の画面の文と、その場所。
fn texts(file: &str) -> Vec<(String, String)> {
    let sections: toml::Table = read(&Path::new(ROOT).join(file)).parse().unwrap();
    let mut texts = Vec::new();
    for (section, keys) in &sections {
        for (key, value) in keys.as_table().unwrap() {
            let shown: Vec<_> = match value {
                // アイコンの名前と、探すときの別の言葉。別の言葉は、画面に出ない。
                toml::Value::Array(texts) if section == "symbols" => vec![&texts[0]],
                toml::Value::Array(texts) => texts.iter().collect(),
                // 1つと2つ以上で、形が変わる文。
                toml::Value::Table(forms) => forms.values().collect(),
                text => vec![text],
            };
            let place = format!("{file} の {section}.{key}");
            let shown = shown.into_iter().filter_map(toml::Value::as_str);
            texts.extend(shown.map(|text| (place.clone(), text.to_owned())));
        }
    }
    assert!(!texts.is_empty(), "画面の文がない");
    texts
}

fn terms() -> Vec<Term> {
    let design = read(&Path::new(ROOT).join("DESIGN.md"));
    let (_, section) = design.split_once(HEADING).expect("用語の見出しがない");
    let rows = section
        .lines()
        .skip_while(|line| !line.starts_with('|'))
        .take_while(|line| line.starts_with('|'))
        // 見出しと、その下の線。
        .skip(2);
    let terms: Vec<_> = rows
        .map(|row| {
            let cells: Vec<_> = row.trim_matches('|').split('|').map(str::trim).collect();
            let avoided = cells[1].split('、').filter(|word| !word.is_empty());
            Term {
                word: cells[0].into(),
                avoided: avoided.map(Into::into).collect(),
            }
        })
        .collect();
    assert!(!terms.is_empty(), "用語の表が空");
    terms
}

/// `text` にある使わない言葉と、代わりに使う言葉。
fn avoided<'a>(text: &str, terms: &'a [Term]) -> Vec<(&'a str, &'a str)> {
    let mut text = outside_brackets(text);
    for other in OTHERS {
        text = text.replace(other, "");
    }
    let pairs = terms.iter().flat_map(|term| {
        let avoided = term.avoided.iter();
        avoided.map(|avoided| (avoided.as_str(), term.word.as_str()))
    });
    pairs.filter(|(word, _)| contains(&text, word)).collect()
}

/// ［］の中を除いた文。中は、ほかのアプリの画面にある言葉なので、変えられない。
fn outside_brackets(text: &str) -> String {
    let mut is_inside = false;
    text.chars()
        .filter(|&letter| {
            is_inside = (is_inside || letter == '［') && letter != '］';
            !is_inside
        })
        .collect()
}

/// `word` が、動詞なら活用した形も含めて、`text` にあるか。
fn contains(text: &str, word: &str) -> bool {
    let row = match word.chars().last() {
        Some('す') => "さしすせそ",
        Some('く') => "かきくけこい",
        Some('う') => "わいうえおっ",
        Some('る') => "らりるれろっ",
        _ => return text.contains(word),
    };
    let stem = &word[..word.len() - 'う'.len_utf8()];
    let mut ends = text.match_indices(stem).map(|(at, _)| at + stem.len());
    ends.any(|end| text[end..].starts_with(|next| row.contains(next)))
}

/// `dir` の中の、利用者が読む文のあるソースを、場所と一緒に渡す。
fn sources(dir: &Path, check: &mut impl FnMut(&str, &str)) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let place = path.strip_prefix(ROOT).unwrap();
        let place = place.to_str().unwrap().replace('\\', "/");
        if HIDDEN.contains(&place.as_str()) {
            continue;
        }
        if path.is_dir() {
            sources(&path, check);
        } else if place.ends_with(".rs") && !place.ends_with("tests.rs") {
            check(&place, &read(&path));
        }
    }
}

/// 日本語の文字列を集める。属性、試験、ログ、起きないはずの誤りの説明は除く。
fn collect(tokens: TokenStream, texts: &mut Vec<String>) {
    let mut tokens = tokens.into_iter().peekable();
    while let Some(token) = tokens.next() {
        match token {
            TokenTree::Punct(mark) if mark.as_char() == '#' => {
                tokens.next_if(|next| next.to_string() == "!");
                let is_group = |next: &TokenTree| matches!(next, TokenTree::Group(_));
                let Some(attribute) = tokens.next_if(is_group) else {
                    continue;
                };
                if attribute.to_string().replace(' ', "") == "[cfg(test)]" {
                    // 付いている項目の終わりまで飛ばす。
                    let _ = tokens.find(|next| match next {
                        TokenTree::Group(group) => group.delimiter() == Delimiter::Brace,
                        next => next.to_string() == ";",
                    });
                }
            }
            TokenTree::Ident(name)
                if ["log", "expect", "panic"].iter().any(|skip| name == skip) =>
            {
                // `log::warn!(…)` の、かっこまで飛ばす。
                while tokens
                    .next_if(|next| !matches!(next, TokenTree::Group(_)) && is_path(next))
                    .is_some()
                {}
                tokens.next_if(|next| matches!(next, TokenTree::Group(_)));
            }
            TokenTree::Group(group) => collect(group.stream(), texts),
            TokenTree::Literal(literal) => {
                let source = literal.to_string();
                let is_text = source.starts_with(['"', 'r']);
                if is_text && source.contains(is_japanese) {
                    texts.push(joined(source.trim_matches(['r', '#', '"'])));
                }
            }
            _ => {}
        }
    }
}

/// かな、漢字と、「、」や全角の空白などの記号。
fn is_japanese(letter: char) -> bool {
    ('\u{3000}'..='\u{9fff}').contains(&letter)
}

/// 中国語にはない文字。「・」は、どちらでも使わない。
fn is_kana(letter: char) -> bool {
    ('\u{3041}'..='\u{30ff}').contains(&letter)
}

fn is_path(token: &TokenTree) -> bool {
    match token {
        TokenTree::Punct(mark) => [':', '!'].contains(&mark.as_char()),
        TokenTree::Ident(name) => {
            let levels = ["trace", "debug", "info", "warn", "error", "log"];
            levels.iter().any(|level| name == level)
        }
        _ => false,
    }
}

/// 行の終わりの `\` でつないだ文を、1つにする。
fn joined(source: &str) -> String {
    let mut lines = source.split("\\\n");
    let first = lines.next().unwrap_or_default().to_owned();
    lines.fold(first, |text, line| text + line.trim_start())
}
