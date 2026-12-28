//! 「全般」のページ。

use std::ops::RangeInclusive;

use gpui::{Context, Div, ParentElement as _, Styled as _, Window, div, px};

use super::{
    parts::{self, Choice, card, dim, heading, pressable, row, segments, switch, title},
    view::{Field, Settings},
};
use crate::{
    config::{Animation, Change, Config, Edge, MonitorSelector},
    surface::{self, SelectError, Topology},
};

/// ドックを置くモニターがわからないときの、厚さの上限。
const DEFAULT_MAX_THICKNESS: u32 = 480;

/// ページを変える操作と、ダッシュボードを開閉する操作の名前。払う向きは、ドックの付いた辺で決まる。
fn swipe_labels(edge: Edge) -> [&'static str; 2] {
    match edge.is_vertical() {
        false => [
            "左右に払って、ページを変える",
            "上下に払って、ダッシュボードを開閉する",
        ],
        true => [
            "上下に払って、ページを変える",
            "左右に払って、ダッシュボードを開閉する",
        ],
    }
}

/// 「表示するモニター」の選択肢。自動、メイン、つながっているモニターと、設定にあって、つながっていないモニター。
pub fn monitor_choices(
    topology: Option<&Topology>,
    selected: &MonitorSelector,
) -> Vec<Choice<MonitorSelector>> {
    let mut choices = vec![
        Choice {
            label: "自動（タッチ対応を優先）".into(),
            value: MonitorSelector::Auto,
        },
        Choice {
            label: "メインモニター".into(),
            value: MonitorSelector::Primary,
        },
    ];
    let monitors = topology.map_or(&[][..], |topology| &topology.monitors);
    for name in monitors.iter().filter_map(|monitor| monitor.name.as_ref()) {
        let choice = Choice {
            label: name.clone(),
            value: MonitorSelector::Name(name.clone()),
        };
        // 名前のないモニターは、設定に書けない。同じ名前のモニターは、見分けられない。
        if !name.is_empty() && !choices.contains(&choice) {
            choices.push(choice);
        }
    }
    if let MonitorSelector::Name(name) = selected
        && !choices.iter().any(|choice| choice.value == *selected)
    {
        // リモート接続の間は、名前を取れないので、つながっているかどうかもわからない。
        let is_known = topology.is_some() && monitors.iter().all(|monitor| monitor.name.is_some());
        choices.push(Choice {
            label: match is_known {
                true => format!("{name}（つながっていません）"),
                false => name.clone(),
            },
            value: selected.clone(),
        });
    }
    choices
}

/// ドックを出すモニターが決まらないときに、すること。
fn why_hidden(config: &Config, topology: Option<&Topology>) -> Option<&'static str> {
    let error = surface::select(topology?, &config.monitor).err()?;
    Some(match error {
        SelectError::NotFound => {
            "合うモニターがないので、ドックを隠しています。出したいモニターを選んでください"
        }
        SelectError::Ambiguous { .. } => {
            "合うモニターが2台以上あるので、ドックを隠しています。1台を選んでください"
        }
    })
}

/// `surface::thickness_range`。モニターがわからなければ、ふつうの大きさのモニターとみなす。
pub fn thickness_range(config: &Config, topology: Option<&Topology>) -> RangeInclusive<u32> {
    let monitor = topology.and_then(|topology| surface::select(topology, &config.monitor).ok());
    match monitor {
        Some(monitor) => surface::thickness_range(config, monitor),
        None => config.min_thickness()..=DEFAULT_MAX_THICKNESS.max(config.min_thickness()),
    }
}

