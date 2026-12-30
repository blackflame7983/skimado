//! 見るだけのウィジェットの中身を作る、文字と塗りつぶし。
//!
//! 描く前の値なので、はみ出しや重なりを、画面を出さずに確かめられる。

use gpui::{
    Bounds, Div, FontWeight, ParentElement as _, Pixels, Point, Rgba, Size, Styled as _, div,
    point, prelude::FluentBuilder as _, px, size,
};

use super::items;
use crate::{
    config::{Grid, Kind},
    theme::Theme,
};

/// 文字の大きさの下限。
pub const MIN_TEXT: Pixels = px(12.);
/// 中身の代わりに書く知らせの、文字の大きさの上限。
pub const MAX_NOTE: Pixels = px(20.);
/// 指で押せる一辺の下限。
pub const MIN_BUTTON: Pixels = px(Grid::MIN_CELL as f32);
/// タイルの中の、絵、文字、ボタンのまとまりの間。ボタンどうしの間より広くする。
pub const GROUP_GAP: Pixels = px(16.);
/// 中身がこれより低ければ、行を上下の中央にそろえる。高ければ、上から並べる。
pub const LOW: Pixels = px(260.);

#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    /// タイルの左上から数えた場所。
    pub bounds: Bounds<Pixels>,
    pub shape: Shape,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    /// 両端を丸めた棒か、丸。
    Fill(Rgba),
    /// 角を丸めた板。行の地に敷く。中に文字を置ける。
    Plate { color: Rgba, radius: Pixels },
    /// 1行の文字。上下の中央に書く。
    Text {
        text: String,
        size: Pixels,
        color: Rgba,
        weight: FontWeight,
        align: Align,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

impl Part {
    pub fn fill(bounds: Bounds<Pixels>, color: Rgba) -> Self {
        Self {
            bounds,
            shape: Shape::Fill(color),
        }
    }

    /// `text` を含む文を書くか。
    pub fn says(&self, text: &str) -> bool {
        matches!(&self.shape, Shape::Text { text: own, .. } if own.contains(text))
    }

    /// ふつうの太さの文字。
    pub fn text(
        bounds: Bounds<Pixels>,
        align: Align,
        text: impl Into<String>,
        size: Pixels,
        color: Rgba,
    ) -> Self {
        Self {
            bounds,
            shape: Shape::Text {
                text: text.into(),
                size,
                color,
                weight: FontWeight::NORMAL,
                align,
            },
        }
    }

    /// 行の地に敷く、角を丸めた板。
    pub fn plate(bounds: Bounds<Pixels>, color: Rgba, radius: Pixels) -> Self {
        Self {
            bounds,
            shape: Shape::Plate { color, radius },
        }
    }

    /// 文字の太さを変える。
    pub fn weight(mut self, new: FontWeight) -> Self {
        if let Shape::Text { weight, .. } = &mut self.shape {
            *weight = new;
        }
        self
    }

    pub fn draw(self) -> Div {
        let place = placed(self.bounds);
        match self.shape {
            Shape::Fill(color) => place.rounded_full().bg(color),
            Shape::Plate { color, radius } => place.rounded(radius).bg(color),
            Shape::Text {
                text,
                size,
                color,
                weight,
                align,
            } => place
                .map(|place| match align {
                    Align::Left => place.justify_start(),
                    Align::Center => place,
                    Align::Right => place.justify_end(),
                })
                .line_height(self.bounds.size.height)
                .whitespace_nowrap()
                .text_size(size)
                .text_color(color)
                .font_weight(weight)
                .child(text),
        }
    }
}

/// 毎秒変わる数字。`row` の中央に、1文字ずつ、決まった幅の所に書く。
///
/// フォントの数字は `1` だけが細い。続けて書くと、毎秒、全体が左右に動く。
pub fn ticking(
    row: Bounds<Pixels>,
    text: &str,
    font: Pixels,
    color: Rgba,
    theme: &Theme,
) -> Vec<Part> {
    let mut left = row.center().x - theme.face.width(text, font) / 2.;
    let cell = |letter: char| {
        let letter = String::from(letter);
        let width = theme.face.width(&letter, font);
        let bounds = Bounds::new(point(left, row.top()), size(width, row.size.height));
        left += width;
        Part::text(bounds, Align::Center, letter, font, color).weight(theme.strong)
    };
    text.chars().map(cell).collect()
}

/// 親の左上から数えた `bounds` に置き、中身を中央に寄せる。
pub fn placed(bounds: Bounds<Pixels>) -> Div {
    div()
        .absolute()
        .left(bounds.left())
        .top(bounds.top())
        .w(bounds.size.width)
        .h(bounds.size.height)
        .flex()
        .items_center()
        .justify_center()
}

/// 大きさが `tile` のタイルの、縁の余白を除いた所。
pub fn inner(tile: Size<Pixels>, theme: &Theme) -> Bounds<Pixels> {
    let side = tile.width.min(tile.height);
    let padding = match side > px(300.) {
        true => theme.wide_padding,
        false => theme.padding.min(side * 0.15),
    };
    Bounds::new(Point::default(), tile).inset(padding)
}

/// ボタンを置くタイルの `inner`。低いタイルや細いタイルでは、`MIN_BUTTON` を確保するために、余白を詰める。
pub fn inner_for_buttons(tile: Size<Pixels>, theme: &Theme) -> Bounds<Pixels> {
    let usual = inner(tile, theme).left();
    let padding = tile.map(|side| ((side - MIN_BUTTON) / 2.).clamp(Pixels::ZERO, usual));
    Bounds::new(
        point(padding.width, padding.height),
        tile - padding - padding,
    )
}

/// 中身の代わりに書く、1行の知らせ。`lines` は同じことの書き方で、入るもののうち、最初のものを使う。
///
/// どれも入らなければ、最後のものを省略記号で切る。
pub fn note(lines: &[&str], inner: Bounds<Pixels>, theme: &Theme) -> Vec<Part> {
    note_in(lines, inner, inner.size.height, theme)
}

/// `inner` に書く知らせ。文字の大きさは、`tall` の高さのタイルに合わせる。
fn note_in(lines: &[&str], inner: Bounds<Pixels>, tall: Pixels, theme: &Theme) -> Vec<Part> {
    let fits = |line: &&&str| theme.face.width(line, MIN_TEXT) <= inner.size.width;
    let Some(line) = lines.iter().find(fits).or(lines.last()) else {
        return Vec::new();
    };
    let area = inner.size;
    let fit = area.width / theme.face.width(line, px(1.));
    let text = (tall * 0.26).clamp(MIN_TEXT, MAX_NOTE).min(px(fit));
    let text = text.max(MIN_TEXT);
    let height = text * 1.3;
    if height > area.height {
        return Vec::new();
    }
    let row = Bounds::new(
        point(inner.left(), inner.center().y - height / 2.),
        size(area.width, height),
    );
    let line = theme.face.clip(line, text, area.width);
    vec![Part::text(row, Align::Center, line, text, theme.muted)]
}

/// 利用者の支度がまだのタイルに書く、`kind` の名前と、支度の仕方。`lines` は、`note` と同じ。
///
/// 中身のないタイルが並ぶと、どれが何かわからない。名前が入らなければ、支度の仕方だけを書く。
pub fn setup(kind: Kind, lines: &[&str], inner: Bounds<Pixels>, theme: &Theme) -> Vec<Part> {
    let name = items::about(kind).name;
    let height = (inner.size.height * 0.2).clamp(px(18.), px(30.));
    let font = height / 1.4;
    let gap = height * 0.2;
    let mut below = inner;
    below.size.height = (inner.size.height * 0.26).clamp(MIN_TEXT, MAX_NOTE) * 1.4;
    let used = height + gap + below.size.height;
    if used > inner.size.height || theme.face.width(name, font) > inner.size.width {
        return note(lines, inner, theme);
    }
    let top = inner.center().y - used / 2.;
    below.origin.y = top + height + gap;
    let mut parts = note_in(lines, below, inner.size.height, theme);
    let row = Bounds::new(point(inner.left(), top), size(inner.size.width, height));
    let title = Part::text(row, Align::Center, name, font, theme.text).weight(theme.strong);
    parts.insert(0, title);
    parts
}

#[cfg(test)]
pub mod tests {
    use std::iter;

    use super::*;
    use crate::{
        face::{Face, tests::wide},
        text::{self, Language},
    };

    /// ドックとダッシュボードに置ける、いろいろな大きさ。
    pub fn tiles() -> impl Iterator<Item = Size<Pixels>> {
        let sides = || (64..1300).step_by(13).map(|side| px(side as f32));
        sides().flat_map(move |width| sides().map(move |height| size(width, height)))
    }

    /// ふつうの書体と、数字とかなの広い書体。言語ごとに出し、受け取っている間は、文もその言語になる。
    pub fn themes() -> impl Iterator<Item = Theme> {
        let of = |language| {
            text::speak(language);
            [Face::default(), wide()].map(|face| Theme {
                face,
                ..Theme::default()
            })
        };
        let restored = iter::once_with(|| {
            text::speak(Language::Japanese);
            None
        });
        let themes = Language::ALL.into_iter().flat_map(of).map(Some);
        themes.chain(restored).flatten()
    }

    /// タイルからはみ出すものと、重なるものと、読めないほど小さい文字がないことを確かめる。
    pub fn check(parts: &[Part], tile: Size<Pixels>, theme: &Theme) {
        const SLACK: Pixels = px(0.01);
        let contains = |outer: &Bounds<Pixels>, inner: &Bounds<Pixels>| {
            let outer = outer.dilate(SLACK);
            outer.contains(&inner.origin) && outer.contains(&inner.bottom_right())
        };
        let whole = Bounds::new(point(px(0.), px(0.)), tile);
        // 上から順に見れば、下の端より下で始まるものとは、もう重ならない。
        let mut parts: Vec<_> = parts.iter().collect();
        parts.sort_by(|a, b| a.bounds.top().partial_cmp(&b.bounds.top()).unwrap());
        for (index, part) in parts.iter().enumerate() {
            assert!(contains(&whole, &part.bounds), "{tile:?} {part:?}");
            if let Shape::Text {
                text, size: font, ..
            } = &part.shape
            {
                assert!(*font >= MIN_TEXT, "{tile:?} {part:?}");
                let needed = size(theme.face.width(text, *font), *font * 0.9);
                let given = part.bounds.size + size(SLACK, SLACK);
                assert!(
                    needed.width <= given.width && needed.height <= given.height,
                    "{tile:?} {part:?}"
                );
            }
            let below = parts[index + 1..].iter();
            for other in below.take_while(|other| other.bounds.top() < part.bounds.bottom()) {
                let (a, b) = (&part.bounds, &other.bounds);
                if !a.inset(SLACK).intersects(&b.inset(SLACK)) {
                    continue;
                }
                // 重なってよいのは、棒の地と棒、日付のマスと今日の丸のように、一方がもう一方に
                // 収まるものだけ。
                let both_text = matches!(
                    (&part.shape, &other.shape),
                    (Shape::Text { .. }, Shape::Text { .. })
                );
                let nested = contains(a, b) || contains(b, a);
                assert!(nested && !both_text, "{tile:?} {part:?} {other:?}");
            }
        }
    }

    /// `parts` の文字を、並べた順に返す。
    pub fn texts(parts: &[Part]) -> Vec<&str> {
        parts
            .iter()
            .filter_map(|part| match &part.shape {
                Shape::Text { text, .. } => Some(text.as_str()),
                Shape::Fill(_) | Shape::Plate { .. } => None,
            })
            .collect()
    }

    /// 重なりは、どの順に並べても、縦に少しだけでも見つかる。
    #[test]
    fn overlap_is_found_in_any_order() {
        let at = |x: f32, y: f32| Part {
            bounds: Bounds::new(point(px(x), px(y)), size(px(20.), px(20.))),
            shape: Shape::Fill(Theme::default().text),
        };
        let tile = size(px(100.), px(100.));
        let is_fine = |parts: [Part; 3]| {
            std::panic::catch_unwind(|| check(&parts, tile, &Theme::default())).is_ok()
        };
        assert!(is_fine([at(0., 40.), at(0., 0.), at(0., 20.)]));
        assert!(!is_fine([at(0., 40.), at(0., 0.), at(5., 21.)]));
        assert!(!is_fine([at(5., 19.), at(50., 0.), at(0., 0.)]));
    }

    #[test]
    fn setup_is_written_inside_any_tile() {
        let lines = ["設定の「追加機能」でオンにすると出ます", "オフです"];
        for theme in themes() {
            for tile in tiles() {
                let area = inner(tile, &theme);
                for kind in items::ADDABLE {
                    check(&setup(kind, &lines, area, &theme), tile, &theme);
                }
            }
            let tile = size(px(780.), px(208.));
            let parts = setup(Kind::Agents, &lines, inner(tile, &theme), &theme);
            assert_eq!(texts(&parts), [text::kind::agents(), lines[0]]);
        }
    }
}
