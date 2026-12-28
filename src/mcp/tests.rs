//! 1行の頼みから、1行の答えまで。設定ファイルは、本物を一時フォルダーに置く。

mod random;

use std::fs;

use super::*;
use crate::{
    config::{self, Config},
    test_dir::TestDir,
};

/// 見せてはいけないものを含む設定。
const CONFIG: &str = r##"version = 1
[plugins]
assistant = true

[[pages]]
id = "main"
# 時計のコメント
[[pages.tiles]]
widget = "clock"
pos = [1, 1]
span = [2, 2]
accent = "#FF8800"
[[pages.tiles]]
widget = "button"
pos = [3, 1]
span = [1, 2]
label = "秘密"
action = { type = "launch", path = 'C:\secret\tool.exe', args = ["--token=hidden"] }
[[pages.tiles]]
widget = "button"
pos = [4, 1]
span = [1, 2]
label = "キー"
action = { type = "keys", keys = "Ctrl+Shift+F12" }

[[pages]]
id = "音楽"
[[pages.tiles]]
widget = "media"
pos = [1, 1]
span = [4, 2]
[[pages.tiles]]
widget = "button"
pos = [5, 1]
span = [1, 2]
label = "戻る"
action = { type = "page", to = "main" }

[[dashboard.pages]]
id = "home"
[[dashboard.pages.tiles]]
widget = "calendar"
pos = [1, 1]
span = [4, 3]
"##;

struct Client {
    server: Server,
    dir: TestDir,
}

impl Client {
    fn new(name: &str) -> Self {
        Self::with(name, CONFIG)
    }

    fn with(name: &str, text: &str) -> Self {
        let dir = TestDir::new(name);
        let path = dir.path().join("config.toml");
        fs::write(&path, text).unwrap();
        Self {
            server: Server::new(path),
            dir,
        }
    }

    fn text(&self) -> String {
        fs::read_to_string(self.dir.path().join("config.toml")).unwrap()
    }

    fn config(&self) -> Config {
        config::parse(&self.text(), self.dir.path()).unwrap()
    }

    fn ask(&mut self, method: &str, mut params: Value) -> Value {
        params["_meta"] = json!({ VERSION_KEY: MODERN });
        let line =
            json!({ "jsonrpc": "2.0", "id": 7, "method": method, "params": params }).to_string();
        let answer = self.server.answer(&line).unwrap();
        assert_eq!(answer["id"], 7);
        assert!(!answer.to_string().contains('\n'));
        answer
    }

    /// 道具を使う。`Err` は、AI が読む理由。
    fn call(&mut self, name: &str, arguments: Value) -> Result<String, String> {
        let answer = self.ask(
            "tools/call",
            json!({ "name": name, "arguments": arguments }),
        );
        let result = &answer["result"];
        assert_eq!(result["resultType"], "complete", "{answer}");
        let text = result["content"][0]["text"].as_str().unwrap().to_owned();
        match result["isError"].as_bool().unwrap() {
            true => Err(text),
            false => Ok(text),
        }
    }

    fn layout(&mut self) -> Value {
        serde_json::from_str(&self.call("get_layout", json!({})).unwrap()).unwrap()
    }

    /// 今の `revision` を付けて、並びを変える。
    fn change(&mut self, mut wanted: Value) -> Result<Value, String> {
        wanted["revision"] = self.layout()["revision"].clone();
        let text = self.call("change_layout", wanted)?;
        Ok(serde_json::from_str(&text).unwrap())
    }

    /// `page` のタイルの、種類か名前と、場所。
    fn tiles(&mut self, page: &str) -> Vec<(String, [u64; 4])> {
        let layout = self.layout();
        let pages = layout["pages"].as_array().unwrap();
        let page = pages.iter().find(|it| it["page"] == page).unwrap();
        let tile = |tile: &Value| {
            let name = tile["options"]["label"].as_str().or(tile["kind"].as_str());
            let side = |key: &str, index: usize| tile[key][index].as_u64().unwrap();
            let place = [
                side("pos", 0),
                side("pos", 1),
                side("span", 0),
                side("span", 1),
            ];
            (name.unwrap().to_owned(), place)
        };
        page["tiles"].as_array().unwrap().iter().map(tile).collect()
    }
}

fn named(name: &str, place: [u64; 4]) -> (String, [u64; 4]) {
    (name.to_owned(), place)
}

