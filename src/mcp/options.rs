//! タイルの項目。AI に見せるものと、AI から受け取るものを決める。

use serde_json::{Map, Value, json};

use crate::{
    config::{
        self, Action, Button, Fields, Fit, Icon, Kind, Metric, Pages, Product, Setting, View,
        Widget,
    },
    platform::apps::App,
    widgets::items::ADDABLE,
};

/// 入っているアプリの一覧を調べる。時間がかかるので、要るときだけ呼ぶ。
pub type Apps<'a> = &'a dyn Fn() -> Result<Vec<App>, String>;

/// ボタンの名前の長さの上限。
const LABEL: usize = 40;

/// ボタンの `opens` の書き方。
pub const OPENS: &str = "「app:アプリの名前」「next_page」「page:同じ並びのページの名前」「dashboard」「settings」のどれか";

/// 項目の値の形。
#[derive(Clone, Copy)]
enum Shape {
    Switch,
    Names,
    Minutes,
    Label,
    Fit,
    Minute,
}

/// `kind` のタイルに書ける項目。
fn shapes(kind: Kind) -> &'static [(&'static str, Shape)] {
    match kind {
        Kind::Button => &[("label", Shape::Label)],
        Kind::Media => &[("artwork", Shape::Switch)],
        Kind::Clock => &[("date", Shape::Switch), ("seconds", Shape::Switch)],
        Kind::Calendar => &[("holidays", Shape::Switch), ("events", Shape::Switch)],
        Kind::Events => &[("location", Shape::Switch)],
        Kind::System | Kind::Usage => &[("show", Shape::Names)],
        Kind::Volume | Kind::Microphone | Kind::Brightness => &[],
        Kind::Timer => &[("minutes", Shape::Minutes)],
        Kind::Agents => &[("replies", Shape::Switch)],
        // 画像は、利用者が設定画面で選ぶ。
        Kind::Picture => &[
            ("fit", Shape::Fit),
            ("every", Shape::Minute),
            ("shuffle", Shape::Switch),
        ],
    }
}

/// AI に見せる `widget` の項目。`pages` は、タイルのあるページの並び。
pub fn shown(widget: &Widget, pages: &Pages) -> Map<String, Value> {
    let shown = match widget {
        Widget::Button(Button { label, action, .. }) => {
            json!({ "label": label, "opens": opens(action.as_ref(), pages) })
        }
        Widget::Media { artwork } => json!({ "artwork": artwork }),
        Widget::Volume | Widget::Microphone | Widget::Brightness => json!({}),
        Widget::Timer(minutes) => json!({ "minutes": minutes }),
        Widget::Agents { replies } => json!({ "replies": replies }),
        // 場所と名前からは、好みや暮らしがわかるので見せない。
        Widget::Picture(picture) => json!({
            "fit": picture.fit.name(),
            "every": minutes(picture.every),
            "shuffle": picture.shuffle,
            "has_picture": picture.path.is_some(),
        }),
        Widget::View(View::Clock { date, seconds }) => json!({ "date": date, "seconds": seconds }),
        Widget::View(View::Calendar { holidays, events }) => {
            json!({ "holidays": holidays, "events": events })
        }
        Widget::View(View::Events { location }) => json!({ "location": location }),
        Widget::View(View::System(metrics)) => {
            let names: Vec<_> = metrics.iter().copied().map(Metric::name).collect();
            json!({ "show": names })
        }
        Widget::View(View::Usage(products)) => {
            let names: Vec<_> = products.iter().copied().map(Product::name).collect();
            json!({ "show": names })
        }
    };
    match shown {
        Value::Object(shown) => shown,
        _ => Map::new(),
    }
}

/// ボタンが何を開くか。起動するものの場所と、送るキーは見せない。
fn opens(action: Option<&Action>, pages: &Pages) -> String {
    match action {
        None => "nothing".into(),
        Some(Action::Launch { path, .. }) if path.starts_with("shell:AppsFolder") => "app".into(),
        Some(Action::Launch { .. }) => "file_or_link".into(),
        Some(Action::Keys(_)) => "keys".into(),
        Some(Action::Page(page)) => format!("page:{}", pages.get(*page).id),
        Some(Action::NextPage) => "next_page".into(),
        Some(Action::Dashboard) => "dashboard".into(),
        Some(Action::Settings) => "settings".into(),
    }
}

pub fn kind(name: &str) -> Result<Kind, String> {
    let found = ADDABLE.into_iter().find(|kind| kind.name() == name);
    found.ok_or_else(|| {
        let names = ADDABLE.map(Kind::name).join("、");
        format!("「{name}」という kind はありません。{names} のどれかです")
    })
}

