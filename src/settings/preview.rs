//! 今の見た目の見本。ドックと同じ部品で描く。

use gpui::{App, Bounds, Div, ParentElement as _, Pixels, Styled as _, div, point, px, size};

use super::style;
use crate::{
    config::{IconStyle, Look, Metric, View},
    date::Date,
    platform::{
        clock::{HourStyle, LocalTime},
        system::Reading,
    },
    text,
    theme::Theme,
    ui::{
        material, plate,
        tile::{self, Contents},
    },
    widgets::{self, live::Values, part::placed},
};

const PADDING: Pixels = px(12.);
const BORDER: Pixels = px(1.);
/// タイルの高さ。
const HEIGHT: Pixels = px(92.);
/// 時計、ボタン、リソースの幅の割合。
const SHARES: [f32; 3] = [1.1, 1.1, 1.6];
/// 再生を表す絵。
const PLAY: char = '\u{E768}';

/// 外側の幅が `width` の見本。
pub fn draw(look: &Look, width: Pixels, cx: &App) -> Div {
    let theme = &Theme::shown(look, cx);
    let gaps = theme.tile_gap * (SHARES.len() - 1) as f32;
    let unit = (width - (BORDER + PADDING) * 2. - gaps) / SHARES.iter().sum::<f32>();
    let mut left = PADDING;
    let [clock, button, system] = SHARES.map(|share| {
        let bounds = Bounds::new(point(left, PADDING), size(unit * share, HEIGHT));
        left += bounds.size.width + theme.tile_gap;
        bounds
    });
    let frame = |bounds| {
        let tile = placed(bounds).overflow_hidden().rounded(theme.radius);
        material::tile(tile, theme)
    };
    let shadows = [clock, button, system].map(|bounds| material::shadow(bounds, theme));
    let values = &values();
    let view = |view, bounds: Bounds<Pixels>| {
        frame(bounds).children(widgets::draw(&view, values, bounds.size, theme))
    };
    let time = View::Clock {
        date: true,
        seconds: false,
    };
    let metrics = vec![Metric::Cpu, Metric::Gpu, Metric::Memory];
    let contents = Contents::fit(button.size).styled(theme.icons);
    let play = match theme.icons {
        IconStyle::Plain => tile::glyph(PLAY, contents.icon),
        IconStyle::Plate => plate::symbol(PLAY, contents.icon, theme),
    };
    div()
        .relative()
        .h(HEIGHT + (BORDER + PADDING) * 2.)
        .rounded(style::CARD_RADIUS)
        .border(BORDER)
        .border_color(style::LINE)
        .bg(theme.board())
        .text_color(theme.text)
        .font_family(theme.face.name)
        .children(shadows.into_iter().flatten())
        .child(view(time, clock))
        .child(tile::fill(
            frame(button),
            &contents,
            Some(play),
            text::look::play(),
        ))
        .child(view(View::System(metrics), system))
}

/// いつも同じ、例の値。
fn values() -> Values {
    const GB: u64 = 1 << 30;
    let load = |percent, temperature| {
        Some(Reading::Load {
            percent,
            temperature,
        })
    };
    let memory = Reading::Amount {
        used: 15 * GB,
        total: 32 * GB,
    };
    let mut values = Values::of(&[
        (Metric::Cpu, load(34., None)),
        (Metric::Gpu, load(61., Some(64.))),
        (Metric::Memory, Some(memory)),
    ]);
    values.time = Some(LocalTime {
        date: Date::new(2026, 12, 20),
        hour: 21,
        minute: 45,
        second: 0,
        style: HourStyle {
            halves: false,
            padded: false,
        },
        week_start: 0,
    });
    values
}
