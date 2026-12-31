//! ドックに重ねて、AI が設定を変えたことか、更新があることを知らせる札。
//!
//! 押せるのは、することのボタン1つと、閉じる印だけ。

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
/// ボタンと、閉じる印の間。閉じるつもりで、元に戻してしまわないように、離す。
const APART: Pixels = px(32.);

/// 札が知らせること。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum News {
    /// AI が設定を変えた。元に戻せる。
    Changed(Burst),
    /// Skimado の更新がある。
    Update,
}

impl News {
    /// ボタンの文字。長い順。
    fn action(self) -> [&'static str; 2] {
        match self {
            Self::Changed(_) => [text::notice::undo(), text::notice::undo_short()],
            Self::Update => [text::notice::update_now(); 2],
        }
    }

    /// 1行目。長い順。
    fn titles(self) -> Vec<String> {
        let burst = match self {
            Self::Changed(burst) => burst,
            Self::Update => return text::notice::update().map(str::to_owned).into(),
        };
        let titles = match (burst.layout, burst.look) {
            (true, true) => text::notice::changed_both(),
            (false, true) => text::notice::changed_look(),
            (_, false) => text::notice::changed_order(),
        };
        titles.map(str::to_owned).into()
    }

    /// 2行目。長い順。何回分もまとめて戻すときは、そう書く。
    fn notes(self) -> Option<[String; 2]> {
        match self {
            Self::Changed(burst) => (burst.count > 1).then(|| {
                [
                    text::notice::undo_count(burst.count),
                    text::notice::undo_count_short(burst.count),
                ]
            }),
            Self::Update => Some(text::notice::update_note().map(str::to_owned)),
        }
    }
}

/// 札の中の、押せるところ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zone {
    /// 「元に戻す」か「更新」。
    Act,
    /// ボタンのほか。札を閉じる。
    Close,
}

/// 札の場所と、札の左上から数えた、中身の場所。
#[derive(Debug, PartialEq)]
pub struct Layout {
    pub plate: Bounds<Pixels>,
    text: Bounds<Pixels>,
    act: Bounds<Pixels>,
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
        let (text, act, close) = if is_wide {
            let close = column(inner.right() - CLOSE_WIDTH, CLOSE_WIDTH);
            let act = column(close.left() - APART - px(148.), px(148.));
            let left = inner.left() + px(8.);
            (column(left, act.left() - px(16.) - left), act, Some(close))
        } else {
            let (mut text, mut act) = (inner, inner);
            text.size.height = px(40.).min(inner.size.height * 0.4);
            act.origin.y = text.bottom() + px(4.);
            act.size.height = inner.bottom() - act.top();
            // 狭ければ、印を出さない。
            let close = (inner.size.width >= px(160.)).then(|| {
                let mut close = act;
                close.size.width = CLOSE_WIDTH;
                close.origin.x = inner.right() - CLOSE_WIDTH;
                act.size.width = close.left() - px(16.) - act.left();
                close
            });
            (text, act, close)
        };
        Self {
            plate: Bounds::new(origin, plate),
            text,
            act,
            close,
        }
    }

    /// ウィンドウの中の `position` にある、押せるところ。
    pub fn zone(&self, position: Point<Pixels>) -> Option<Zone> {
        let is_act = (self.act + self.plate.origin).contains(&position);
        self.plate.contains(&position).then_some(match is_act {
            true => Zone::Act,
            false => Zone::Close,
        })
    }
}

/// `pressed` は、今押しているところ。
pub fn draw(layout: &Layout, news: News, pressed: Option<Zone>, theme: &Theme) -> Div {
    let act = placed(layout.act)
        .rounded(theme.inner_radius)
        .bg(theme.accent);
    let act = match pressed {
        Some(Zone::Act) => act.opacity(0.7),
        _ => act,
    };
    let label = Bounds::new(Point::default(), layout.act.size).inset(px(4.));
    let button = timer::fitting(
        theme.face,
        label,
        &news.action().map(str::to_owned),
        px(18.),
        theme.on_accent,
    );
    let close = layout.close.map(|close| {
        let mark = placed(close).text_color(theme.muted);
        mark.child(glyph(CLOSE, px(18.)))
    });
    material::overlay(placed(layout.plate), theme)
        .children(words(layout, news, theme).into_iter().map(Part::draw))
        .child(act.children(button.map(|label| label.weight(theme.strong).draw())))
        .children(close)
}

fn words(layout: &Layout, news: News, theme: &Theme) -> Vec<Part> {
    const NOTE: Pixels = px(15.);
    let titles = news.titles();
    let room = layout.text;
    let (line, below) = (px(28.), NOTE * 1.5);
    let notes = news.notes();
    let notes = notes.filter(|_| room.size.height >= line + below);
    let used = line + if notes.is_some() { below } else { px(0.) };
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
    let note = notes.map(|notes| {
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

    const ONCE: News = News::Changed(Burst {
        count: 1,
        layout: true,
        look: false,
    });
    const TWICE: News = News::Changed(Burst {
        count: 2,
        layout: true,
        look: true,
    });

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
                for news in [ONCE, TWICE, News::Update] {
                    let parts = words(&layout, news, &theme);
                    assert!(!parts.is_empty(), "{width}×{height}");
                    check(&parts, layout.plate.size, &theme);
                }
                let act = layout.act + layout.plate.origin;
                assert!(act.size.height >= px(48.), "{width}×{height} {act:?}");
                assert_eq!(layout.zone(act.center()), Some(Zone::Act));
                let text = layout.text + layout.plate.origin;
                assert_eq!(layout.zone(text.center()), Some(Zone::Close));
                assert_eq!(layout.zone(dock.origin), None);
            }
        }
    }

    #[test]
    fn plate_tells_the_news() {
        let layout = Layout::fit(Bounds::new(Point::default(), size(px(1920.), px(240.))));
        let written = |news| {
            let parts = words(&layout, news, &Theme::default());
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
        assert_eq!(
            written(News::Update),
            ["更新があります", "入れる間だけ、ドックが閉じます"]
        );
    }
}
