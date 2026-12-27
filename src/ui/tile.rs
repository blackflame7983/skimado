//! タイルの位置と、中身の大きさ。

use gpui::{
    AnyElement, Bounds, IntoElement as _, ParentElement, Pixels, Point, SharedString, Size, Styled,
    div, point, px, size,
};

use crate::config::{Grid, IconStyle, Page, Place};

pub const MARGIN: Pixels = px(Grid::MARGIN as f32);

/// 隣のマスまでの長さ。
fn step(grid: Grid, area: Size<Pixels>, gap: Pixels) -> Size<Pixels> {
    let side = |length: Pixels, count: u8| {
        let count = f32::from(count);
        // ダッシュボードのマスは、間隔だけで埋まるほど細かくもできる。
        ((length - MARGIN * 2. - gap * (count - 1.)) / count).max(Pixels::ZERO) + gap
    };
    size(side(area.width, grid.columns), side(area.height, grid.rows))
}

/// 大きさが `area` のドックかダッシュボードの中での位置。描画と、指が触れたタイルの判定の両方が使う。
///
/// `gap` は、タイルとタイルの間。
pub fn bounds(place: Place, grid: Grid, area: Size<Pixels>, gap: Pixels) -> Bounds<Pixels> {
    let step = step(grid, area, gap);
    let start = |step: Pixels, number: u8| MARGIN + step * (f32::from(number) - 1.);
    let length = |step: Pixels, count: u8| step * f32::from(count) - gap;
    Bounds::new(
        point(
            start(step.width, place.column),
            start(step.height, place.row),
        ),
        size(
            length(step.width, place.width),
            length(step.height, place.height),
        ),
    )
}

/// `bounds` を物理ピクセルにそろえた、タイルの枠。間隔がどこも同じになるように、割り切れない分は、タイルの幅で
/// 吸収する。
///
/// GPUI は、位置と大きさを別々に丸める。そろえずに渡すと、間が 12 px と 13 px に分かれる。中身の並べ方は、
/// `bounds` で決める。1 px の違いで、同じ大きさのタイルの見せ方が変わらないようにする。
pub fn frame(
    place: Place,
    grid: Grid,
    area: Size<Pixels>,
    gap: Pixels,
    scale: f32,
) -> Bounds<Pixels> {
    let step = step(grid, area, gap);
    let snap = |length: Pixels| (length * scale).round();
    let side = |step: Pixels, number: u8, count: u8| {
        let start = |number: u8| snap(MARGIN + step * (f32::from(number) - 1.));
        // 隣のタイルが始まる所から、間隔だけ戻った所を、終わりにする。
        let length = start(number + count) - snap(gap) - start(number);
        (start(number) / scale, length.max(Pixels::ZERO) / scale)
    };
    let (left, width) = side(step.width, place.column, place.width);
    let (top, height) = side(step.height, place.row, place.height);
    Bounds::new(point(left, top), size(width, height))
}

/// `position` にあるタイルの、`page` の中での番号。
pub fn at(position: Point<Pixels>, page: &Page, area: Size<Pixels>, gap: Pixels) -> Option<usize> {
    page.tiles
        .iter()
        .position(|tile| bounds(tile.place, page.grid, area, gap).contains(&position))
}

/// タイルの中身の大きさ。
pub struct Contents {
    /// アイコンか、それを載せる台の一辺。
    pub icon: Pixels,
    pub text: Pixels,
    pub line: Pixels,
    /// アイコンとラベルの間。
    pub gap: Pixels,
}

impl Contents {
    /// `tile` の大きさのタイルに合わせる。
    pub fn fit(tile: Size<Pixels>) -> Self {
        let side = tile.width.min(tile.height);
        // 18px は、ドックのタイルでの上限。ダッシュボードの大きなタイルでは、絵とのつり合いをとる。
        let text = (side * 0.155).clamp(px(12.), (side * 0.08).clamp(px(18.), px(28.)));
        Self {
            icon: (tile.width * 0.55)
                .min(tile.height * 0.47)
                .min(px(160.))
                .floor(),
            text,
            line: (text * 1.35).ceil(),
            gap: (tile.height * 0.06).min(px(12.)),
        }
    }