/// `options` を、設定に書く項目にする。書けないものは、理由を付けて断る。
pub fn fields(
    kind: Kind,
    options: &Map<String, Value>,
    is_new: bool,
    apps: Apps,
) -> Result<Fields, String> {
    let is_button = kind == Kind::Button;
    let shapes = shapes(kind);
    let mut fields = Fields::new();
    if is_button && is_new {
        let opens = options.get("opens").and_then(Value::as_str);
        let opens = opens.ok_or_else(|| {
            format!("button を足すときは、options の opens に {OPENS}を書いてください")
        })?;
        fields = opening(opens, apps)?;
    }
    for (key, value) in options {
        if is_button && key == "opens" {
            if !is_new {
                return Err(
                    "今あるボタンの opens は変えられません。変えるなら、そのボタンを remove に入れて、\
                     新しいボタンを足してください"
                        .into(),
                );
            }
            continue;
        }
        let Some(&(key, shape)) = shapes.iter().find(|(known, _)| known == key) else {
            let known: Vec<_> = shapes.iter().map(|(key, _)| *key).collect();
            let known = match known.is_empty() {
                true => "何も書けません".to_owned(),
                false => format!("書けるのは {} です", known.join("、")),
            };
            let kind = kind.name();
            return Err(format!(
                "{kind} の options に「{key}」はありません。{known}"
            ));
        };
        let value = setting(key, shape, value)?;
        fields.retain(|(old, _)| *old != key);
        fields.push((key, Some(value)));
    }
    Ok(fields)
}

/// 新しいボタンが `opens` を開くための項目。コマンド、キー操作、Web ページは受け取らない。
fn opening(opens: &str, apps: Apps) -> Result<Fields, String> {
    let action = |fields: Fields| ("action", Some(Setting::Table(fields)));
    let kind = |kind: &str| ("type", Some(Setting::text(kind)));
    let label = |label: &str| ("label", Some(Setting::text(label)));
    let icon = |glyph| ("icon", Icon::Glyph(glyph).setting());
    match opens.split_once(':') {
        Some(("app", name)) => {
            let name = name.trim();
            let apps = apps()?;
            let is = |app: &&App| app.name.to_lowercase() == name.to_lowercase();
            let app = apps.iter().find(is).ok_or_else(|| {
                format!("「{name}」というアプリはありません。list_apps で名前を確かめてください")
            })?;
            let path = ("path", Some(Setting::text(&app.target)));
            // アイコンを書かなければ、アプリのアイコンになる。
            Ok(vec![label(&app.name), action(vec![kind("launch"), path])])
        }
        Some(("page", page)) => {
            let to = ("to", Some(Setting::text(page)));
            let action = action(vec![kind("page"), to]);
            Ok(vec![label(page), icon('\u{E7C3}'), action])
        }
        None if opens == "next_page" => Ok(vec![
            label("次へ"),
            icon('\u{E72A}'),
            action(vec![kind("next_page")]),
        ]),
        None if opens == "dashboard" => Ok(vec![
            label("ダッシュボード"),
            icon('\u{F246}'),
            action(vec![kind("dashboard")]),
        ]),
        None if opens == "settings" => Ok(vec![
            label("Skimado の設定"),
            icon('\u{E713}'),
            action(vec![kind("settings")]),
        ]),
        _ => Err(format!(
            "opens は、{OPENS}です。コマンド、キー操作、Web ページのボタンは、利用者が設定画面で作ります"
        )),
    }
}

/// 秒数を、AI に見せる分数に直す。
fn minutes(seconds: u32) -> Value {
    match seconds % 60 {
        0 => (seconds / 60).into(),
        _ => (f64::from(seconds) / 60.).into(),
    }
}

