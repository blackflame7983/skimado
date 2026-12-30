//! ドックかダッシュボードの、どのページにも効く設定。タイルを選んでいないときに、ページの設定の隣に出す。

use std::ops::RangeInclusive;

use gpui::{Context, Div, ParentElement as _, Styled as _, Window, div, px};

use super::{
    parts::{self, panel, pressable, row, segments},
    view::{Field, Settings},
};
use crate::{
    config::{Animation, Board, Change, Config, Edge},
    surface::{self, Topology},
};

/// ドックを置くモニターがわからないときの、厚さの上限。
const DEFAULT_MAX_THICKNESS: u32 = 480;

/// `surface::thickness_range`。モニターがわからなければ、ふつうの大きさのモニターとみなす。
pub fn thickness_range(config: &Config, topology: Option<&Topology>) -> RangeInclusive<u32> {
    let monitor = topology.and_then(|topology| surface::select(topology, &config.monitor).ok());
    match monitor {
        Some(monitor) => surface::thickness_range(config, monitor),
        None => config.min_thickness()..=DEFAULT_MAX_THICKNESS.max(config.min_thickness()),
    }
}

impl Settings {
    pub fn whole_panel(
        &mut self,
        board: Board,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        match board {
            Board::Dock => self.dock_panel(window, cx),
            Board::Dashboard => self.dashboard_panel(window, cx),
        }
    }

    fn dock_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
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
        panel(
            "ドック全体",
            [
                row(
                    "位置",
                    None,
                    self.problem(Field::Edge),
                    segments("ドックの位置", &edges, edge, false, set_edge, window, cx),
                ),
                row(
                    "厚さ",
                    None,
                    self.problem(Field::Thickness),
                    self.thickness.draw("ドックの厚さ", window, cx),
                ),
            ],
        )
    }

    fn dashboard_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let dashboard = self.config.dashboard.as_ref();
        let animation = dashboard.map(|dashboard| dashboard.animation);
        let hotkey = dashboard.and_then(|dashboard| dashboard.hotkey);
        let animations = [
            ("スライド", Animation::Slide),
            ("バウンド", Animation::Bounce),
            ("なし", Animation::None),
        ];
        let set_animation =
            |settings: &mut Self, animation, window: &mut Window, cx: &mut Context<Self>| {
                let change = Change::Animation(animation);
                settings.change(Field::Animation, change, window, cx);
            };
        let label = match hotkey {
            Some(chord) => chord.to_string().replace('+', " + "),
            None => "キーを設定".into(),
        };
        let record = self.record_button(Field::Hotkey, label, window, cx);
        let clear = (hotkey.is_some() && !self.is_recording(Field::Hotkey)).then(|| {
            let name = "ダッシュボードを開閉するキーを解除";
            pressable("clear", name, parts::face("clear", "解除"), window, cx).on_click(
                cx.listener(|settings, _, window, cx| settings.set_hotkey(None, window, cx)),
            )
        });
        let animations = segments(
            "ダッシュボードのアニメーション",
            &animations,
            animation.unwrap_or_default(),
            false,
            set_animation,
            window,
            cx,
        );
        panel(
            "ダッシュボード全体",
            [
                row(
                    "開閉のアニメーション",
                    None,
                    self.problem(Field::Animation),
                    animations,
                ),
                row(
                    "開閉のショートカットキー",
                    Some("どのアプリの使用中でも使えます".into()),
                    self.problem(Field::Hotkey),
                    div().flex().gap(px(8.)).children(clear).child(record),
                ),
            ],
        )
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

    #[test]
    fn thickness_goes_from_the_cells_to_half_of_the_monitor() {
        let range = |dock: &str, dpi| {
            let text = format!("version = 1\n[dock]\n{dock}\n[[pages]]\nid = \"main\"");
            let config = config::parse(&text, Path::new("")).unwrap();
            let monitor = Monitor {
                id: MonitorId(1),
                name: None,
                rect: PhysRect {
                    left: 0,
                    top: 0,
                    right: 1920,
                    bottom: 1200,
                },
                dpi,
                primary: false,
                touch: true,
                is_hdr: false,
            };
            let topology = Topology {
                monitors: vec![monitor],
                had_touch: true,
            };
            thickness_range(&config, Some(&topology))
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
