//! ある大きさのタイルに、何が見えるか。
//!
//! 見せ方は、ウィジェットが大きさに合わせて決める。ここでは、同じ計算を使って、その結果に点を付ける。

use gpui::{Pixels, Size, px};

use crate::{
    config::{Button, Metric, Product, View, Widget},
    date::Date,
    platform::clock::{HourStyle, LocalTime},
    theme::Theme,
    ui::tile::Contents,
    widgets::{
        agents, calendar, clock, live::Values, media, part::Part, system, timer, usage, volume,
    },
};

/// 音量のタイルで、見えていれば十分とみなす行の数。全体と、アプリ3つ。
const LINES: usize = 4;
/// 明るさのタイルに出したい、モニターの数。
const SCREENS: usize = 2;
/// エージェントのタイルで、見えていれば十分とみなす行の数。
const ROWS: usize = 3;
/// 使用量のタイルで、見えていれば十分とみなす枠の数。選んだ順に並ぶので、後ろのものは、なくても困らない。
const WINDOWS: usize = 6;

/// タイルの見え方。
#[derive(Debug, Clone, PartialEq)]
pub struct Sight {
    /// 見せたいもののうち、見えている割合。0 から 1 まで。
    pub share: f32,
    /// 小さくて見えていないもの。なければ `None`。
    pub lost: Option<&'static str>,
    /// これより広くしても、見えるものが増えない広さ。論理ピクセルの2乗。
    pub enough: f32,
    /// 高さの何倍の幅まで、使いやすいか。
    widest: f32,
    /// 幅の何倍の高さまで、使いやすいか。
    tallest: f32,
}

impl Sight {
    fn new(share: f32, lost: &'static str, enough: [f32; 2]) -> Self {
        Self {
            share: share.clamp(0., 1.),
            lost: (share < 0.99).then_some(lost),
            enough: enough[0] * enough[1],
            widest: 4.5,
            tallest: 3.,
        }
    }

    /// 大きさ `tile` としての、よさ。1 が一番よい。
    ///
    /// `room` は、ページに余裕があるときに、ふつうの何倍の広さを使うか。広すぎても、余っているのに狭くても、
    /// その分だけ下げる。
    pub fn score(&self, tile: Size<Pixels>, room: f32) -> f32 {
        let [width, height] = [tile.width, tile.height].map(Pixels::as_f32);
        let used = width * height / (self.enough * room);
        // ボタンは、広げても、押しやすくならない。
        let waste = if self.widest < 2. { 0.2 } else { 0.12 };
        let excess = (used - 1.).clamp(0., 3.) * waste;
        let shortage = if room > 1.2 {
            (1. - used / 0.7).clamp(0., 1.) * 0.3
        } else {
            0.
        };
        // 薄いドックでは、どのタイルも細長い。
        let wide = (width / height.max(140.) - self.widest).clamp(0., 2.);
        let tall = (height / width - self.tallest).clamp(0., 2.);
        let stretch = (wide + tall) * 0.3;
        self.share - excess - shortage - stretch
    }
}

/// 大きさ `tile` のタイルに置いた `widget` の見え方。
pub fn sight(widget: &Widget, tile: Size<Pixels>, theme: &Theme) -> Sight {
    match widget {
        Widget::Button(button) => of_button(button, tile, theme),
        Widget::Media { artwork } => of_media(*artwork, tile, theme),
        Widget::Volume => {
            let shown = match volume::Layout::fit(tile, LINES, theme) {
                volume::Layout::Bars { bars, .. } => bars.len(),
                volume::Layout::Whole | volume::Layout::Large { .. } => 0,
            };
            let share = [0.35, 0.55, 0.8, 0.95, 1.][shown.min(LINES)];
            Sight::new(share, "アプリごとの音量", [320., 230.])
        }
        Widget::Brightness => {
            let shown = match volume::Layout::rows(tile, SCREENS, theme) {
                volume::Layout::Bars { bars, .. } => bars.len(),
                volume::Layout::Whole | volume::Layout::Large { .. } => 0,
            };
            let share = [0.5, 0.75, 1.][shown.min(SCREENS)];
            Sight::new(share, "2台目からのモニターの明るさ", [300., 150.])
        }
        Widget::Microphone => {
            let contents = Contents::fit(tile);
            let is_clear = contents.icon >= px(40.);
            Sight {
                widest: 1.9,
                tallest: 1.5,
                ..Sight::new(
                    if is_clear { 1. } else { 0.75 },
                    "見分けやすい大きさの絵",
                    [160., 110.],
                )
            }
        }
        Widget::Timer(minutes) => {
            let layout = timer::Layout::fit(tile, &timer::Timer::Idle, minutes, theme);
            let shown = layout.buttons.len().max(1);
            let share = 0.4 + 0.6 * shown as f32 / minutes.len() as f32;
            Sight::new(
                share,
                "選んだ分数の全部",
                [100. * minutes.len() as f32, 110.],
            )
        }
        Widget::Agents { .. } => {
            // 大きさだけを見るので、行の数は、見せたい数より多ければよい。
            let layout = agents::Layout::fit(tile, ROWS * 4, theme);
            let agents::Layout::Rows(rows) = layout else {
                return Sight::new(0.3, "エージェントの題名と返答", [620., 210.]);
            };
            let share = [0.4, 0.6, 0.85, 1.][rows.visible().min(ROWS)];
            let share = if rows.is_wide() { share } else { share * 0.8 };
            Sight::new(share, "エージェントの一部の行か、返答", [620., 210.])
        }
        Widget::Picture(_) => {
            let is_clear = tile.width.min(tile.height) >= px(100.);
            let share = if is_clear { 1. } else { 0.7 };
            Sight::new(share, "画像の細かい所", [300., 220.])
        }
        Widget::View(view) => of_view(view, tile, theme),
    }
}

