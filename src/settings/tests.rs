//! 画面を出さない試験用のウィンドウで、設定画面が読み上げにどう見えるかを確かめる。

use std::fs;

use gpui::{AppContext as _, Context, Entity, TestAppContext, VisualTestContext, Window, px, size};
use gpui_kit::base::Root;
use serde_json::Value;

use super::{
    board::Spot,
    chooser::Purpose,
    style,
    update::{State, Updates},
    view::{Page, Settings},
};
use crate::{
    config::{Board, Paint},
    test_dir::TestDir,
};

/// 英語や中国語の Windows でも、日本語で確かめる。
const EXAMPLE: &str = include_str!("../config/example.toml");

struct Screen<'a> {
    settings: Entity<Settings>,
    cx: &'a mut VisualTestContext,
    _dir: TestDir,
}

impl<'a> Screen<'a> {
    fn new(name: &str, config: &str, cx: &'a mut TestAppContext) -> Self {
        let dir = TestDir::new(name);
        let path = dir.path().join("config.toml");
        fs::write(&path, format!("language = \"ja\"\n{config}")).unwrap();
        cx.update(|cx| {
            gpui_kit::init(cx);
            style::apply(cx);
        });
        let (events, _) = async_channel::unbounded();
        let mut made = None;
        let window = cx.add_window(|window, cx| {
            let settings = cx.new(|cx| Settings::new(path, events, window, cx));
            made = Some(settings.clone());
            Root::new(settings, window, cx)
        });
        let cx = VisualTestContext::from_window(window.into(), cx).into_mut();
        cx.simulate_resize(size(px(1040.), px(760.)));
        cx.simulate_accessibility_activation();
        Self {
            settings: made.unwrap(),
            cx,
            _dir: dir,
        }
    }

    fn act(&mut self, act: impl FnOnce(&mut Settings, &mut Window, &mut Context<Settings>)) {
        let settings = self.settings.clone();
        self.cx
            .update(|window, cx| settings.update(cx, |settings, cx| act(settings, window, cx)));
        self.cx.run_until_parked();
    }

    fn nodes(&mut self) -> Nodes {
        let json = self.cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.debug_a11y_tree_json()
        });
        Nodes(serde_json::from_str(&json.unwrap()).unwrap())
    }

    /// 今の画面の、読み上げで困る所を `found` に足す。
    fn check(&mut self, place: &str, found: &mut Vec<String>) {
        let nodes = self.nodes();
        if std::env::var_os("SKIMADO_SHOW_NODES").is_some() {
            println!("=== {place}\n{}", nodes.outline());
        }
        found.extend(
            nodes
                .problems()
                .into_iter()
                .map(|problem| format!("{place}: {problem}")),
        );
    }
}

/// 読み上げに渡したもの。
struct Nodes(Value);

impl Nodes {
    fn node(&self, id: &Value) -> &Value {
        &self.0["nodes"][id.as_str().unwrap()]
    }

    /// フォーカスのあるものとして読まれるものの、種類と名前。
    fn focused(&self) -> (String, String) {
        let own = &self.0["active_descendant_focus"];
        let id = if own.is_null() {
            &self.0["gpui_focus"]
        } else {
            own
        };
        match id.is_null() {
            true => Default::default(),
            false => (role(self.node(id)).into(), name(self.node(id)).into()),
        }
    }

    /// `role` のものの名前を、読む順に。
    fn names(&self, role: &str) -> Vec<String> {
        let mut names = Vec::new();
        self.walk(&self.0["root"], 0, &mut |node, _| {
            if self::role(node) == role {
                names.push(name(node).to_owned());
            }
        });
        names
    }

