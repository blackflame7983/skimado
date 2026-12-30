//! AI が設定を変えたことを知らせて、元に戻せるようにする札。

use gpui::{Bounds, Div, ParentElement as _, Pixels, Point, Styled as _, point, px, size};

use super::{material, tile::MARGIN, tile::glyph, timer};
use crate::{
    config::trace::Burst,
    text,
    theme::Theme,
    widgets::part::{Part, placed},
};

const CLOSE: char = '\u{E711}';
/// 閉じる印を押す所の幅。
const CLOSE_WIDTH: Pixels = px(56.);
/// 「元に戻す」と、閉じる印の間。閉じるつもりで、元に戻してしまわないように、離す。
const APART: Pixels = px(32.);

/// 札の中の、押せるところ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zone {
    Undo,
    /// 「元に戻す」のほか。札を閉じる。
    Close,
}

/// 札の場所と、札の左上から数えた、中身の場所。
#[derive(Debug, PartialEq)]
pub struct Layout {
    pub plate: Bounds<Pixels>,
    text: Bounds<Pixels>,
    undo: Bounds<Pixels>,
    /// 閉じる印。細いドックでは出さない。印がなくても、札を押せば閉じる。
    close: Option<Bounds<Pixels>>,
}

impl Layout {
    /// `dock` の中央に重ねる。
    pub fn fit(dock: Bounds<Pixels>) -> Self {
        let room = dock.size - size(MARGIN * 2., MARGIN * 2.);
        let is_wide = room.width >= px(400.);
        let plate = match is_wide {
            true => size(room.width.min(px(600.)), room.height.min(px(112.))),
            false => size(room.width, room.height.min(px(136.))),
        };
        let shift = (dock.size - plate) / 2.;
        let origin = dock.origin + point(shift.width, shift.height);
        let inset = if plate.height < px(96.) || !is_wide {
            px(8.)
        } else {
            px(16.)
        };
        let inner = Bounds::new(Point::default(), plate).inset(inset);
        // 左端から `left` だけ離した、幅 `width` の列。
        let column = |left: Pixels, width: Pixels| {
            Bounds::new(point(left, inner.top()), size(width, inner.size.height))
        };
        let (text, undo, close) = if is_wide {
            let close = column(inner.right() - CLOSE_WIDTH, CLOSE_WIDTH);
            let undo = column(close.left() - APART - px(148.), px(148.));
            let left = inner.left() + px(8.);
            (
                column(left, undo.left() - px(16.) - left),
                undo,
                Some(close),
            )
        } else {
            let (mut text, mut undo) = (inner, inner);
            text.size.height = px(40.).min(inner.size.height * 0.4);
            undo.origin.y = text.bottom() + px(4.);
            undo.size.height = inner.bottom() - undo.top();
            // 狭ければ、印を出さない。
            let close = (inner.size.width >= px(160.)).then(|| {
                let mut close = undo;
                close.size.width = CLOSE_WIDTH;
                close.origin.x = inner.right() - CLOSE_WIDTH;
                undo.size.width = close.left() - px(16.) - undo.left();
                close
            });
            (text, undo, close)
        };
        Self {
            plate: Bounds::new(origin, plate),
            text,
            undo,
            close,
        }
    }

    /// ウィンドウの中の `position` にある、押せるところ。
    pub fn zone(&self, position: Point<Pixels>) -> Option<Zone> {
        let is_undo = (self.undo + self.plate.origin).contains(&position);
        self.plate.contains(&position).then_some(match is_undo {
            true => Zone::Undo,
            false => Zone::Close,
        })
    }
}

