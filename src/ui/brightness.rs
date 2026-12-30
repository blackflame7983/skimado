//! モニターの明るさのタイル。

use gpui::{
    Bounds, Div, InteractiveElement as _, ParentElement as _, Pixels, Stateful, Styled as _,
    prelude::FluentBuilder as _, px,
};

use super::{
    deck::{Deck, TileId},
    material,
    tile::{self, Contents, glyph},
    volume::{NOTE, fill, message},
};
use crate::{
    platform::brightness::Screen,
    theme::{Theme, over},
    widgets::{
        part::{self, Align, Part, placed},
        volume::{Bar, Layout, name_size, number_size, percent},
    },
};

const SUN: char = '\u{E706}';
/// 明るさを変えられるモニターがないときの文と、それが入らない幅で書く文。
const NONE: [&str; 2] = ["明るさを変えられる", "モニターがありません"];
const NONE_SHORT: [&str; 2] = ["明るさ", FIXED];
/// 頼んでも変わらなかったときに、数字の代わりに書く文。
const FIXED: &str = "変更不可";
/// `FIXED` と名前の間。
const SPACE: Pixels = px(8.);

impl Deck {
    /// モニターごとの明るさのタイル。`screens` は、まだ読めていなければ `None`。
    pub(super) fn brightness(
        &mut self,
        id: TileId,
        bounds: Bounds<Pixels>,
        screens: Option<&[Screen]>,
        theme: &Theme,
    ) -> Stateful<Div> {
        let frame = self.frame(id, bounds, theme);
        let Some(screens) = screens else {
            return frame;
        };
        let Some(first) = screens.first() else {
            let inner = part::inner(bounds.size, theme);
            let fits = |line: &str| theme.face.width(line, NOTE) <= inner.size.width;
            let lines = match NONE.into_iter().all(fits) {
                true => NONE,
                false => NONE_SHORT,
            };
            return frame.child(message(inner, lines, theme));
        };
        match Layout::rows(bounds.size, screens.len(), theme) {
            Layout::Whole => {
                let contents = Contents::fit(bounds.size);
                let rest = theme.tile_fill();
                let color = over(theme.level(true), rest);
                let symbol = glyph(SUN, contents.icon);
                let tile = frame.bg(fill(first.level, color, rest));
                tile::fill(tile, &contents, Some(symbol), &value(first))
            }
            Layout::Large { number, label, bar } => {
                let share = if first.is_fixed { 0.2 } else { 0.5 };
                let size = (number.size.width * share).min(number.size.height * 0.8);
                let number = Part::text(number, Align::Center, value(first), size, theme.text);
                let name = theme.face.clip(&first.name, px(16.), label.size.width);
                let label = Part::text(label, Align::Center, name, px(16.), theme.muted);
                frame
                    .child(number.weight(theme.strong).draw())
                    .child(label.draw())
                    .child(row(0, &bar, first, theme))
            }
            Layout::Bars { bars, .. } => {
                let rows = bars.iter().zip(screens).enumerate();
                frame.children(rows.map(|(index, (bar, screen))| row(index, bar, screen, theme)))
            }
        }
    }
}

/// 1台の帯。どこからでもなぞれる。押しても、何も起きない。
fn row(index: usize, bar: &Bar, screen: &Screen, theme: &Theme) -> Stateful<Div> {
    // 帯の中の位置に直す。
    let inside = |bounds: Bounds<Pixels>| bounds - bar.bounds.origin;
    let icon = placed(inside(bar.icon)).child(glyph(SUN, (bar.scale * 0.5).round()));
    let size = match screen.is_fixed {
        true => name_size(bar.scale),
        false => number_size(bar.scale),
    };
    let text = value(screen);
    // 数字より長い文は、名前の場所を分けてもらう。
    let excess = bar.value.map_or(Pixels::ZERO, |bounds| {
        (theme.face.width(&text, size) - bounds.size.width).max(Pixels::ZERO)
    });
    let name = bar.name.map(|mut bounds| {
        bounds.size.width = (bounds.size.width - excess).max(Pixels::ZERO);
        let size = name_size(bar.scale);
        let name = theme.face.clip(&screen.name, size, bounds.size.width);
        Part::text(inside(bounds), Align::Left, name, size, theme.text).draw()
    });
    let value = bar.value.map(|mut bounds| {
        let room = bar.name.map_or(Pixels::ZERO, |name| name.size.width);
        let excess = excess.min((room - SPACE).max(Pixels::ZERO));
        bounds.origin.x -= excess;
        bounds.size.width += excess;
        Part::text(inside(bounds), Align::Right, text, size, theme.text)
            .weight(theme.strong)
            .draw()
    });
    placed(bar.bounds)
        .id(("screen", index))
        .rounded(theme.inner_radius)
        .bg(fill(screen.level, theme.level(true), theme.button))
        .map(|bar| material::groove(bar, theme))
        .child(icon)
        .children(name)
        .children(value)
}

fn value(screen: &Screen) -> String {
    match screen.is_fixed {
        true => FIXED.into(),
        false => percent(screen.level).to_string(),
    }
}
