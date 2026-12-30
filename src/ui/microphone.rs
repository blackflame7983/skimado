//! マイクのタイル。

use gpui::{
    Bounds, Context, Div, IntoElement as _, ParentElement as _, Pixels, Stateful, Styled as _, div,
    prelude::FluentBuilder as _, px,
};

use super::{
    deck::{Deck, TileId},
    tile::{self, Contents, glyph},
    volume::{fill, message},
};
use crate::{
    platform::volume::{Line, Volume},
    theme::Theme,
    widgets::{
        part,
        volume::{NO_MICROPHONE, microphone_label, percent},
    },
};

const ON: char = '\u{E720}';
const OFF: char = '\u{F781}';
/// 音量の数字も書ける、タイルの高さの下限。
const TALL: Pixels = px(180.);

impl Deck {
    /// タイル全体が、消音のボタンと、音量の帯を兼ねる。
    pub(super) fn microphone(
        &mut self,
        id: TileId,
        bounds: Bounds<Pixels>,
        microphone: Option<Volume>,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let Some(volume) = microphone else {
            let inner = part::inner(bounds.size, theme);
            return self
                .frame(id, bounds, theme)
                .child(message(inner, NO_MICROPHONE, theme));
        };
        let Volume { level, is_muted } = volume;
        let contents = Contents::fit(bounds.size);
        let symbol = div()
            .when(is_muted, |icon| icon.text_color(theme.holiday))
            .child(glyph(if is_muted { OFF } else { ON }, contents.icon));
        let room = bounds.size.width - px(12.);
        let label = microphone_label(is_muted, contents.text, room, theme.face);
        let ground = theme.tile_fill();
        let tile = self
            .frame(id, bounds, theme)
            .bg(fill(volume, true, ground, ground, theme));
        let tile = tile::fill(tile, &contents, Some(symbol.into_any_element()), label).when(
            bounds.size.height >= TALL && !is_muted,
            |tile| {
                tile.child(
                    div()
                        .h(contents.line)
                        .line_height(contents.line)
                        .child(percent(level).to_string()),
                )
            },
        );
        self.mutes(tile, id, 0, &Line::Microphone, theme, cx)
    }
}