/// `pressed` は、今押しているところ。
pub fn draw(layout: &Layout, burst: Burst, pressed: Option<Zone>, theme: &Theme) -> Div {
    let undo = placed(layout.undo)
        .rounded(theme.inner_radius)
        .bg(theme.accent);
    let undo = match pressed {
        Some(Zone::Undo) => undo.opacity(0.7),
        _ => undo,
    };
    let label = Bounds::new(Point::default(), layout.undo.size).inset(px(4.));
    let button = timer::fitting(
        theme.face,
        label,
        &[
            text::notice::undo().to_owned(),
            text::notice::undo_short().to_owned(),
        ],
        px(18.),
        theme.on_accent,
    );
    let close = layout.close.map(|close| {
        let mark = placed(close).text_color(theme.muted);
        mark.child(glyph(CLOSE, px(18.)))
    });
    material::overlay(placed(layout.plate), theme)
        .children(words(layout, burst, theme).into_iter().map(Part::draw))
        .child(undo.children(button.map(|label| label.weight(theme.strong).draw())))
        .children(close)
}

/// 何が変わったか。何回分もまとめて戻すときは、2行目にそう書く。
fn words(layout: &Layout, burst: Burst, theme: &Theme) -> Vec<Part> {
    const NOTE: Pixels = px(15.);
    let titles = match (burst.layout, burst.look) {
        (true, true) => text::notice::changed_both(),
        (false, true) => text::notice::changed_look(),
        (_, false) => text::notice::changed_order(),
    };
    let titles = titles.map(str::to_owned);
    let room = layout.text;
    let (line, below) = (px(28.), NOTE * 1.5);
    let has_note = burst.count > 1 && room.size.height >= line + below;
    let used = line + if has_note { below } else { px(0.) };
    let row = |top: Pixels, height: Pixels| {
        Bounds::new(point(room.left(), top), size(room.size.width, height))
    };
    let top = room.center().y - used / 2.;
    let font = if room.size.width < px(200.) {
        px(17.)
    } else {
        px(20.)
    };
    let title = timer::fitting(theme.face, row(top, line), &titles, font, theme.text);
    let notes = [
        text::notice::undo_count(burst.count),
        text::notice::undo_count_short(burst.count),
    ];
    let note = has_note.then(|| {
        timer::fitting(
            theme.face,
            row(top + line, below),
            &notes,
            NOTE,
            theme.muted,
        )
    });
    let title = title.map(|title| title.weight(theme.strong));
    title.into_iter().chain(note.flatten()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::part::tests::{check, texts, themes};

    const ONCE: Burst = Burst {
        count: 1,
        layout: true,
        look: false,
    };
    const TWICE: Burst = Burst {
        count: 2,
        layout: true,
        look: true,
    };

    #[test]
    fn plate_can_be_read_and_pressed_on_any_dock() {
        for theme in themes() {
            // 下の辺と左の辺の、ふつうの厚さと、いちばん薄いとき。
            for (width, height) in [
                (1920., 240.),
                (1920., 96.),
                (1280., 172.),
                (240., 1200.),
                (172., 1200.),
                (96., 1200.),
            ] {
                let dock = Bounds::new(point(px(30.), px(700.)), size(px(width), px(height)));
                let layout = Layout::fit(dock);
                assert!(dock.contains(&layout.plate.origin));
                assert!(dock.contains(&layout.plate.bottom_right()));
                for burst in [ONCE, TWICE] {
                    let parts = words(&layout, burst, &theme);
                    assert!(!parts.is_empty(), "{width}×{height}");
                    check(&parts, layout.plate.size, &theme);
                }
                let undo = layout.undo + layout.plate.origin;
                assert!(undo.size.height >= px(48.), "{width}×{height} {undo:?}");
                assert_eq!(layout.zone(undo.center()), Some(Zone::Undo));
                let text = layout.text + layout.plate.origin;
                assert_eq!(layout.zone(text.center()), Some(Zone::Close));
                assert_eq!(layout.zone(dock.origin), None);
            }
        }
    }

    #[test]
    fn plate_tells_what_was_changed() {
        let layout = Layout::fit(Bounds::new(Point::default(), size(px(1920.), px(240.))));
        let written = |burst| {
            let parts = words(&layout, burst, &Theme::default());
            texts(&parts)
                .into_iter()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        assert_eq!(written(ONCE), ["AI が並びを変えました"]);
        assert_eq!(
            written(TWICE),
            [
                "AI が並びと見た目を変えました",
                "続けて変えた 2 回分を戻せます"
            ]
        );
    }
}
