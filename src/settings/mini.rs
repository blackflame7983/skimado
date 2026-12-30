//! ページの並びの見本。実物を、そのままの比で縮める。

use gpui::{Bounds, Pixels, Point, Size, px};

use super::drag::Held;
use crate::{
    config::{Page, Place},
    ui::tile,
};

/// 大きさを変えるつまみに触れられる範囲が、タイルの角から内側と外側に広がる長さ。
const INSIDE: Pixels = px(20.);
const OUTSIDE: Pixels = px(8.);

/// 1ページの見本。
#[derive(Clone, Copy)]
pub struct Mini<'a> {
    page: &'a Page,
    /// 実物の大きさと、タイルの間。
    actual: Size<Pixels>,
    gap: Pixels,
    /// 実物に掛ける倍率。
    pub scale: f32,
}

impl<'a> Mini<'a> {
    /// `space` に収まる、最も大きな見本。
    pub fn fit(page: &'a Page, actual: Size<Pixels>, gap: Pixels, space: Size<Pixels>) -> Self {
        Self {
            page,
            actual,
            gap,
            scale: (space.width / actual.width).min(space.height / actual.height),
        }
    }

    pub fn size(&self) -> Size<Pixels> {
        self.actual.map(|side| side * self.scale)
    }

    /// 見本の左上から数えた、`place` の位置。
    pub fn bounds(&self, place: Place) -> Bounds<Pixels> {
        tile::bounds(place, self.page.grid, self.actual, self.gap).map(|side| side * self.scale)
    }

    /// 1マス隣までの長さ。
    fn pitch(&self) -> Point<Pixels> {
        let start = |number| {
            let cell = Place {
                column: number,
                row: number,
                width: 1,
                height: 1,
            };
            self.bounds(cell).origin
        };
        start(2) - start(1)
    }

    /// `position` にいちばん近いマスの、列と行。
    pub fn cell(&self, position: Point<Pixels>) -> [u8; 2] {
        let nearest = |count: u8, away: &dyn Fn(Bounds<Pixels>) -> Pixels| {
            let away = |number: u8| {
                let cell = Place {
                    column: number.min(self.page.grid.columns),
                    row: number.min(self.page.grid.rows),
                    width: 1,
                    height: 1,
                };
                f32::from(away(self.bounds(cell))).abs()
            };
            let numbers = 1..=count;
            numbers
                .min_by(|&a, &b| away(a).total_cmp(&away(b)))
                .unwrap_or(1)
        };
        [
            nearest(self.page.grid.columns, &|cell| cell.center().x - position.x),
            nearest(self.page.grid.rows, &|cell| cell.center().y - position.y),
        ]
    }

    /// `position` にあるもの。`selected` は、つまみを出しているタイル。
    pub fn at(&self, position: Point<Pixels>, selected: Option<usize>) -> Option<Held> {
        // つまみは、隣のタイルにも少し重なる。
        if let Some(tile) = selected.filter(|&tile| self.corner(tile).contains(&position)) {
            return Some(Held::Corner(tile));
        }
        let position = position.map(|side| side / self.scale);
        tile::at(position, self.page, self.actual, self.gap).map(Held::Tile)
    }

    /// `position` のマスが空いていれば、そこからタイルの場所を決め始める。
    pub fn blank(&self, position: Point<Pixels>, is_fresh: bool) -> Option<Held> {
        let [column, row] = self.cell(position);
        let cell = Place {
            column,
            row,
            width: 1,
            height: 1,
        };
        let is_free = self.page.is_free(cell, None);
        is_free.then_some(Held::Blank {
            at: position,
            is_fresh,
        })
    }

    /// `tile` 番目のタイルのつまみに、触れられる範囲。小さなタイルでも、半分は動かすために残す。
    fn corner(&self, tile: usize) -> Bounds<Pixels> {
        let bounds = self.bounds(self.page.tiles[tile].place);
        let end = bounds.bottom_right();
        let inside = bounds.size.map(|side| INSIDE.min(side / 2.));
        Bounds::from_corners(
            Point::new(end.x - inside.width, end.y - inside.height),
            end.map(|side| side + OUTSIDE),
        )
    }