    /// `style` で絵を描くときの大きさ。台は、上の絵が小さくなりすぎないように、少し広くする。
    pub fn styled(self, style: IconStyle) -> Self {
        let share = match style {
            IconStyle::Plain => 1.,
            IconStyle::Plate => 1.15,
        };
        Self {
            icon: self.icon * share,
            ..self
        }
    }
}

/// `tile` の中に、絵とラベルを縦に並べる。
pub fn fill<T: Styled + ParentElement>(
    tile: T,
    contents: &Contents,
    picture: Option<AnyElement>,
    label: &str,
) -> T {
    tile.px(px(6.))
        .flex_col()
        .gap(contents.gap)
        .text_size(contents.text)
        .children(picture)
        // 空のラベルの分を空けると、絵が中央に来ない。
        .children((!label.is_empty()).then(|| {
            div()
                .w_full()
                .h(contents.line)
                .line_height(contents.line)
                .text_center()
                .truncate()
                .child(SharedString::from(label))
        }))
}

/// Segoe Fluent Icons の文字を、一辺が `side` の絵として描く。
pub fn glyph(symbol: char, side: Pixels) -> AnyElement {
    div()
        .size(side)
        .flex()
        .items_center()
        .justify_center()
        .font_family("Segoe Fluent Icons")
        .text_size(side)
        .line_height(side)
        .child(symbol.to_string())
        .into_any_element()
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::config::{Action, Button, Icon, PageId, Tile, Widget};

    pub const DOCK: Size<Pixels> = size(px(1920.), px(240.));
    pub const GAP: Pixels = px(12.);

    /// タイルが `[列, 行, 幅, 高さ]` に並ぶページ。
    pub fn page(columns: u8, rows: u8, tiles: &[[u8; 4]]) -> Page {
        Page {
            id: String::new(),
            grid: Grid { columns, rows },
            tiles: tiles
                .iter()
                .map(|&[column, row, width, height]| {
                    let place = Place {
                        column,
                        row,
                        width,
                        height,
                    };
                    let button = Button {
                        label: String::new(),
                        icon: Icon::None,
                        action: Some(Action::Page(PageId::default())),
                    };
                    Tile::new(place, Widget::Button(button))
                })
                .collect(),
        }
    }

    /// 1920×240 のドックでは、1マスが約 146×98 px になる。
    #[test]
    fn finds_the_tile_under_the_position() {
        let page = page(12, 2, &[[1, 1, 1, 1], [2, 1, 1, 2], [11, 2, 2, 1]]);
        let at = |x, y| at(point(px(x), px(y)), &page, DOCK, GAP);
        for (x, y, tile) in [
            (16., 16., 0),
            (162., 113., 0),
            (175., 16., 1),
            (320., 223., 1),
            (1600., 126., 2),
            (1750., 170., 2),
            (1903., 223., 2),
        ] {
            assert_eq!(at(x, y), Some(tile), "({x}, {y})");
        }
        assert_eq!(at(15., 65.), None, "左の余白");
        assert_eq!(at(89., 15.), None, "上の余白");
        assert_eq!(at(163., 65.), None, "タイルの間");
        assert_eq!(at(89., 115.), None, "行の間");
        assert_eq!(at(960., 65.), None, "タイルがない列");
        assert_eq!(at(1750., 65.), None, "タイルがない行");
        assert_eq!(at(-5., -300.), None, "ドックの外");
    }

    #[test]
    fn finger_hits_the_tiles_where_the_gap_puts_them() {
        let page = page(12, 2, &[[1, 1, 1, 1], [2, 1, 1, 1]]);
        // 左上のマスの、右の端。
        for (gap, end) in [(4., 170.), (12., 162.), (24., 152.)] {
            let at = |x| at(point(px(x), px(65.)), &page, DOCK, px(gap));
            assert_eq!(at(end - 1.), Some(0), "{gap}");
            assert_eq!(at(end + gap / 2.), None, "{gap}");
            assert_eq!(at(end + gap + 1.), Some(1), "{gap}");
        }
    }

    #[test]
    fn last_cell_ends_at_the_margin_in_any_grid_and_dock() {
        for (columns, rows, dock, gap) in [
            (12, 2, DOCK, GAP),
            (6, 1, DOCK, px(4.)),
            (24, 3, size(px(1920.), px(260.)), px(24.)),
            (2, 12, size(px(200.), px(1200.)), GAP),
        ] {
            let page = page(
                columns,
                rows,
                &[[columns, rows, 1, 1], [1, 1, columns, rows]],
            );
            for tile in &page.tiles {
                let end = bounds(tile.place, page.grid, dock, gap).bottom_right();
                let expected = point(dock.width - MARGIN, dock.height - MARGIN);
                assert!((end - expected).magnitude() < 0.01, "{end:?}");
            }
        }
    }

    #[test]
    fn every_gap_is_the_same_number_of_pixels() {
        for scale in [1., 1.25, 1.5, 1.75, 2.] {
            for (count, gap) in [(7, 12.), (12, 12.), (12, 17.), (18, 5.), (24, 4.)] {
                let tiles: Vec<_> = (1..=count).map(|cell| [cell, cell, 1, 1]).collect();
                let page = page(count, count, &tiles);
                let area = size(px(1920. / scale), px(1200. / scale));
                // GPUI と同じく、位置と大きさを別々に丸めた、始まりと終わり。
                let edges = page.tiles.iter().map(|tile| {
                    let frame = frame(tile.place, page.grid, area, px(gap), scale);
                    let frame = frame.map(|side| (side * scale).round());
                    (frame.origin, frame.bottom_right())
                });
                let edges: Vec<_> = edges.collect();
                let expected = (px(gap) * scale).round();
                for pair in edges.windows(2) {
                    let between = pair[1].0 - pair[0].1;
                    assert_eq!(between, point(expected, expected), "{count} 列、{scale} 倍");
                }
            }
        }
    }

    /// 間隔だけで埋まるほど細かくても、逆さまの矩形にならない。
    #[test]
    fn grid_too_fine_for_the_area_never_gives_a_negative_size() {
        let page = page(24, 24, &[[1, 1, 1, 1], [24, 24, 1, 1], [1, 1, 24, 24]]);
        for side in [0., 1., 40., 300., 960.] {
            for tile in &page.tiles {
                let size = bounds(tile.place, page.grid, size(px(side), px(side)), GAP).size;
                assert!(size.width >= px(0.) && size.height >= px(0.), "{size:?}");
            }
        }
    }

    #[test]
    fn contents_follow_the_size_of_the_tile() {
        let sizes = |width, height| {
            let contents = Contents::fit(size(px(width), px(height)));
            (contents.icon.as_f32(), contents.text.as_f32().round())
        };
        assert_eq!(sizes(146., 208.), (80., 18.));
        assert_eq!(sizes(146., 98.), (46., 15.));
        // 12列6行のダッシュボードで、2×2 と 6×3 のタイル。
        assert_eq!(sizes(305., 301.), (141., 24.));
        assert_eq!(sizes(938., 458.), (160., 28.));
    }

    #[test]
    fn contents_stay_inside_the_smallest_tile() {
        for (width, height) in [(64., 64.), (64., 208.), (300., 64.)] {
            let contents = Contents::fit(size(px(width), px(height)));
            let contents = contents.styled(IconStyle::Plate);
            let used = contents.icon + contents.gap + contents.line;
            assert!(used < px(height), "{width}×{height} に {used}");
            assert!(contents.icon < px(width));
        }
    }
}