#[test]
fn both_generations_of_clients_are_answered() {
    let mut client = Client::new("mcp-versions");
    let found = client.ask("server/discover", json!({}));
    let result = &found["result"];
    assert_eq!(result["supportedVersions"], json!([MODERN]));
    assert_eq!(result["resultType"], "complete");
    assert!(result["ttlMs"].is_u64() && result["cacheScope"].is_string());
    assert!(result["capabilities"]["extensions"][SKILLS].is_object());

    let mut legacy = |method: &str, params: Value| {
        let line = json!({ "jsonrpc": "2.0", "id": "a", "method": method, "params": params });
        client.server.answer(&line.to_string()).unwrap()
    };
    for version in LEGACY {
        let started = legacy("initialize", json!({ "protocolVersion": version }));
        assert_eq!(started["result"]["protocolVersion"], version);
        assert_eq!(started["result"]["serverInfo"]["name"], "skimado");
    }
    let started = legacy("initialize", json!({ "protocolVersion": "2024-11-05" }));
    assert_eq!(started["result"]["protocolVersion"], LEGACY[0]);
    assert_eq!(legacy("ping", json!({}))["result"], json!({}));
    let tools = legacy("tools/list", json!({}));
    assert!(
        tools["result"].get("resultType").is_none(),
        "前の版にはない"
    );

    let other = json!({ "_meta": { VERSION_KEY: "1900-01-01" } });
    let refused = legacy("tools/list", other);
    assert_eq!(refused["error"]["code"], -32022);
    assert_eq!(refused["error"]["data"]["supported"], json!([MODERN]));
}