    /// `held` を `travel` だけ引いたときに、タイルを置く場所。タイルも空いている所も持っていなければ `None`。
    pub fn target(&self, held: Held, travel: Point<Pixels>) -> Option<Place> {
        let pitch = self.pitch();
        let [x, y] = [travel.x / pitch.x, travel.y / pitch.y].map(|cells| cells.round() as i32);
        let from = |start: [u8; 2]| [i32::from(start[0]) + x, i32::from(start[1]) + y];
        match held {
            Held::Tile(tile) => {
                let place = self.page.tiles[tile].place;
                Some(self.page.moved(tile, from([place.column, place.row])))
            }
            Held::Corner(tile) => {
                let place = self.page.tiles[tile].place;
                Some(self.page.resized(tile, from([place.width, place.height])))
            }
            Held::Blank { at, .. } => Some(self.page.spread(self.cell(at), self.cell(at + travel))),
            Held::Row { .. } | Held::Picture | Held::Tab(_) => None,
        }
    }
}

/// 見本のタイルの、中身の大きさ。
#[derive(Debug, PartialEq)]
pub struct Face {
    /// 絵の一辺。
    pub picture: Pixels,
    /// 名前を出す行の数。
    pub lines: usize,
}

impl Face {
    pub const TEXT: Pixels = px(11.);
    pub const LINE: Pixels = px(14.);
    /// 絵と名前の間。
    pub const GAP: Pixels = px(3.);