    fn problems(&self) -> Vec<String> {
        let mut found = Vec::new();
        if self.focused().1.is_empty() {
            found.push("フォーカスが、名前のない所にある。画面の全部が読まれる".into());
        }
        self.walk(&self.0["root"], 0, &mut |node, _| {
            let (role, name) = (role(node), name(node));
            let is_named = role == "Window" || role == "TextRun" || !name.trim().is_empty();
            if !is_named {
                found.push(format!("名前がない: {node}"));
            }
            if name.contains(['−', '＋', '•', '⠿']) {
                found.push(format!("記号のまま読まれる: {role} {name}"));
            }
            let part = match role {
                "TabList" => "Tab",
                "RadioGroup" => "RadioButton",
                "ListBox" => "ListBoxOption",
                "Tab" | "RadioButton" | "ListBoxOption" => {
                    if node["aria"]["position_in_set"].is_null() {
                        found.push(format!("何番目かわからない: {role} {name}"));
                    }
                    return;
                }
                _ => return,
            };
            let places: Vec<_> = self
                .children(node)
                .filter(|child| self::role(child) == part)
                .map(|child| child["aria"]["position_in_set"].as_u64())
                .collect();
            let count = node["aria"]["size_of_set"].as_u64().unwrap_or_default();
            let is_in_order = places.is_sorted() && places.iter().all(|place| *place < Some(count));
            if !is_in_order {
                found.push(format!("順番と数が合わない: {name} {places:?} / {count}"));
            }
        });
        found
    }

    fn children<'a>(&'a self, node: &'a Value) -> impl Iterator<Item = &'a Value> {
        let children = node["children"].as_array().into_iter().flatten();
        children.map(|id| self.node(id))
    }

    fn walk<'a>(&'a self, id: &'a Value, depth: usize, see: &mut impl FnMut(&'a Value, usize)) {
        let node = self.node(id);
        see(node, depth);
        for child in node["children"].as_array().into_iter().flatten() {
            self.walk(child, depth + 1, see);
        }
    }

    fn outline(&self) -> String {
        let mut text = format!("フォーカス: {:?}\n", self.focused());
        self.walk(&self.0["root"], 0, &mut |node, depth| {
            let mut aria = node["aria"].clone();
            aria.as_object_mut().unwrap().remove("on_action");
            text += &format!("{}{aria}\n", "  ".repeat(depth));
        });
        text
    }
}

fn role(node: &Value) -> &str {
    node["aria"]["role"].as_str().unwrap()
}

/// 読まれる名前。文字だけのものは、値が名前になる。
fn name(node: &Value) -> &str {
    let aria = &node["aria"];
    let name = aria["label"].as_str().or(aria["value"].as_str());
    name.unwrap_or_default()
}