impl Settings {
    pub fn general(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let edges = [
            ("下", Edge::Bottom),
            ("上", Edge::Top),
            ("左", Edge::Left),
            ("右", Edge::Right),
        ];
        let set_edge = |settings: &mut Self, edge, window: &mut Window, cx: &mut Context<Self>| {
            settings.change(Field::Edge, Change::Edge(edge), window, cx);
        };
        let edge = self.config.dock.edge;
        let [pages_label, dashboard_label] = swipe_labels(edge);
        let open = parts::face("open", "ファイルを開く");
        div()
            .child(title("全般"))
            .child(card([
                row(
                    "Windows と同時に起動する",
                    None,
                    self.problem(Field::Autostart),
                    switch(
                        "Windows と同時に起動する",
                        self.autostart,
                        |settings, is_on, _, cx| settings.set_autostart(is_on, cx),
                        window,
                        cx,
                    ),
                ),
                row(
                    "表示するモニター",
                    why_hidden(&self.config, self.topology()).map(Into::into),
                    self.problem(Field::Monitor),
                    parts::select(&self.monitor, "表示するモニター", window, cx).w(px(220.)),
                ),
                row(
                    "ドックの位置",
                    None,
                    self.problem(Field::Edge),
                    segments("ドックの位置", &edges, edge, false, set_edge, window, cx),
                ),
                row(
                    "ドックの厚さ",
                    None,
                    self.problem(Field::Thickness),
                    self.thickness.draw("ドックの厚さ", window, cx),
                ),
            ]))
            .child(heading("ページとダッシュボードの操作"))
            .child(card([
                row(
                    pages_label,
                    Some("指で払うか、マウスで引っぱります".into()),
                    self.problem(Field::SwipePages),
                    switch(
                        pages_label,
                        self.config.swipe.pages,
                        |settings, is_on, window, cx| {
                            let change = Change::SwipePages(is_on);
                            settings.change(Field::SwipePages, change, window, cx);
                        },
                        window,
                        cx,
                    ),
                ),
                row(
                    dashboard_label,
                    None,
                    self.problem(Field::SwipeDashboard),
                    switch(
                        dashboard_label,
                        self.config.swipe.dashboard,
                        |settings, is_on, window, cx| {
                            let change = Change::SwipeDashboard(is_on);
                            settings.change(Field::SwipeDashboard, change, window, cx);
                        },
                        window,
                        cx,
                    ),
                ),
                row(
                    "ホイールで、ページを変える",
                    Some("カーソルが、ドックかダッシュボードの上にあるとき".into()),
                    self.problem(Field::Wheel),
                    switch(
                        "ホイールで、ページを変える",
                        self.config.swipe.wheel,
                        |settings, is_on, window, cx| {
                            settings.change(Field::Wheel, Change::Wheel(is_on), window, cx);
                        },
                        window,
                        cx,
                    ),
                ),
            ]))
            .child(heading("ダッシュボードの開閉"))
            .child(self.dashboard_card(window, cx))
            .child(heading("設定ファイル"))
            .child(card([row(
                "この画面と同じ内容を、文字で編集できます",
                None,
                self.problem(Field::File),
                pressable("open", "設定ファイルを開く", open, window, cx)
                    .on_click(cx.listener(|settings, _, _, cx| settings.open_file(cx))),
            )]))
    }