#[test]
fn broken_messages_never_stop_the_server() {
    let mut client = Client::new("mcp-broken");
    let mut code = |line: &str| {
        client
            .server
            .answer(line)
            .map(|it| it["error"]["code"].clone())
    };
    assert_eq!(code("{"), Some((-32700).into()));
    assert_eq!(code("[]"), Some((-32600).into()));
    assert_eq!(code("1"), Some((-32600).into()));
    assert_eq!(code(""), None);
    assert_eq!(
        code(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#),
        None
    );
    assert_eq!(code(r#"{"jsonrpc":"2.0","id":1,"result":{}}"#), None);
    assert_eq!(
        code(r#"{"id":1,"method":"prompts/list"}"#),
        Some((-32601).into())
    );
    assert_eq!(
        code(r#"{"id":1,"method":"tools/call"}"#),
        Some((-32602).into())
    );
    assert_eq!(
        code(r#"{"id":1,"method":"tools/call","params":{"name":"rm"}}"#),
        Some((-32602).into())
    );
    assert_eq!(
        code(r#"{"id":1,"method":"resources/read","params":{"uri":"file:///C:/a"}}"#),
        Some((-32602).into())
    );
}

#[test]
fn guide_is_the_same_as_a_skill_and_as_a_tool() {
    let mut client = Client::new("mcp-guide");
    let listed = client.ask("skills/list", json!({}))["result"]["skills"][0].clone();
    let uri = json!({ "uri": listed["uri"] });
    let found = client.ask("skills/get", uri.clone());
    assert_eq!(found["result"]["skill"], listed);
    let read = client.ask("resources/read", uri);
    let text = read["result"]["contents"][0]["text"].as_str().unwrap();
    assert_eq!(client.call("get_layout_guide", json!({})).unwrap(), text);
}

#[test]
fn every_tool_has_a_schema_that_forbids_unknown_arguments() {
    let mut client = Client::new("mcp-tools");
    let tools = client.ask("tools/list", json!({}))["result"]["tools"].clone();
    for tool in tools.as_array().unwrap() {
        let name = tool["name"].as_str().unwrap();
        assert_eq!(tool["inputSchema"]["type"], "object", "{name}");
        assert_eq!(tool["inputSchema"]["additionalProperties"], false, "{name}");
        // 道具を探す検索は、説明文の初めの 4,096 文字だけを見る。
        assert!(tool["description"].as_str().unwrap().chars().count() < 1000);
        let wrong = client.call(name, json!({ "unknown": 1 }));
        assert!(wrong.is_err() || name == "undo_change", "{name}: {wrong:?}");
    }
    let first = INSTRUCTIONS.lines().next().unwrap();
    assert!(first.chars().count() <= 250, "Codex が出すのは、ここまで");
}

#[test]
fn nothing_works_until_the_user_turns_it_on() {
    let off = CONFIG.replace("assistant = true", "assistant = false");
    let mut client = Client::with("mcp-off", &off);
    for tool in tools::list() {
        let name = tool["name"].as_str().unwrap();
        let reason = client.call(name, json!({})).unwrap_err();
        assert!(reason.contains("オフ"), "{name}: {reason}");
    }
    assert_eq!(client.text(), off);
}

#[test]
fn secrets_are_never_shown() {
    let mut client = Client::new("mcp-secrets");
    let shown = client.layout().to_string();
    for secret in ["secret", "tool.exe", "token", "hidden", "F12", "Ctrl"] {
        assert!(!shown.contains(secret), "{secret}");
    }
    assert!(shown.contains("秘密"), "名前は見せる");
    assert!(shown.contains("file_or_link") && shown.contains("\"keys\""));
    assert!(shown.contains("page:main"));
    assert_eq!(
        client.layout()["not_set_up"],
        json!(["events", "agents", "usage", "weather"])
    );
}

/// 天気の場所からは、住んでいる所がわかる。
#[test]
fn place_of_the_weather_is_never_shown() {
    let place =
        "\n[weather]\nplace = { name = \"ないしょ市\", latitude = 35.45, longitude = 139.64 }\n";
    let mut client = Client::with("mcp-weather", &format!("{CONFIG}{place}"));
    let change = json!({ "remove": ["dock/main/1", "dock/main/2"], "pages": [{ "page": "dock/main", "arrange": true, "tiles": [
        { "tile": "dock/main/0" },
        { "kind": "weather" },
    ] }] });
    let changed = client.change(change).unwrap().to_string();
    let shown = client.layout().to_string();
    for text in [changed, shown] {
        assert!(text.contains("\"weather\""), "{text}");
        for secret in ["ないしょ", "35.45", "139.64"] {
            assert!(!text.contains(secret), "{text}");
        }
    }
    assert_eq!(
        client.layout()["not_set_up"],
        json!(["events", "agents", "usage"])
    );
}

#[test]
fn tiles_go_where_they_are_told_and_keep_everything_else() {
    let mut client = Client::new("mcp-place");
    let changed = client
        .change(json!({ "pages": [{ "page": "dock/main", "tiles": [
            { "tile": "dock/main/1" },
            { "tile": "dock/main/2", "options": { "label": "鍵" } },
            { "tile": "dock/main/0", "pos": [5, 1], "span": [3, 1] },
            { "kind": "timer", "options": { "minutes": [5, 25] } },
        ] }] }))
        .unwrap();
    assert_eq!(changed["applied"], true);
    assert_eq!(changed["changed_pages"].as_array().unwrap().len(), 1);
    assert_eq!(changed["revision"], client.layout()["revision"]);
    assert_eq!(
        client.tiles("dock/main"),
        [
            named("clock", [5, 1, 3, 1]),
            named("秘密", [3, 1, 1, 2]),
            named("鍵", [4, 1, 1, 2]),
            named("timer", [1, 1, 2, 2]),
        ],
        "書かなかったものは動かず、足したものは空いた所に入る"
    );
    let text = client.text();
    assert!(text.contains("# 時計のコメント") && text.contains("accent = \"#FF8800\""));
    assert!(text.contains(r"C:\secret\tool.exe"));
}

#[test]
fn arranged_page_spills_into_a_new_one_without_losing_a_tile() {
    let mut client = Client::new("mcp-arrange");
    let add = |kind: &str| json!({ "kind": kind });
    let mut tiles = vec![
        json!({ "tile": "dock/main/0" }),
        json!({ "tile": "dock/main/1" }),
        json!({ "tile": "dock/main/2" }),
        // 別のページから。
        json!({ "tile": "dock/音楽/0" }),
        json!({ "tile": "dashboard/home/0" }),
    ];
    tiles.extend(
        [
            "volume", "system", "agents", "usage", "media", "events", "timer",
        ]
        .map(add),
    );
    client
        .change(json!({ "pages": [{ "page": "dock/main", "arrange": true, "tiles": tiles }] }))
        .unwrap();
    let config = client.config();
    let names: Vec<_> = config.pages.iter().map(|page| page.id.as_str()).collect();
    assert_eq!(names[0], "main");
    assert_eq!(names.last(), Some(&"音楽"), "{names:?}");
    assert!(names.len() > 2, "入りきらない: {names:?}");
    let count: usize = config.pages.iter().map(|page| page.tiles.len()).sum();
    assert_eq!(count, 12 + 1, "戻るボタンは、音楽のページに残る");
    let home = client.tiles("dashboard/home");
    assert!(home.is_empty(), "{home:?}");
}

#[test]
fn pages_are_added_and_removed() {
    let mut client = Client::new("mcp-pages");
    client
        .change(json!({
            "pages": [
                { "page": "dock/作業", "tiles": [
                    { "kind": "clock" },
                    { "kind": "button", "options": { "opens": "page:main" } },
                ] },
                { "page": "dashboard/作業", "columns": 6, "rows": 4, "tiles": [
                    { "tile": "dock/音楽/0" },
                ] },
            ],
            "remove": ["dock/音楽/1"],
            "remove_pages": ["dock/音楽"],
        }))
        .unwrap();
    let config = client.config();
    let ids = |pages: &config::Pages| {
        let ids = pages.iter().map(|page| page.id.clone());
        ids.collect::<Vec<_>>()
    };
    assert_eq!(ids(&config.pages), ["main", "作業"]);
    let dashboard = config.dashboard.unwrap().pages;
    assert_eq!(ids(&dashboard), ["home", "作業"]);
    let added = dashboard.iter().last().unwrap();
    assert_eq!((added.grid.columns, added.grid.rows), (6, 4));
    assert_eq!(added.tiles.len(), 1);
}

#[test]
fn unclear_wishes_are_refused_without_touching_the_file() {
    let mut client = Client::new("mcp-refused");
    let page = |tiles: Value| json!({ "pages": [{ "page": "dock/main", "tiles": tiles }] });
    let whole = |more: Value| {
        page(json!([
            { "tile": "dock/main/0" }, { "tile": "dock/main/1" }, { "tile": "dock/main/2" }, more,
        ]))
    };
    let cases = [
        // 書き忘れ。
        (
            page(json!([{ "tile": "dock/main/0" }])),
            "dock/main/1、dock/main/2 が抜け",
        ),
        (
            json!({ "remove_pages": ["dock/音楽"] }),
            "dock/音楽/0、dock/音楽/1 が抜け",
        ),
        // 2回。
        (whole(json!({ "tile": "dock/main/0" })), "2回"),
        (whole(json!({ "tile": "dock/main/9" })), "ありません"),
        (
            whole(json!({ "tile": "dock/main/0", "kind": "clock" })),
            "どちらか1つ",
        ),
        (whole(json!({ "kind": "web" })), "web"),
        // 重なりと、はみ出し。
        (
            whole(json!({ "kind": "clock", "pos": [1, 1], "span": [1, 1] })),
            "重なります",
        ),
        (
            whole(json!({ "kind": "clock", "pos": [12, 1], "span": [2, 1] })),
            "はみ出します",
        ),
        // Web ページと、コマンド。
        (
            whole(json!({ "kind": "button", "options": { "opens": "https://example.com" } })),
            "利用者が設定画面で",
        ),
        (
            whole(json!({ "kind": "button", "options": { "opens": "page:ない" } })),
            "ない",
        ),
        (
            json!({ "pages": [{ "page": "dock/main", "rows": 9, "tiles": [
                { "tile": "dock/main/0" }, { "tile": "dock/main/1" }, { "tile": "dock/main/2" },
            ] }] }),
            "thickness",
        ),
        (
            json!({ "pages": [{ "page": "main", "tiles": [] }] }),
            "dock/",
        ),
        (
            json!({ "pages": [{ "page": "dashboard/home", "tiles": [
                { "tile": "dashboard/home/0" },
                { "kind": "button", "options": { "opens": "next_page" } },
            ] }] }),
            "ページが1つしか",
        ),
        (json!({ "remove_pages": ["dock/ない"] }), "ありません"),
        // main へ切り替えるボタンが残っている。
        (
            json!({
                "remove": ["dock/main/0", "dock/main/1", "dock/main/2"],
                "remove_pages": ["dock/main"],
            }),
            "main",
        ),
    ];
    for (wanted, part) in cases {
        let reason = client.change(wanted.clone()).unwrap_err();
        assert!(reason.contains(part), "{wanted}: {reason}");
        assert_eq!(client.text(), CONFIG, "{wanted}");
    }
}

#[test]
fn stale_wishes_are_refused() {
    let mut client = Client::new("mcp-stale");
    let revision = client.layout()["revision"].clone();
    let other = CONFIG.replace("span = [4, 3]", "span = [4, 4]");
    fs::write(client.dir.path().join("config.toml"), &other).unwrap();
    let wanted = json!({ "revision": revision, "remove": ["dock/main/0"] });
    let reason = client.call("change_layout", wanted).unwrap_err();
    assert!(reason.contains("読み直して"), "{reason}");
    assert_eq!(client.text(), other);
}

#[test]
fn trying_out_writes_nothing() {
    let mut client = Client::new("mcp-try");
    let wanted = json!({ "remove": ["dock/main/0"], "check_only": true });
    let tried = client.change(wanted).unwrap();
    assert_eq!(tried["applied"], false);
    assert_eq!(
        tried["changed_pages"][0]["tiles"].as_array().unwrap().len(),
        2
    );
    assert_eq!(tried["revision"], client.layout()["revision"]);
    assert_eq!(client.text(), CONFIG);

    let same = client.change(json!({ "pages": [] })).unwrap();
    assert_eq!(same["applied"], false);
    assert!(client.call("undo_change", json!({})).is_err());
}

#[test]
fn change_can_be_undone_byte_for_byte() {
    let mut client = Client::new("mcp-undo");
    client.change(json!({ "remove": ["dock/main/0"] })).unwrap();
    let first = client.text();
    assert_ne!(first, CONFIG);
    client.change(json!({ "remove": ["dock/main/0"] })).unwrap();
    client.call("undo_change", json!({})).unwrap();
    assert_eq!(client.text(), first);
    client.call("undo_change", json!({})).unwrap();
    assert_eq!(client.text(), CONFIG);
    assert!(client.call("undo_change", json!({})).is_err());
}

#[test]
fn dashboard_can_be_made_from_nothing() {
    let start = CONFIG.split("[[dashboard.pages]]").next().unwrap();
    let mut client = Client::with("mcp-dashboard", start);
    client
        .change(
            json!({ "pages": [{ "page": "dashboard/home", "arrange": true, "tiles": [
            { "kind": "calendar" }, { "kind": "system" }, { "kind": "clock" },
        ] }] }),
        )
        .unwrap();
    let dashboard = client.config().dashboard.unwrap();
    assert_eq!(dashboard.pages.iter().next().unwrap().tiles.len(), 3);
}

#[test]
fn runaway_calls_are_stopped() {
    let mut client = Client::new("mcp-limit");
    let start = Instant::now();
    for _ in 0..LIMIT {
        client.server.count(start).unwrap();
    }
    assert!(client.server.count(start).is_err());
    assert!(client.server.count(start + PERIOD).is_ok());
}

#[test]
fn only_the_wanted_part_of_the_look_changes() {
    let mut client = Client::new("mcp-look");
    let look = |client: &mut Client, mut wanted: Value| {
        wanted["revision"] = client.layout()["revision"].clone();
        let text = client.call("change_look", wanted)?;
        Ok::<Value, String>(serde_json::from_str(&text).unwrap())
    };
    let wanted = json!({ "base": "navy", "accent": "#FFB000", "gap": 8 });
    let done = look(&mut client, wanted).unwrap();
    assert_eq!(done["applied"], true);
    let config = client.config();
    assert_eq!(config.look.colors, config::Colors::Navy);
    assert_eq!((config.look.gap, config.look.radius), (8, 10));
    assert_eq!(done["look"]["seen_colors"]["accent"], "#FFB000");

    look(
        &mut client,
        json!({ "accent": null, "tile": "#203050", "save_as": "夜の海" }),
    )
    .unwrap();
    let config = client.config();
    assert_eq!(config.look.accent, None);
    assert_eq!(config.look.tile, config::Rgb::parse("#203050"));
    assert_eq!(config.look.gap, 8, "書いていないものは、そのまま");

    look(&mut client, json!({ "base": "桜" })).unwrap();
    assert_eq!(client.config().look.colors, config::Colors::Sakura);
    look(&mut client, json!({ "base": "夜の海" })).unwrap();
    assert_eq!(client.config().look, config.look, "取っておいたもの");
    let shown: Value = serde_json::from_str(&client.call("get_look", json!({})).unwrap()).unwrap();
    assert_eq!(shown["saved_themes"], json!(["夜の海"]));
    assert_eq!(shown["presets"].as_array().unwrap().len(), 15);

    client.call("undo_change", json!({})).unwrap();
    assert_eq!(client.config().look.colors, config::Colors::Sakura);
}

#[test]
fn unreadable_looks_are_refused() {
    let mut client = Client::new("mcp-unreadable");
    let revision = client.layout()["revision"].clone();
    let cases = [
        (json!({ "tile": "#FFFFFF", "text": "#DDDDDD" }), "text"),
        (json!({ "accent": "#26282C" }), "accent"),
        (json!({ "accent": "red" }), "#5B9DFF"),
        (json!({ "base": "ない" }), "ない"),
        (json!({ "radius": 99 }), "0 から 24"),
        (json!({ "material": "metal" }), "引数の形"),
        (json!({ "font": "Arial" }), "引数の形"),
        (json!({ "gap": 24, "save_as": "" }), "名前"),
    ];
    for (mut wanted, part) in cases {
        wanted["revision"] = revision.clone();
        let reason = client.call("change_look", wanted.clone()).unwrap_err();
        assert!(reason.contains(part), "{wanted}: {reason}");
        assert_eq!(client.text(), CONFIG, "{wanted}");
    }
    let save = json!({ "revision": revision, "save_as": "同じ" });
    client.call("change_look", save.clone()).unwrap();
    let reason = client.call("change_look", save).unwrap_err();
    assert!(reason.contains("もうあります"), "{reason}");
    assert_eq!(
        client.text(),
        CONFIG,
        "取っておくだけなら、設定は変わらない"
    );
}

#[test]
fn tile_leaves_an_arranged_page_in_any_order() {
    for order in [["main", "作業"], ["作業", "main"]] {
        let mut client = Client::new(&format!("mcp-leave-{}", order[0].len()));
        let pages = order.map(|page| match page {
            "main" => json!({ "page": "dock/main", "arrange": true, "tiles": [
                { "tile": "dock/main/0" }, { "tile": "dock/main/1" },
            ] }),
            _ => json!({ "page": "dock/作業", "arrange": true, "tiles": [
                { "tile": "dock/main/2" },
            ] }),
        });
        client.change(json!({ "pages": pages })).unwrap();
        assert_eq!(client.tiles("dock/main").len(), 2);
        assert_eq!(client.tiles("dock/作業").len(), 1);
    }
}

#[test]
fn numbers_out_of_range_are_refused() {
    let mut client = Client::new("mcp-numbers");
    let tiles = json!([
        { "tile": "dock/main/0" }, { "tile": "dock/main/1" }, { "tile": "dock/main/2" },
    ]);
    for (columns, rows) in [(0, 2), (12, 0), (25, 2), (12, 255)] {
        for arrange in [true, false] {
            let reason = client
                .change(json!({ "pages": [{
                    "page": "dock/main", "columns": columns, "rows": rows,
                    "arrange": arrange, "tiles": tiles,
                }] }))
                .unwrap_err();
            assert!(reason.contains("1 から 24"), "{columns}×{rows}: {reason}");
        }
    }
    for (pos, span) in [([255, 1], [255, 1]), ([0, 0], [1, 1]), ([1, 1], [0, 2])] {
        let tile = json!({ "tile": "dock/main/0", "pos": pos, "span": span });
        let reason = client
            .change(json!({ "pages": [{ "page": "dock/main", "tiles": [
                tile, { "tile": "dock/main/1" }, { "tile": "dock/main/2" }, { "kind": "clock" },
            ] }] }))
            .unwrap_err();
        assert!(reason.contains("1 から 24"), "{pos:?} {span:?}: {reason}");
    }
    let many: Vec<_> = (0..101).map(|_| json!({ "kind": "clock" })).collect();
    let many = json!({ "pages": [{ "page": "dock/新", "arrange": true, "tiles": many }] });
    assert!(client.change(many).unwrap_err().contains("100 枚"));
    let tricky = "a\u{202e}b";
    let page = json!({ "pages": [{ "page": format!("dock/{tricky}"), "tiles": [] }] });
    assert!(client.change(page).unwrap_err().contains("1行"));
    assert_eq!(client.text(), CONFIG);
}

#[test]
fn broken_file_does_not_leak_what_is_written_in_it() {
    let cases = [
        ("keys = \"Ctrl+Shift+F12\"", "keys = \"Ctrl+himitsu\""),
        ("args = [\"--token=hidden\"]", "args = \"--token=himitsu\""),
        (
            "version = 1",
            "version = 1\ncalendars = [\"https://himitsu.example\"]",
        ),
    ];
    for assistant in ["true", "false"] {
        for (index, (from, to)) in cases.into_iter().enumerate() {
            let text = CONFIG
                .replace(from, to)
                .replace("assistant = true", &format!("assistant = {assistant}"));
            let mut client = Client::with(&format!("mcp-leak-{assistant}-{index}"), &text);
            let reason = client.call("get_layout", json!({})).unwrap_err();
            assert!(!reason.contains("himitsu"), "{reason}");
            assert!(reason.contains("行目"), "{reason}");
        }
    }
}
