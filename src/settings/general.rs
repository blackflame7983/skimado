//! 「全般」のページ。

use gpui::{Context, Div, ParentElement as _, Styled as _, Window, div, px};

use super::{
    parts::{self, Choice, card, heading, pressable, row, switch, title},
    view::{Field, Settings},
};
use crate::{
    config::{Change, Config, Edge, MonitorSelector},
    surface::{self, SelectError, Topology},
};

/// ページを変える操作と、ダッシュボードを開閉する操作の名前。払う向きは、ドックの付いた辺で決まる。
fn swipe_labels(edge: Edge) -> [&'static str; 2] {
    match edge.is_vertical() {
        false => [
            "左右スワイプでページ切替",
            "上下スワイプでダッシュボード開閉",
        ],
        true => [
            "上下スワイプでページ切替",
            "左右スワイプでダッシュボード開閉",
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

impl Settings {
    pub fn general(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let edge = self.config.dock.edge;
        let [pages_label, dashboard_label] = swipe_labels(edge);
        let open = parts::face("open", "ファイルを開く");
        div()
            .child(title("全般"))
            .child(card([
                row(
                    "Windows と同時に起動",
                    None,
                    self.problem(Field::Autostart),
                    switch(
                        "Windows と同時に起動",
                        self.autostart,
                        |settings, is_on, _, cx| settings.set_autostart(is_on, cx),
                        window,
                        cx,
                    ),
                ),
                row(
                    "表示モニター",
                    why_hidden(&self.config, self.topology()).map(Into::into),
                    self.problem(Field::Monitor),
                    parts::select(&self.monitor, "表示モニター", window, cx).w(px(220.)),
                ),
            ]))
            .child(heading("操作"))
            .child(card([
                row(
                    pages_label,
                    Some("指でも、マウスのドラッグでも".into()),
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
                    "ホイールでページ切替",
                    Some("カーソルがドックかダッシュボードの上にあるとき".into()),
                    self.problem(Field::Wheel),
                    switch(
                        "ホイールでページ切替",
                        self.config.swipe.wheel,
                        |settings, is_on, window, cx| {
                            settings.change(Field::Wheel, Change::Wheel(is_on), window, cx);
                        },
                        window,
                        cx,
                    ),
                ),
            ]))
            .child(heading("設定ファイル"))
            .child(card([row(
                "この画面の内容を、テキストで編集",
                None,
                self.problem(Field::File),
                pressable("open", "設定ファイルを開く", open, window, cx)
                    .on_click(cx.listener(|settings, _, _, cx| settings.open_file(cx))),
            )]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::surface::{Monitor, MonitorId, PhysRect};

    /// 幅が 1920、高さが 1200 の、名前が `name` のタッチモニター。
    fn monitor(name: Option<&str>) -> Monitor {
        Monitor {
            id: MonitorId(1),
            name: name.map(String::from),
            rect: PhysRect {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1200,
            },
            dpi: 96,
            primary: false,
            touch: true,
            is_hdr: false,
        }
    }

    fn topology(monitors: Vec<Monitor>) -> Topology {
        Topology {
            monitors,
            had_touch: true,
        }
    }

    fn labels(names: &[Option<&str>], selected: &str) -> Vec<String> {
        let monitors = names.iter().map(|name| monitor(*name)).collect();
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
            let monitors = names.map(|name| monitor(name)).into();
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
}