    /// ダッシュボードにページがなければ、どちらの行も使えない。
    fn dashboard_card(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let dashboard = self.config.dashboard.as_ref();
        let is_disabled = dashboard.is_none();
        let animation = dashboard.map(|dashboard| dashboard.animation);
        let animation = animation.unwrap_or_default();
        let hotkey = dashboard.and_then(|dashboard| dashboard.hotkey);
        let animations = [
            ("スッ", Animation::Slide),
            ("ポイン", Animation::Bounce),
            ("なし", Animation::None),
        ];
        let set_animation =
            |settings: &mut Self, animation, window: &mut Window, cx: &mut Context<Self>| {
                let change = Change::Animation(animation);
                settings.change(Field::Animation, change, window, cx);
            };
        let is_recording = self.is_recording(Field::Hotkey);
        let label = match hotkey {
            Some(chord) => chord.to_string().replace('+', " + "),
            None => "キーを決める".into(),
        };
        let record = self
            .record_button(Field::Hotkey, label, window, cx)
            .disabled(is_disabled);
        let clear = (hotkey.is_some() && !is_recording).then(|| {
            let face = parts::face("clear", "消す");
            pressable(
                "clear",
                "ダッシュボードを開閉するキーを消す",
                face,
                window,
                cx,
            )
            .on_click(cx.listener(|settings, _, window, cx| settings.set_hotkey(None, window, cx)))
        });
        card([
            dim(
                row(
                    "動き",
                    None,
                    self.problem(Field::Animation),
                    segments(
                        "ダッシュボードの動き",
                        &animations,
                        animation,
                        is_disabled,
                        set_animation,
                        window,
                        cx,
                    ),
                ),
                is_disabled,
            ),
            dim(
                row(
                    "キー",
                    Some("どのアプリを使っているときでも効きます".into()),
                    self.problem(Field::Hotkey),
                    div().flex().gap(px(8.)).children(clear).child(record),
                ),
                is_disabled,
            ),
        ])
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::{
        config,
        surface::{Monitor, MonitorId, PhysRect},
    };

    /// 幅が 1920、高さが 1200 の、名前が `name` のタッチモニター。
    fn monitor(name: Option<&str>, dpi: u32) -> Monitor {
        Monitor {
            id: MonitorId(1),
            name: name.map(String::from),
            rect: PhysRect {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1200,
            },
            dpi,
            primary: false,
            touch: true,
        }
    }

    fn topology(monitors: Vec<Monitor>) -> Topology {
        Topology {
            monitors,
            had_touch: true,
        }
    }

    fn labels(names: &[Option<&str>], selected: &str) -> Vec<String> {
        let monitors = names.iter().map(|name| monitor(*name, 96)).collect();
        let selected = match selected {
            "" => MonitorSelector::Auto,
            name => MonitorSelector::Name(name.into()),
        };
        let choices = monitor_choices(Some(&topology(monitors)), &selected);
        assert!(choices.iter().any(|choice| choice.value == selected));
        choices.into_iter().map(|choice| choice.label).collect()
    }

    #[test]
    fn every_connected_monitor_can_be_chosen_once() {
        const AUTO: &str = "自動（タッチ対応を優先）";
        const MAIN: &str = "メインモニター";
        let names = [Some("A"), Some(""), Some("B"), Some("A")];
        assert_eq!(labels(&names, ""), [AUTO, MAIN, "A", "B"]);
        assert_eq!(labels(&names, "B"), [AUTO, MAIN, "A", "B"]);
        assert_eq!(
            labels(&names, "C"),
            [AUTO, MAIN, "A", "B", "C（つながっていません）"]
        );
        assert_eq!(labels(&[None], "C"), [AUTO, MAIN, "C"], "名前を取れない間");
    }

    #[test]
    fn hidden_dock_is_explained() {
        let why = |selected: &str| {
            let config = Config {
                monitor: MonitorSelector::Name(selected.into()),
                ..Config::default()
            };
            let names = [Some("A"), Some("B"), Some("B")];
            let monitors = names.map(|name| monitor(name, 96)).into();
            why_hidden(&config, Some(&topology(monitors)))
        };
        assert_eq!(why("A"), None);
        assert!(why("B").unwrap().contains("2台以上"));
        assert!(why("C").unwrap().contains("合うモニターがない"));
    }

    /// 実際に動く向きは、`ui::swipe` が決める。
    #[test]
    fn swipes_are_named_for_the_edge_of_the_dock() {
        for (edge, pages, dashboard) in [
            (Edge::Bottom, "左右", "上下"),
            (Edge::Top, "左右", "上下"),
            (Edge::Left, "上下", "左右"),
            (Edge::Right, "上下", "左右"),
        ] {
            let labels = swipe_labels(edge);
            assert!(labels[0].starts_with(pages), "{edge:?}");
            assert!(labels[1].starts_with(dashboard), "{edge:?}");
        }
    }

    #[test]
    fn thickness_goes_from_the_cells_to_half_of_the_monitor() {
        let range = |dock: &str, dpi| {
            let text = format!("version = 1\n[dock]\n{dock}\n[[pages]]\nid = \"main\"");
            let config = config::parse(&text, Path::new("")).unwrap();
            let monitors = vec![monitor(Some("A"), dpi)];
            thickness_range(&config, Some(&topology(monitors)))
        };
        assert_eq!(range("", 96), 172..=600);
        assert_eq!(range("", 192), 172..=300);
        let left = "edge = \"left\"\ngrid = { columns = 2, rows = 12 }";
        assert_eq!(range(left, 96), 172..=960);
        // 小さなモニターでも、逆さまの範囲にならない。
        assert_eq!(range("", 384), 172..=172);
        assert_eq!(
            thickness_range(&Config::default(), None),
            172..=DEFAULT_MAX_THICKNESS
        );
    }
}