fn assert_none(found: &[String]) {
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// 同じ ID のものが2つあるときも、GPUI がここで落ちる。
#[gpui::test]
fn every_page_can_be_read_aloud(cx: &mut TestAppContext) {
    let mut screen = Screen::new("read-pages", EXAMPLE, cx);
    let mut found = Vec::new();
    for page in Page::ALL {
        screen.act(|settings, window, cx| settings.open_page(page, window, cx));
        screen.check(page.label(), &mut found);
    }
    for paint in Paint::ALL {
        screen.act(|settings, window, cx| {
            settings.open_page(Page::Look, window, cx);
            settings.painting = Some(paint);
            settings.follow_paint(window, cx);
        });
        screen.check(paint.key(), &mut found);
    }
    assert_none(&found);
}

/// すべての種類のタイルと、ボタンの動作ごとの設定。
#[gpui::test]
fn every_tile_can_be_read_aloud(cx: &mut TestAppContext) {
    let kinds = [
        "media",
        "volume",
        "microphone",
        "brightness",
        "clock",
        "timer",
        "calendar",
        "events",
        "picture",
        "system",
        "agents",
        "usage",
    ];
    let kinds = kinds.map(|kind| format!("widget = \"{kind}\""));
    let actions = [
        "{ type = \"launch\", path = \"notepad.exe\" }",
        "{ type = \"keys\", keys = [\"Ctrl+C\", \"Ctrl+V\"] }",
        "{ type = \"page\", to = \"a\" }",
        "{ type = \"dashboard\" }",
    ];
    let actions =
        actions.map(|action| format!("widget = \"button\"\nlabel = \"押す\"\naction = {action}"));
    let tiles: Vec<_> = kinds.into_iter().chain(actions).collect();
    let mut config = String::from(
        "version = 1\n[[pages]]\nid = \"main\"\n[[dashboard.pages]]\nid = \"a\"\ngrid = { columns = 12, rows = 6 }\n",
    );
    for (index, tile) in tiles.iter().enumerate() {
        let (column, row) = (index % 6 * 2 + 1, index / 6 * 2 + 1);
        config +=
            &format!("[[dashboard.pages.tiles]]\npos = [{column}, {row}]\nspan = [2, 2]\n{tile}\n");
    }
    let mut screen = Screen::new("read-tiles", &config, cx);
    let mut found = Vec::new();
    let board = Board::Dashboard;
    screen.act(|settings, window, cx| settings.open_page(Page::Board(board), window, cx));
    for (index, tile) in tiles.iter().enumerate() {
        screen.act(|settings, window, cx| settings.look_at_tile(board, 0, index, window, cx));
        let nodes = screen.nodes();
        assert!(
            nodes.names("Heading").contains(&"サイズ".into()),
            "{tile}: {}",
            nodes.outline()
        );
        screen.check(tile, &mut found);
    }
    assert_none(&found);
}

/// マウスで選ぶと、フォーカスは見本の全体に移る。
#[gpui::test]
fn chosen_tile_is_read_instead_of_the_whole_window(cx: &mut TestAppContext) {
    let mut screen = Screen::new("read-chosen", EXAMPLE, cx);
    let mut focused = |tile| {
        screen.act(|settings, window, cx| {
            settings.open_page(Page::Board(Board::Dock), window, cx);
            settings.choose(tile, window, cx);
            settings.boards.focus.focus(window, cx);
        });
        screen.nodes().focused()
    };
    assert_eq!(focused(Some(0)), ("ListBoxOption".into(), "メモ帳".into()));
    assert_eq!(focused(None), ("ListBox".into(), "タイル".into()));
}

#[gpui::test]
fn choosers_can_be_read_aloud(cx: &mut TestAppContext) {
    let mut screen = Screen::new("read-choosers", EXAMPLE, cx);
    let mut found = Vec::new();
    screen.act(|settings, window, cx| settings.open_page(Page::Board(Board::Dock), window, cx));
    for (place, purpose) in [
        ("内容", Purpose::Add(Spot::Anywhere)),
        ("アイコン", Purpose::Icon),
    ] {
        screen.act(|settings, window, cx| settings.open_chooser(purpose, window, cx));
        screen.check(place, &mut found);
    }
    assert_none(&found);
}

#[gpui::test]
fn broken_file_is_read_aloud(cx: &mut TestAppContext) {
    let mut screen = Screen::new("read-broken", "version = 0\n", cx);
    let mut found = Vec::new();
    screen.check("誤り", &mut found);
    assert_none(&found);
    let nodes = screen.nodes();
    assert_eq!(nodes.focused(), ("Pane".into(), "Skimado の設定".into()));
    assert!(nodes.names("Label")[0].contains("version"));
}

/// 更新の行は、Store から入れたときだけ出る。
#[gpui::test]
fn every_state_of_the_update_can_be_read_aloud(cx: &mut TestAppContext) {
    let mut screen = Screen::new("read-update", EXAMPLE, cx);
    screen.act(|settings, window, cx| settings.open_page(Page::About, window, cx));
    let buttons = |screen: &mut Screen| {
        let names = screen.nodes().names("Button");
        let names = names.into_iter().filter(|name| name.starts_with("更新"));
        names.collect::<Vec<_>>()
    };
    assert!(buttons(&mut screen).is_empty());
    let mut found = Vec::new();
    for (state, button, note) in [
        (State::Unknown, "更新 確認", None),
        (State::Checking, "更新 確認", Some("確かめています")),
        (State::Latest, "更新 確認", Some("最新です")),
        (
            State::Found,
            "更新",
            Some("更新があります。入れる間だけ、ドックと設定画面が閉じます"),
        ),
        (State::Installing, "更新", Some("更新しています")),
    ] {
        screen.act(|settings, _, cx| {
            let mut updates = Updates::default();
            updates.state = state;
            settings.updates = Some(updates);
            cx.notify();
        });
        assert_eq!(buttons(&mut screen), [button]);
        let texts = screen.nodes().names("Label");
        assert!(
            note.is_none_or(|note| texts.contains(&note.into())),
            "{texts:?}"
        );
        screen.check(button, &mut found);
    }
    assert_none(&found);
}
