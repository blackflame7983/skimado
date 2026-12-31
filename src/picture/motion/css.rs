//! CSS に書いたアニメーション。

use std::{collections::HashMap, rc::Rc};

use resvg::usvg::roxmltree::{Node, NodeType};
use simplecss::{AttributeOperator, DeclarationTokenizer, Element, PseudoClass};

use super::timing::{Cycle, Ease, clock_value};

/// `@media` の中の `@media` を、どこまで読むか。
const DEPTH: usize = 4;

/// `@keyframes` の1つの時点。
#[derive(Debug, Clone, PartialEq)]
pub struct Key {
    pub share: f64,
    /// 同じ指定を並べた時点で、分け合う。
    pub values: Rc<[(String, String)]>,
    /// 次の時点までの速さ。
    pub ease: Option<Ease>,
}

/// `<style>` の中身。
#[derive(Debug, Default)]
pub struct Sheet {
    /// `@` で始まるものを除いた、ふつうの指定。
    pub plain: String,
    pub keys: HashMap<String, Vec<Key>>,
}

impl Sheet {
    pub fn parse(&mut self, text: &str) {
        self.parse_within(&without_comments(text), DEPTH);
    }

    fn parse_within(&mut self, text: &str, depth: usize) {
        let mut rest = text;
        while let Some(at) = rest.find('@') {
            self.plain.push_str(&rest[..at]);
            rest = &rest[at + 1..];
            let Some(open) = rest.find(['{', ';']) else {
                return;
            };
            let head = rest[..open].trim();
            if rest[open..].starts_with(';') {
                rest = &rest[open + 1..];
                continue;
            }
            let inside = block(&rest[open..]);
            rest = rest.get(open + inside.len() + 2..).unwrap_or_default();
            let (rule, name) = head.split_once(char::is_whitespace).unwrap_or((head, ""));
            match rule {
                "keyframes" | "-webkit-keyframes" => {
                    let name = name.trim().trim_matches(['"', '\'']).to_owned();
                    let keys = keys(inside);
                    match rule {
                        "keyframes" => _ = self.keys.insert(name, keys),
                        // 前に付くものは、付かないものがないときだけ使う。
                        _ => _ = self.keys.entry(name).or_insert(keys),
                    }
                }
                // ドックは、いつも動かしてよい画面として扱う。
                "media" if name.contains("no-preference") && depth > 0 => {
                    self.parse_within(inside, depth - 1);
                }
                _ => {}
            }
        }
        self.plain.push_str(rest);
    }
}

fn without_comments(text: &str) -> String {
    let mut plain = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("/*") {
        plain.push_str(before);
        rest = after.split_once("*/").map_or("", |(_, after)| after);
    }
    plain.push_str(rest);
    plain
}

/// `{` で始まる `text` の、閉じるまでの中身。
fn block(text: &str) -> &str {
    let mut depth = 0;
    for (index, c) in text.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return &text[1..index];
        }
    }
    &text[1..]
}

fn keys(text: &str) -> Vec<Key> {
    let mut keys = Vec::new();
    for rule in text.split('}') {
        let Some((shares, values)) = rule.split_once('{') else {
            continue;
        };
        let mut ease = None;
        let mut own = Vec::new();
        for value in DeclarationTokenizer::from(values) {
            match value.name {
                "animation-timing-function" => ease = Ease::parse(value.value),
                name => own.push((name.to_owned(), value.value.to_owned())),
            }
        }
        let own: Rc<[_]> = own.into();
        for share in shares.split(',') {
            let share = match share.trim() {
                "from" => Some(0.),
                "to" => Some(1.),
                share => share
                    .strip_suffix('%')
                    .and_then(|share| share.parse::<f64>().ok())
                    .map(|share| share / 100.),
            };
            if let Some(share) = share.filter(|share| (0. ..=1.).contains(share)) {
                keys.push(Key {
                    share,
                    values: own.clone(),
                    ease,
                });
            }
        }
    }
    // 同じ時点は、書いた順。
    keys.sort_by(|a, b| a.share.total_cmp(&b.share));
    keys
}

