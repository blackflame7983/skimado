//! 音量のタイル。

use gpui::{
    AnyElement, Background, Bounds, Context, Div, InteractiveElement as _, IntoElement as _,
    ObjectFit, ParentElement as _, Pixels, Rgba, Stateful, StatefulInteractiveElement as _,
    Styled as _, StyledImage as _, div, img, linear_color_stop, linear_gradient,
    prelude::FluentBuilder as _, px,
};

use super::{
    deck::{Control, Deck, TileId},
    icons::{IconImage, snap},
    material,
    press::Piece,
    tile::{self, Contents, glyph},
};
use crate::{
    platform::volume::{Line, Sound, Volume},
    text,
    theme::{Theme, over},
    widgets::{
        part::{self, Align, Part, placed},
        volume::{Bar, Entry, Layout, entries, name_size, number_size, percent},
    },
};

/// アプリのアイコンを取り出せないときに出す、ウィンドウの絵。
const APP: char = '\u{E737}';
const MUTE: char = '\u{E74F}';

impl Deck {
    /// 全体とアプリごとの音量のタイル。
    pub(super) fn volume(
        &mut self,
        id: TileId,
        bounds: Bounds<Pixels>,
        scale: f32,
        sound: &Sound,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let entries = entries(sound);
        let Some(master) = entries.first() else {
            let inner = part::inner(bounds.size, theme);
            return self.frame(id, bounds, theme).child(message(
                inner,
                text::volume::no_output(),
                theme,
            ));
        };
        match Layout::fit(bounds.size, entries.len(), theme) {
            Layout::Whole => {
                let contents = Contents::fit(bounds.size);
                let symbol = glyph(symbol(master.volume), contents.icon);
                let [ground, held] = grounds(master.volume, theme);
                let tile = self.frame(id, bounds, theme).bg(ground);
                let tile = tile::fill(tile, &contents, Some(symbol), &value(master.volume));
                self.mutes(tile, id, 0, &master.line, held, cx)
            }
            Layout::Large { number, label, bar } => {
                let is_muted = master.volume.is_muted;
                let text = value(master.volume);
                // 「100」と「消音」が、幅に余裕を残して入る大きさ。
                let share = if is_muted { 0.3 } else { 0.5 };
                let size = (number.size.width * share).min(number.size.height * 0.8);
                let color = if is_muted { theme.muted } else { theme.text };
                let number = Part::text(number, Align::Center, text, size, color);
                let label = Part::text(
                    label,
                    Align::Center,
                    text::volume::no_master(),
                    px(16.),
                    theme.muted,
                );
                let bar = self.bar(id, 0, (&bar, master), scale, theme, cx);
                self.frame(id, bounds, theme)
                    .child(number.weight(theme.strong).draw())
                    .child(label.draw())
                    .child(bar)
            }
            Layout::Bars { bars, notice } => {
                let bars: Vec<_> = bars
                    .iter()
                    .zip(&entries)
                    .enumerate()
                    .map(|(index, row)| self.bar(id, index, row, scale, theme, cx))
                    .collect();
                let notice = notice.map(|bounds| message(bounds, text::volume::no_apps(), theme));
                self.frame(id, bounds, theme)
                    .children(bars)
                    .children(notice)
            }
        }
    }

    /// 1行の帯。左の絵が消音のボタンで、帯のどこからでもなぞれる。
    fn bar(
        &mut self,
        id: TileId,
        index: usize,
        (bar, entry): (&Bar, &Entry),
        scale: f32,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let Volume { is_muted, .. } = entry.volume;
        let color = if is_muted { theme.muted } else { theme.text };
        // 帯の中の位置に直す。
        let inside = |bounds: Bounds<Pixels>| bounds - bar.bounds.origin;

        let side = (bar.scale * 0.5).round();
        let picture = match &entry.icon {
            Some(icon) if !is_muted => self.app_icon(icon, side, scale, cx),
            _ => div()
                .when(is_muted, |icon| icon.text_color(theme.holiday))
                .child(glyph(symbol(entry.volume), side))
                .into_any_element(),
        };
        let icon = placed(inside(bar.icon))
            .id("mute")
            .rounded(theme.inner_radius)
            .child(picture);
        let icon = self.mutes(icon, id, index, &entry.line, theme.pressed.into(), cx);

        let name = bar.name.map(|bounds| {
            let size = name_size(bar.scale);
            let name = theme.face.clip(&entry.name, size, bounds.size.width);
            Part::text(inside(bounds), Align::Left, name, size, color).draw()
        });
        let value = bar.value.map(|bounds| {
            let size = match is_muted {
                true => name_size(bar.scale),
                false => number_size(bar.scale),
            };
            let text = value(entry.volume);
            Part::text(inside(bounds), Align::Right, text, size, color)
                .weight(theme.strong)
                .draw()
        });
        placed(bar.bounds)
            .id(("bar", index))
            .rounded(theme.inner_radius)
            .bg(fill(
                entry.volume.level,
                level_color(entry.volume, entry.icon.is_none(), theme),
                theme.button,
            ))
            .map(|bar| material::groove(bar, theme))
            .child(icon)
            .children(name)
            .children(value)
    }