    /// 大きさが `tile` のタイルに合わせる。
    pub fn fit(tile: Size<Pixels>, has_picture: bool) -> Self {
        // 細いタイルでは、名前を読めない。
        let lines = match tile.width < px(40.) && has_picture {
            true => 0,
            false => {
                let share = if has_picture { 0.45 } else { 0.9 };
                ((tile.height * share / Self::LINE) as usize).clamp(usize::from(!has_picture), 2)
            }
        };
        let rest = match lines {
            0 => tile.height,
            lines => tile.height - Self::LINE * lines - Self::GAP,
        };
        Self {
            picture: (tile.width * 0.55).min(rest * 0.75).min(px(44.)).floor(),
            lines,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use gpui::{point, size};

    use super::*;
    use crate::{
        advice,
        config::{self, Board, Config},
        surface::{Monitor, MonitorId, PhysRect, Topology},
        ui::tile::tests::page,
    };

    fn config(dock: &str) -> Config {
        let text = format!(
            "version = 1\n[dock]\nthickness = 240\n{dock}\n\
             [[pages]]\nid = \"main\"\ngrid = {{ columns = 2, rows = 2 }}"
        );
        config::parse(&text, Path::new("")).unwrap()
    }

    fn topology(width: i32, height: i32, dpi: u32) -> Topology {
        Topology {
            monitors: vec![Monitor {
                id: MonitorId(1),
                name: None,
                rect: PhysRect {
                    left: 0,
                    top: 0,
                    right: width,
                    bottom: height,
                },
                dpi,
                primary: false,
                touch: true,
                is_hdr: false,
            }],
            had_touch: true,
        }
    }

    #[test]
    fn mini_has_the_shape_of_the_real_dock_and_dashboard() {
        let sizes = |dock: &str, topology: Option<&Topology>| {
            let config = config(dock);
            [Board::Dock, Board::Dashboard].map(|board| {
                let size = advice::actual(&config, topology, board);
                (size.width.as_f32(), size.height.as_f32())
            })
        };
        // モニターがわからない。
        assert_eq!(sizes("", None), [(1920., 240.), (1920., 960.)]);
        let left = "edge = \"left\"";
        assert_eq!(sizes(left, None), [(240., 1200.), (1680., 1200.)]);
        let scaled = topology(3840, 2160, 192);
        assert_eq!(sizes("", Some(&scaled)), [(1920., 240.), (1920., 840.)]);
        // 小さなモニターでは、ドックは半分まで。
        let small = topology(640, 400, 96);
        assert_eq!(sizes("", Some(&small)), [(640., 200.), (640., 200.)]);
    }

    /// 1920×240 の、半分の大きさの見本。1マスは約 73×49 px。
    fn half(page: &Page) -> Mini<'_> {
        let actual = size(px(1920.), px(240.));
        let mini = Mini::fit(page, actual, px(12.), size(px(960.), px(900.)));
        assert_eq!(mini.scale, 0.5);
        mini
    }

    #[test]
    fn every_position_belongs_to_the_nearest_cell() {
        let page = page(12, 2, &[]);
        let mini = half(&page);
        let cell = |column, row| Place {
            column,
            row,
            width: 1,
            height: 1,
        };
        for (column, row) in [(1, 1), (7, 2), (12, 2)] {
            let bounds = mini.bounds(cell(column, row));
            assert_eq!(mini.cell(bounds.origin), [column, row]);
            assert_eq!(mini.cell(bounds.center()), [column, row]);
        }
        // すき間と、見本の縁。
        let end = mini.bounds(cell(3, 1)).bottom_right();
        assert_eq!(mini.cell(end + point(px(1.), px(1.))), [3, 1]);
        assert_eq!(mini.cell(point(px(0.), px(0.))), [1, 1]);
        assert_eq!(mini.cell(point(px(960.), px(120.))), [12, 2]);
    }

    #[test]
    fn mini_fits_both_ways() {
        let page = page(2, 12, &[]);
        let mini = Mini::fit(
            &page,
            size(px(240.), px(1200.)),
            px(12.),
            size(px(850.), px(600.)),
        );
        assert_eq!(mini.size(), size(px(120.), px(600.)));
    }

    #[test]
    fn finger_takes_the_corner_before_the_tile_beside_it() {
        let page = page(12, 2, &[[1, 1, 1, 1], [2, 1, 1, 2]]);
        let mini = half(&page);
        let end = mini.bounds(page.tiles[0].place).bottom_right();
        let at = |x: f32, y: f32, selected| mini.at(end + point(px(x), px(y)), selected);
        assert_eq!(at(-2., -2., None), Some(Held::Tile(0)));
        assert_eq!(at(-2., -2., Some(0)), Some(Held::Corner(0)));
        // 隣のタイルに、少し重なっている。
        assert_eq!(at(7., -2., Some(0)), Some(Held::Corner(0)));
        assert_eq!(at(12., -2., Some(0)), Some(Held::Tile(1)));
        assert_eq!(at(-30., -2., Some(0)), Some(Held::Tile(0)));
        assert_eq!(at(-30., 30., Some(0)), None, "空いているマス");
    }

    #[test]
    fn half_of_even_the_smallest_tile_is_left_for_moving() {
        let page = page(24, 24, &[[1, 1, 1, 1]]);
        let actual = size(px(1920.), px(960.));
        let mini = Mini::fit(&page, actual, px(12.), size(px(500.), px(250.)));
        let start = mini.bounds(page.tiles[0].place);
        let inside = start.origin + point(px(1.), px(1.));
        assert_eq!(mini.at(inside, Some(0)), Some(Held::Tile(0)));
        let end = start.bottom_right() - point(px(1.), px(1.));
        assert_eq!(mini.at(end, Some(0)), Some(Held::Corner(0)));
    }

    #[test]
    fn dragged_tile_lands_on_the_nearest_cell() {
        let page = page(12, 2, &[[3, 1, 2, 1], [6, 1, 1, 1]]);
        let mini = half(&page);
        let pitch = mini.pitch();
        let target = |held, columns: f32, rows: f32| {
            let travel = point(pitch.x * columns, pitch.y * rows);
            let place = mini.target(held, travel).unwrap();
            [place.column, place.row, place.width, place.height]
        };
        let (tile, corner) = (Held::Tile(0), Held::Corner(0));
        assert_eq!(target(tile, 0.4, -0.4), [3, 1, 2, 1]);
        assert_eq!(target(tile, 0.6, 0.6), [4, 2, 2, 1]);
        // グリッドの外には、はみ出さない。
        assert_eq!(target(tile, -9., 5.), [1, 2, 2, 1]);
        assert_eq!(target(corner, 0.6, 1.), [3, 1, 3, 2]);
        // 隣のタイルの手前で止まる。
        assert_eq!(target(corner, 4., 0.), [3, 1, 3, 1]);
        assert_eq!(target(corner, -9., -9.), [3, 1, 1, 1]);
    }

    #[test]
    fn picture_and_name_stay_inside_the_tile() {
        for width in (20..400).step_by(7) {
            for height in (20..400).step_by(7) {
                let tile = size(px(width as f32), px(height as f32));
                let Face { picture, lines } = Face::fit(tile, true);
                let used = picture + Face::LINE * lines + Face::GAP;
                assert!(used <= tile.height && picture < tile.width, "{tile:?}");
                assert!(picture >= px(8.), "{tile:?}: {picture}");
                // 絵がなければ、必ず名前を出す。
                assert!(Face::fit(tile, false).lines > 0);
            }
        }
        let lines = |width, height| Face::fit(size(px(width), px(height)), true).lines;
        assert_eq!(
            [lines(64., 92.), lines(52., 52.), lines(30., 90.)],
            [2, 1, 0]
        );
    }
}