/// 要素に指定した、1つのアニメーション。
#[derive(Debug, PartialEq)]
pub struct Animation {
    pub name: String,
    pub cycle: Cycle,
    pub ease: Ease,
}

/// `animation` と、`animation-…` の指定。
pub fn animations(values: &[(String, String)]) -> Vec<Animation> {
    // `animation` は、それより前の指定を全部消す。
    let start = values.iter().rposition(|(name, _)| name == "animation");
    let mut list: Vec<Animation> = start.map_or_else(Vec::new, |start| {
        let parts = split(&values[start].1, ',');
        parts.iter().map(|part| shorthand(part)).collect()
    });
    let values = &values[start.map_or(0, |start| start + 1)..];
    // 数は、名前で決まる。名前は、長さなどより後ろに書いてもよい。
    if let Some((_, names)) = values.iter().rfind(|(name, _)| name == "animation-name") {
        list.resize_with(split(names, ',').len(), || shorthand(""));
    }
    for (name, value) in values {
        let parts = split(value, ',');
        let Some(name) = name.strip_prefix("animation-") else {
            continue;
        };
        for (index, animation) in list.iter_mut().enumerate() {
            // 足りない分は、はじめから、くり返す。
            let part = parts[index % parts.len()].trim();
            let cycle = &mut animation.cycle;
            match name {
                "name" => part.clone_into(&mut animation.name),
                "duration" => cycle.length = clock_value(part).unwrap_or(0.),
                "delay" => cycle.delay = clock_value(part).unwrap_or(0.),
                "timing-function" => animation.ease = Ease::parse(part).unwrap_or(Ease::EASE),
                "iteration-count" | "direction" | "fill-mode" => {
                    word(part, cycle);
                }
                _ => {}
            }
        }
    }
    list.retain(|animation| animation.cycle.length > 0. && animation.cycle.count > 0.);
    list
}

fn shorthand(text: &str) -> Animation {
    let mut animation = Animation {
        name: String::new(),
        cycle: Cycle {
            length: 0.,
            delay: 0.,
            count: 1.,
            is_reversed: false,
            alternates: false,
            holds: [false; 2],
        },
        ease: Ease::EASE,
    };
    let mut lengths = 0;
    for part in split(text.trim(), ' ') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let is_length = part.ends_with('s') && clock_value(part).is_some();
        if is_length {
            let length = clock_value(part).unwrap_or(0.);
            match lengths {
                0 => animation.cycle.length = length,
                _ => animation.cycle.delay = length,
            }
            lengths += 1;
        } else if let Some(ease) = Ease::parse(part) {
            animation.ease = ease;
        } else if !word(part, &mut animation.cycle) {
            part.clone_into(&mut animation.name);
        }
    }
    animation
}

/// 回数、向き、残し方のどれかなら、`cycle` に入れて `true`。
fn word(text: &str, cycle: &mut Cycle) -> bool {
    match text {
        "infinite" => cycle.count = f64::INFINITY,
        "normal" => (cycle.is_reversed, cycle.alternates) = (false, false),
        "reverse" => (cycle.is_reversed, cycle.alternates) = (true, false),
        "alternate" => (cycle.is_reversed, cycle.alternates) = (false, true),
        "alternate-reverse" => (cycle.is_reversed, cycle.alternates) = (true, true),
        "none" => cycle.holds = [false, false],
        "forwards" => cycle.holds = [false, true],
        "backwards" => cycle.holds = [true, false],
        "both" => cycle.holds = [true, true],
        "running" | "paused" => {}
        _ => match text.parse() {
            Ok(count) => cycle.count = count,
            Err(_) => return false,
        },
    }
    true
}

/// かっこの外の `by` で分けたもの。
pub fn split(text: &str, by: char) -> Vec<&str> {
    let mut depth = 0;
    text.split(|c: char| {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        depth == 0 && (c == by || (by == ' ' && c.is_ascii_whitespace()))
    })
    .collect()
}