    /// `element` を、`index` 行目の `line` を消音にするボタンにする。押している間の地は `pressed`。
    pub(super) fn mutes(
        &self,
        element: Stateful<Div>,
        id: TileId,
        index: usize,
        line: &Line,
        pressed: Background,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let line = line.clone();
        self.pressable_as(element, id, Some(Piece::Mute(index)), pressed)
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(Control::Mute(line.clone()))))
    }

    /// 一辺が `side` の、アプリのアイコン。
    fn app_icon(
        &mut self,
        source: &str,
        side: Pixels,
        scale: f32,
        cx: &Context<Self>,
    ) -> AnyElement {
        let (pixels, side) = snap(side, scale);
        match self.icons.get(source, pixels, cx) {
            IconImage::Loading { .. } => div().size(side).into_any_element(),
            IconImage::Unavailable => glyph(APP, side),
            IconImage::Ready { image, .. } => img(image.clone())
                .size(side)
                .object_fit(ObjectFit::Contain)
                .into_any_element(),
        }
    }
}

/// `message` の文字の大きさ。
pub(super) const NOTE: Pixels = px(16.);

/// `bounds` の中央に書く、1つの文。
pub(super) fn message(bounds: Bounds<Pixels>, phrases: [&'static str; 2], theme: &Theme) -> Div {
    placed(bounds)
        .flex_wrap()
        .gap_x(theme.face.width(text::list::space(), NOTE))
        .content_center()
        .text_size(NOTE)
        .line_height(px(22.))
        .text_color(theme.muted)
        .children(phrases.map(|phrase| div().child(phrase)))
}

/// タイル全体を1本の帯にしたときの、ふだんの地と、押している間の地。どちらも、今の音量で塗り分ける。
pub(super) fn grounds(volume: Volume, theme: &Theme) -> [Background; 2] {
    let rest = theme.tile_fill();
    let color = over(level_color(volume, true, theme), rest);
    let held = match volume.level {
        ..=0. => theme.held_whole(rest).into(),
        1.0.. => theme.held_whole(color).into(),
        _ => {
            let [color, rest] = theme.held(color, rest);
            fill(volume.level, color, rest)
        }
    };
    [fill(volume.level, color, rest), held]
}

/// 今の音量まで塗る色。アプリの音量でなければ、`is_main` にする。
fn level_color(volume: Volume, is_main: bool, theme: &Theme) -> Rgba {
    match volume.is_muted {
        true => theme.muted_level(),
        false => theme.level(is_main),
    }
}

/// 左から `level` までを `color` で、残りを `rest` で塗り分けた地。
pub(super) fn fill(level: f32, color: Rgba, rest: Rgba) -> Background {
    match level {
        ..=0. => rest.into(),
        1.0.. => color.into(),
        // 境目をわずかにぼかす。1か所にすると、割る数が 0 になる。
        _ => linear_gradient(
            90.,
            linear_color_stop(color, level - 0.0005),
            linear_color_stop(rest, level + 0.0005),
        ),
    }
}

/// 音量の大きさを表す、スピーカーの絵。
fn symbol(volume: Volume) -> char {
    match percent(volume.level) {
        _ if volume.is_muted => MUTE,
        0 => '\u{E992}',
        1..=33 => '\u{E993}',
        34..=66 => '\u{E994}',
        _ => '\u{E995}',
    }
}

fn value(volume: Volume) -> String {
    match volume.is_muted {
        true => text::volume::muted().into(),
        false => percent(volume.level).to_string(),
    }
}