fn setting(key: &str, shape: Shape, value: &Value) -> Result<Setting, String> {
    let wrong = |expected: &str| format!("「{key}」には、{expected}を書いてください");
    let items = || value.as_array().filter(|items| !items.is_empty());
    let found = match shape {
        Shape::Switch => value.as_bool().map(Setting::Switch),
        Shape::Label => {
            let is_line = |text: &&str| text.is_empty() || config::is_plain_line(text, LABEL);
            value.as_str().filter(is_line).map(Setting::text)
        }
        Shape::Fit => {
            let fits = [Fit::Cover, Fit::Contain, Fit::Repeat].map(Fit::name);
            let name = value.as_str().filter(|name| fits.contains(name));
            name.map(Setting::text)
        }
        // 範囲は、設定を読むときに確かめる。
        Shape::Minute => value
            .as_f64()
            .map(|minutes| Setting::Minutes((minutes * 60.).round() as u32)),
        Shape::Names => items().and_then(|names| {
            let names = names.iter().map(|name| Some(name.as_str()?.to_owned()));
            Some(Setting::List(names.collect::<Option<_>>()?))
        }),
        Shape::Minutes => items().and_then(|minutes| {
            let minutes = minutes
                .iter()
                .map(|minute| u32::try_from(minute.as_u64()?).ok());
            Some(Setting::Numbers(minutes.collect::<Option<_>>()?))
        }),
    };
    found.ok_or_else(|| match shape {
        Shape::Switch => wrong("true か false"),
        Shape::Label => wrong(&format!("{LABEL} 文字までの1行")),
        Shape::Names => wrong("出すものの名前を、1つ以上の配列で"),
        Shape::Minutes => wrong("分数を、1つ以上の配列で"),
        Shape::Fit => wrong("cover、contain、repeat のどれか"),
        Shape::Minute => wrong("0.5 から 1440 の分数"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apps() -> Result<Vec<App>, String> {
        let app = |name: &str, target: &str| App {
            name: name.into(),
            target: target.into(),
        };
        Ok(vec![app("メモ帳", r"shell:AppsFolder\memo!App")])
    }

    fn read(kind: Kind, is_new: bool, options: Value) -> Result<Fields, String> {
        let Value::Object(options) = options else {
            panic!("{options}");
        };
        fields(kind, &options, is_new, &apps)
    }

    #[test]
    fn new_button_opens_only_what_skimado_knows() {
        for opens in ["next_page", "page:main", "dashboard", "settings"] {
            assert!(read(Kind::Button, true, json!({ "opens": opens })).is_ok());
        }
        let made = read(Kind::Button, true, json!({ "opens": "app:メモ帳" })).unwrap();
        assert_eq!(made[0], ("label", Some(Setting::text("メモ帳"))));
        let text = format!("{made:?}");
        assert!(text.contains(r"shell:AppsFolder\\memo!App"), "{text}");

        for opens in [
            "app:cmd.exe",
            "app:https://example.com",
            "https://example.com",
            r"C:\Windows\System32\cmd.exe",
            "keys:Ctrl+W",
            "app:",
            "",
        ] {
            let made = read(Kind::Button, true, json!({ "opens": opens }));
            assert!(made.is_err(), "{opens}: {made:?}");
        }
        assert!(read(Kind::Button, true, json!({ "label": "A" })).is_err());
    }

    #[test]
    fn target_of_a_button_never_changes() {
        for options in [
            json!({ "opens": "settings" }),
            json!({ "action": { "type": "keys", "keys": "Ctrl+W" } }),
            json!({ "path": "cmd" }),
            json!({ "icon": { "file": r"\\server\a.ico" } }),
        ] {
            let made = read(Kind::Button, false, options.clone());
            assert!(made.is_err(), "{options}: {made:?}");
        }
        let renamed = read(Kind::Button, false, json!({ "label": "絵" }));
        assert_eq!(renamed, Ok(vec![("label", Some(Setting::text("絵")))]));
    }

    #[test]
    fn options_belong_to_their_kind() {
        let cases = [
            (Kind::Clock, json!({ "seconds": true })),
            (Kind::System, json!({ "show": ["cpu", "gpu"] })),
            (Kind::Timer, json!({ "minutes": [5, 25] })),
            (Kind::Volume, json!({})),
            (Kind::Microphone, json!({})),
            (Kind::Brightness, json!({})),
            (Kind::Picture, json!({ "fit": "contain", "every": 60 })),
            (Kind::Picture, json!({ "every": 0.5 })),
        ];
        for (kind, options) in cases {
            assert!(read(kind, true, options.clone()).is_ok(), "{options}");
        }
        let wrong = [
            (Kind::Clock, json!({ "show": ["cpu"] })),
            (Kind::Clock, json!({ "seconds": "true" })),
            (Kind::System, json!({ "show": [] })),
            (Kind::System, json!({ "show": "cpu" })),
            (Kind::Timer, json!({ "minutes": [-5] })),
            (Kind::Volume, json!({ "label": "A" })),
            (Kind::Picture, json!({ "path": "C:\\a.png" })),
            (Kind::Picture, json!({ "fit": "fill" })),
            (Kind::Button, json!({ "label": "1\n2" })),
        ];
        for (kind, options) in wrong {
            assert!(read(kind, false, options.clone()).is_err(), "{options}");
        }
    }
}