/// 指定の相手を探すための、SVG の要素。
#[derive(Clone, Copy)]
pub struct Found<'a, 'input>(pub Node<'a, 'input>);

impl Element for Found<'_, '_> {
    fn parent_element(&self) -> Option<Self> {
        self.0.parent_element().map(Self)
    }

    fn prev_sibling_element(&self) -> Option<Self> {
        let mut before = self.0.prev_siblings().skip(1);
        before
            .find(|node| node.node_type() == NodeType::Element)
            .map(Self)
    }

    fn has_local_name(&self, name: &str) -> bool {
        self.0.tag_name().name() == name
    }

    fn attribute_matches(&self, name: &str, operator: AttributeOperator<'_>) -> bool {
        self.0
            .attribute(name)
            .is_some_and(|value| operator.matches(value))
    }

    fn pseudo_class_matches(&self, class: PseudoClass<'_>) -> bool {
        class == PseudoClass::FirstChild && self.prev_sibling_element().is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sheet_is_split_into_plain_rules_and_keyframes() {
        let mut sheet = Sheet::default();
        sheet.parse(
            "a{fill:red}/* @x */@keyframes spin{from{opacity:0;animation-timing-function:linear}\
             50%,to{opacity:1}}@media (prefers-reduced-motion:reduce){a{animation:none}}b{r:1}",
        );
        assert_eq!(sheet.plain, "a{fill:red}b{r:1}");
        let keys = &sheet.keys["spin"];
        let shares: Vec<_> = keys.iter().map(|key| key.share).collect();
        assert_eq!(shares, [0., 0.5, 1.]);
        assert_eq!(keys[0].ease, Some(Ease::Linear));
        assert_eq!(*keys[2].values, [("opacity".into(), "1".into())]);
    }

    #[test]
    fn deeply_nested_sheet_is_read_only_to_a_depth() {
        let open = "@media (prefers-reduced-motion:no-preference){";
        let nested = |depth: usize| {
            let mut sheet = Sheet::default();
            let inside = "a{fill:red}";
            sheet.parse(&format!(
                "{}{inside}{}",
                open.repeat(depth),
                "}".repeat(depth)
            ));
            sheet.plain
        };
        assert_eq!(nested(DEPTH), "a{fill:red}");
        assert_eq!(nested(100_000), "");
    }

    #[test]
    fn unclosed_sheet_does_not_break() {
        for text in [
            "@",
            "@keyframes a",
            "@keyframes a{",
            "@keyframes a{from{",
            "a{/*",
        ] {
            Sheet::default().parse(text);
        }
    }

    #[test]
    fn shorthand_and_long_names_say_the_same() {
        let read = |values: &[(&str, &str)]| {
            let values = values
                .iter()
                .map(|&(name, value)| (name.into(), value.into()));
            animations(&values.collect::<Vec<_>>())
        };
        let short = read(&[(
            "animation",
            "spin 2s cubic-bezier(0, 0, 1, 1) -.5s infinite alternate both",
        )]);
        let long = read(&[
            ("animation-name", "spin"),
            ("animation-duration", "2s"),
            ("animation-timing-function", "cubic-bezier(0, 0, 1, 1)"),
            ("animation-delay", "-.5s"),
            ("animation-iteration-count", "infinite"),
            ("animation-direction", "alternate"),
            ("animation-fill-mode", "both"),
        ]);
        assert_eq!(short, long);
        assert_eq!(short.len(), 1);
        let late = read(&[("animation-duration", "1s, 2s"), ("animation-name", "a, b")]);
        let early = read(&[("animation-name", "a, b"), ("animation-duration", "1s, 2s")]);
        assert_eq!(late, early, "書く順では変わらない");
        assert_eq!(late.len(), 2);
        assert_eq!(read(&[("animation", "a 1s, b 2s 3")]).len(), 2);
        assert_eq!(read(&[("animation", "none")]), []);
    }
}