fn of_button(button: &Button, tile: Size<Pixels>, theme: &Theme) -> Sight {
    let contents = Contents::fit(tile);
    let room = tile.width - px(12.);
    let is_whole = theme.face.width(&button.label, contents.text) <= room;
    // 指で押すときに、絵で見分けられる大きさ。
    let is_clear = contents.icon >= px(40.);
    let share = match (is_whole, is_clear) {
        (true, true) => 1.,
        (false, true) => 0.85,
        (true, false) => 0.75,
        (false, false) => 0.6,
    };
    let lost = match is_whole {
        true => "見分けやすい大きさの絵",
        false => "ボタンの名前の全部",
    };
    Sight {
        // 横に長いと、どこを押すのかわかりにくい。
        widest: 1.9,
        tallest: 1.5,
        ..Sight::new(share, lost, [160., 150.])
    }
}

fn of_media(artwork: bool, tile: Size<Pixels>, theme: &Theme) -> Sight {
    let enough = match artwork {
        true => [640., 210.],
        false => [460., 210.],
    };
    match media::Layout::fit(tile, artwork, theme) {
        media::Layout::Button => Sight::new(0.3, "曲名と、前後の曲へのボタン", enough),
        media::Layout::Parts {
            artwork: picture,
            words,
            buttons,
            ..
        } => {
            // 曲名を約8文字。
            let is_roomy = words.size.width >= px(170.);
            let share = match (buttons.len(), picture.is_some() || !artwork) {
                (1, _) => 0.55,
                (_, false) => 0.85,
                (_, true) => 1.,
            };
            let share = if is_roomy { share } else { share - 0.15 };
            let lost = match (buttons.len(), is_roomy) {
                (1, _) => "前後の曲へのボタン",
                (_, false) => "曲名の後ろのほう",
                (_, true) => "曲の絵",
            };
            Sight {
                tallest: 1.2,
                ..Sight::new(share, lost, enough)
            }
        }
    }
}

fn of_view(view: &View, tile: Size<Pixels>, theme: &Theme) -> Sight {
    // 数字の幅が一番広い日時。
    let time = LocalTime {
        date: Date::new(2026, 12, 20),
        hour: 20,
        minute: 48,
        second: 48,
        style: HourStyle {
            halves: false,
            padded: true,
        },
        week_start: 0,
    };
    let has = |parts: &[Part], text: &str| parts.iter().any(|part| part.says(text));
    match view {
        &View::Clock { date, seconds } => {
            let parts = clock::parts(time, date, seconds, tile, theme);
            let has_date = !date || parts.iter().any(|part| part.says("12月20日"));
            let share = if has_date { 1. } else { 0.7 };
            Sight {
                tallest: 1.6,
                ..Sight::new(share, "日付", [300., 110.])
            }
        }
        &View::Calendar { holidays, events } => {
            let values = Values::default();
            let parts = calendar::parts(time, holidays, events, &values.schedule, tile, theme);
            let share = if has(&parts, "15") { 1. } else { 0.4 };
            Sight {
                widest: 2.2,
                tallest: 1.2,
                ..Sight::new(share, "今日のほかの日付", [320., 220.])
            }
        }
        View::Events { .. } => {
            let [width, height] = [tile.width, tile.height].map(Pixels::as_f32);
            let share = (height / 240.).min(1.) * (width / 300.).clamp(0.4, 1.);
            Sight {
                widest: 2.5,
                ..Sight::new(share, "この先の予定の一部", [340., 280.])
            }
        }
        View::System(metrics) => {
            let parts = system::parts(metrics, &Values::default(), tile, theme);
            let shown = |metric: &&Metric| has(&parts, &system::name(**metric));
            let shown = metrics.iter().filter(shown).count();
            let share = shown as f32 / metrics.len() as f32;
            let share = if tile.width >= px(200.) {
                share
            } else {
                share - 0.08
            };
            Sight::new(
                share,
                "選んだ項目の一部か、詳しい値",
                [300., 52. * metrics.len().max(2) as f32],
            )
        }
        View::Usage(products) => {
            let values = usage_of(products);
            let marks = usage::marks(products, &values, time, tile, theme);
            let wanted = (products.len() * 2).min(WINDOWS);
            let share = 0.3 + 0.7 * marks.len().min(wanted) as f32 / wanted as f32;
            Sight::new(
                share,
                "選んだ製品の使用量の一部",
                [280., 38. * wanted as f32],
            )
        }
    }
}

/// 選んだ製品の枠が、すべて届いたときの値。
fn usage_of(products: &[Product]) -> Values {
    let windows = [300, 10080];
    let usage = products.iter().flat_map(|product| {
        windows.map(|minutes| crate::plugin::agents::Usage {
            product: product.name().into(),
            minutes,
            percent: 50.,
            resets_at: None,
        })
    });
    let mut values = Values::default();
    values.usage = usage.collect();
    values
}

#[cfg(test)]
mod tests {
    use gpui::size;

    use super::*;

    /// 設定画面での名前（「ドライブ C」）は、タイルには書かない。
    #[test]
    fn a_drive_that_fits_is_not_called_lost() {
        let theme = Theme::default();
        let drive = Metric::Disk('C');
        let sight = |metrics: &[Metric], tile| {
            let widget = Widget::View(View::System(metrics.to_vec()));
            sight(&widget, tile, &theme).lost
        };
        assert_eq!(sight(&[Metric::Cpu, drive], size(px(600.), px(400.))), None);
        let crowded = [[Metric::Cpu, drive]; 4].concat();
        assert!(sight(&crowded, size(px(140.), px(80.))).is_some());
    }
}
