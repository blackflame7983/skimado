//! グリッドの中の場所。置けるかどうかと、空いている所を決める。

use std::cmp::Reverse;

use super::{Grid, Page};

/// タイルが使うマス。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    /// 左端の列。1 から数える。
    pub column: u8,
    /// 上端の行。1 から数える。
    pub row: u8,
    /// 使う列の数。1 以上。
    pub width: u8,
    /// 使う行の数。1 以上。
    pub height: u8,
}

impl Place {
    pub fn overlaps(self, other: Self) -> bool {
        self.column < other.column + other.width
            && other.column < self.column + self.width
            && self.row < other.row + other.height
            && other.row < self.row + self.height
    }

    pub fn is_within(self, grid: Grid) -> bool {
        let fits = |start: u8, length: u8, side: u8| {
            start > 0 && length > 0 && u16::from(start) + u16::from(length) - 1 <= side.into()
        };
        fits(self.column, self.width, grid.columns) && fits(self.row, self.height, grid.rows)
    }
}

/// タイルを、ある場所に置いたときに起きること。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Landing {
    Free,
    /// この番号のタイルと、場所を入れ替える。大きさは同じ。
    Swap(usize),
    Blocked,
}

/// グリッドの、縦の並びか、横の並び。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Line {
    Column,
    Row,
}

impl Grid {
    /// `line` の数。
    pub fn count(self, line: Line) -> u8 {
        match line {
            Line::Column => self.columns,
            Line::Row => self.rows,
        }
    }

    /// `line` の数だけを `count` に変えたもの。
    pub fn with(self, line: Line, count: u8) -> Self {
        match line {
            Line::Column => Self {
                columns: count,
                ..self
            },
            Line::Row => Self {
                rows: count,
                ..self
            },
        }
    }
}

impl Page {
    /// どのタイルも使っていない `line` を1つ取り除くと、動くタイルの番号と、動いたあとの場所。
    ///
    /// いくつかあれば、いちばん後ろを取り除く。1つもなければ `None`。
    pub fn without(&self, line: Line) -> Option<Vec<(usize, Place)>> {
        let span = |place: Place| match line {
            Line::Column => (place.column, place.width),
            Line::Row => (place.row, place.height),
        };
        let is_empty = |&number: &u8| {
            let mut spans = self.tiles.iter().map(|tile| span(tile.place));
            spans.all(|(start, length)| number < start || number >= start + length)
        };
        let removed = (1..=self.grid.count(line)).rev().find(is_empty)?;
        let tiles = self.tiles.iter().enumerate();
        let after = tiles.filter(|(_, tile)| span(tile.place).0 > removed);
        let moved = after.map(|(index, tile)| {
            let mut place = tile.place;
            match line {
                Line::Column => place.column -= 1,
                Line::Row => place.row -= 1,
            }
            (index, place)
        });
        Some(moved.collect())
    }

    /// `tile` 番目のタイルを `place` に置くと、どうなるか。
    pub fn landing(&self, tile: usize, place: Place) -> Landing {
        let same = |other: &super::Tile| other.place == place;
        match self.tiles.iter().position(same) {
            Some(other) if other != tile => Landing::Swap(other),
            _ if self.is_free(place, Some(tile)) => Landing::Free,
            _ => Landing::Blocked,
        }
    }

    /// `place` に置けるか。`except` 番目のタイルは、ないものとする。
    pub fn is_free(&self, place: Place, except: Option<usize>) -> bool {
        let others = self.tiles.iter().enumerate();
        place.is_within(self.grid)
            && others
                .filter(|&(index, _)| Some(index) != except)
                .all(|(_, tile)| !tile.place.overlaps(place))
    }

    /// `tile` 番目のタイルの左上を `corner` の列と行へ動かした場所。はみ出す分は、内側へ戻す。
    pub fn moved(&self, tile: usize, corner: [i32; 2]) -> Place {
        let place = self.tiles[tile].place;
        let within = |start: i32, length: u8, side: u8| {
            // タイルは、必ずグリッドに収まっている。
            start.clamp(1, (side - length + 1).into()) as u8
        };
        Place {
            column: within(corner[0], place.width, self.grid.columns),
            row: within(corner[1], place.height, self.grid.rows),
            ..place
        }
    }

    /// `tile` 番目のタイルの大きさを、`size` の幅と高さに、できるだけ近づけた場所。
    pub fn resized(&self, tile: usize, size: [i32; 2]) -> Place {
        let place = self.tiles[tile].place;
        let far = |width: u8, height: u8| {
            let [x, y] = [size[0] - i32::from(width), size[1] - i32::from(height)];
            x * x + y * y
        };
        sizes(self.grid.columns, self.grid.rows)
            .map(|(width, height)| Place {
                width,
                height,
                ..place
            })
            .filter(|&place| self.is_free(place, Some(tile)))
            .min_by_key(|place| far(place.width, place.height))
            .unwrap_or(place)
    }

    /// 空いているマス `from` を角にして、`to` のマスのほうへ広げた場所。どちらも、列と行。
    ///
    /// タイルに当たれば、空いている中で、`to` にいちばん近づく大きさにする。
    pub fn spread(&self, from: [u8; 2], to: [u8; 2]) -> Place {
        let [width, height] = [0, 1].map(|side| from[side].abs_diff(to[side]) + 1);
        let start = |side: usize, length: u8| match to[side] < from[side] {
            true => from[side] + 1 - length,
            false => from[side],
        };
        let at = |(width, height)| Place {
            column: start(0, width),
            row: start(1, height),
            width,
            height,
        };
        let far = |place: &Place| {
            let [x, y] = [width - place.width, height - place.height].map(i32::from);
            x * x + y * y
        };
        sizes(width, height)
            .map(at)
            .filter(|&place| self.is_free(place, None))
            .min_by_key(far)
            .unwrap_or(at((1, 1)))
    }

    /// 幅 `width`、高さ `height` のタイルを置ける場所。入らなければ、縮めて試す。
    ///
    /// いちばん広く取れる大きさで、上の行から探す。
    pub fn vacancy(&self, width: u8, height: u8) -> Option<Place> {
        self.search(width, height, |place| self.is_free(place, None))
    }

    /// 幅 `width`、高さ `height` のタイルを `count` 枚、重ねずに置ける場所。全部は入らなければ `None`。
    ///
    /// `over` の列と行のマスが空いていれば、1枚目はそのマスを含む所に置く。
    pub fn vacancies(
        &self,
        (width, height): (u8, u8),
        count: usize,
        over: Option<[u8; 2]>,
    ) -> Option<Vec<Place>> {
        let cell = over.map(|[column, row]| Place {
            column,
            row,
            width: 1,
            height: 1,
        });
        let cell = cell.filter(|&cell| self.is_free(cell, None));
        let find = |width, height| {
            let mut places: Vec<Place> = Vec::new();
            for index in 0..count {
                let cell = cell.filter(|_| index == 0);
                places.push(self.search(width, height, |place| {
                    self.is_free(place, None)
                        && places.iter().all(|other| !other.overlaps(place))
                        && cell.is_none_or(|cell| cell.overlaps(place))
                })?);
            }
            Some(places)
        };
        // 広く取ると入りきらなくても、1マスずつなら入ることがある。
        find(width, height).or_else(|| find(1, 1))
    }

    /// `fits` に合う場所を、広く取れる大きさから、上の行から探す。
    fn search(&self, width: u8, height: u8, fits: impl Fn(Place) -> bool) -> Option<Place> {
        let Grid { columns, rows } = self.grid;
        let mut sizes: Vec<_> = sizes(width.min(columns), height.min(rows)).collect();
        sizes.sort_by_key(|&(w, h)| {
            let [w, h, width, height] = [w, h, width, height].map(i32::from);
            // 同じ広さなら、元の形に近いものを選ぶ。
            (Reverse(w * h), (w * height - h * width).abs())
        });
        sizes.into_iter().find_map(|(width, height)| {
            let corners = (1..=rows).flat_map(|row| (1..=columns).map(move |column| (column, row)));
            corners
                .map(|(column, row)| Place {
                    column,
                    row,
                    width,
                    height,
                })
                .find(|&place| fits(place))
        })
    }
}

/// 幅が `width` まで、高さが `height` までの、すべての大きさ。
fn sizes(width: u8, height: u8) -> impl Iterator<Item = (u8, u8)> {
    (1..=width).flat_map(move |width| (1..=height).map(move |height| (width, height)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Tile, Widget};

    fn at([column, row, width, height]: [u8; 4]) -> Place {
        Place {
            column,
            row,
            width,
            height,
        }
    }

    fn page(columns: u8, rows: u8, tiles: &[[u8; 4]]) -> Page {
        let tile = |&place| Tile::new(at(place), Widget::Media { artwork: true });
        Page {
            id: String::new(),
            grid: Grid { columns, rows },
            tiles: tiles.iter().map(tile).collect(),
        }
    }

    /// 例のドックと同じ並び。6 列目と 7 列目だけが空いている。
    fn dock() -> Page {
        let tiles = [
            [1, 1, 1, 2],
            [2, 1, 1, 2],
            [3, 1, 1, 2],
            [4, 1, 1, 1],
            [4, 2, 1, 1],
            [5, 1, 1, 2],
            [8, 1, 5, 2],
        ];
        page(12, 2, &tiles)
    }

    #[test]
    fn tile_lands_only_where_nothing_else_is() {
        let page = dock();
        for (tile, place, expected) in [
            (0, [6, 1, 1, 2], Landing::Free),
            (0, [1, 1, 1, 2], Landing::Free),
            (3, [7, 2, 1, 1], Landing::Free),
            // 自分がいた所には、重なってよい。
            (6, [7, 1, 5, 2], Landing::Free),
            (6, [6, 1, 5, 2], Landing::Free),
            (6, [5, 1, 5, 2], Landing::Blocked),
            (6, [9, 1, 5, 2], Landing::Blocked),
            (0, [6, 2, 1, 2], Landing::Blocked),
            (0, [0, 1, 1, 2], Landing::Blocked),
            // 同じ大きさのタイルに、ぴったり重なる。
            (0, [3, 1, 1, 2], Landing::Swap(2)),
            (3, [4, 2, 1, 1], Landing::Swap(4)),
            // 重なるが、大きさが違う。
            (3, [3, 1, 1, 1], Landing::Blocked),
            (0, [4, 1, 1, 2], Landing::Blocked),
        ] {
            assert_eq!(page.landing(tile, at(place)), expected, "{tile} {place:?}");
        }
    }

    #[test]
    fn moved_tile_stays_inside_the_grid() {
        let page = dock();
        for (tile, corner, expected) in [
            (0, [6, 1], [6, 1, 1, 2]),
            (0, [-3, -9], [1, 1, 1, 2]),
            (0, [40, 9], [12, 1, 1, 2]),
            (6, [12, 2], [8, 1, 5, 2]),
            (3, [12, 2], [12, 2, 1, 1]),
        ] {
            assert_eq!(page.moved(tile, corner), at(expected), "{tile} {corner:?}");
        }
    }

    #[test]
    fn resized_tile_neither_leaves_the_grid_nor_covers_another() {
        let page = dock();
        for (tile, size, expected) in [
            (5, [3, 2], [5, 1, 3, 2]),
            // 8 列目には、ほかのタイルがある。
            (5, [9, 2], [5, 1, 3, 2]),
            (5, [2, 1], [5, 1, 2, 1]),
            (5, [0, -4], [5, 1, 1, 1]),
            (3, [4, 4], [4, 1, 1, 1]),
            (6, [9, 9], [8, 1, 5, 2]),
            (6, [2, 1], [8, 1, 2, 1]),
        ] {
            assert_eq!(page.resized(tile, size), at(expected), "{tile} {size:?}");
        }
        // 右下だけがふさがっていれば、近いほうへ縮める。
        let corner = super::tests::page(6, 6, &[[1, 1, 1, 1], [4, 3, 1, 1]]);
        assert_eq!(corner.resized(0, [5, 3]), at([1, 1, 5, 2]));
        assert_eq!(corner.resized(0, [4, 6]), at([1, 1, 3, 6]));
    }

    #[test]
    fn vacancy_is_the_first_place_of_the_largest_size_that_fits() {
        let empty = page(12, 6, &[]);
        assert_eq!(empty.vacancy(4, 3), Some(at([1, 1, 4, 3])));
        let dock = dock();
        for (size, expected) in [
            ((1, 1), Some([6, 1, 1, 1])),
            ((2, 2), Some([6, 1, 2, 2])),
            ((4, 4), Some([6, 1, 2, 2])),
            ((4, 1), Some([6, 1, 2, 1])),
            ((1, 2), Some([6, 1, 1, 2])),
        ] {
            let found = dock.vacancy(size.0, size.1);
            assert_eq!(found, expected.map(at), "{size:?}");
        }
        assert_eq!(page(2, 1, &[[1, 1, 2, 1]]).vacancy(1, 1), None);
        // 広さが同じなら、元の形に近いほう。
        let hooked = page(4, 4, &[[2, 2, 3, 3]]);
        assert_eq!(hooked.vacancy(4, 2), Some(at([1, 1, 4, 1])));
        assert_eq!(hooked.vacancy(2, 4), Some(at([1, 1, 1, 4])));
    }

    #[test]
    fn tiles_added_together_start_at_the_cell_and_never_overlap() {
        let page = page(4, 2, &[[1, 1, 1, 2]]);
        let find = |size, count, over| page.vacancies(size, count, over);
        let places = |places: &[[u8; 4]]| Some(places.iter().copied().map(at).collect::<Vec<_>>());
        assert_eq!(find((1, 2), 1, None), places(&[[2, 1, 1, 2]]));
        // 下の行のマスを指しても、そのマスを含む所に広く置く。
        assert_eq!(find((1, 2), 1, Some([3, 2])), places(&[[3, 1, 1, 2]]));
        assert_eq!(
            find((1, 2), 2, Some([3, 2])),
            places(&[[3, 1, 1, 2], [2, 1, 1, 2]])
        );
        // ふさがったマスなら、ほかの空いている所。
        assert_eq!(find((1, 2), 1, Some([1, 1])), places(&[[2, 1, 1, 2]]));
        // 4枚は、1マスずつなら入る。
        assert_eq!(
            find((1, 2), 4, Some([4, 2])),
            places(&[[4, 2, 1, 1], [2, 1, 1, 1], [3, 1, 1, 1], [4, 1, 1, 1]])
        );
        assert_eq!(find((1, 2), 7, None), None);
    }

    #[test]
    fn every_vacancy_can_be_used() {
        let mut page = page(24, 24, &[[3, 2, 9, 4], [14, 1, 2, 20], [1, 9, 11, 3]]);
        let mut count = 0;
        while let Some(place) = page.vacancy(5, 3) {
            assert!(page.is_free(place, None), "{place:?}");
            page.tiles
                .push(Tile::new(place, Widget::Media { artwork: true }));
            count += 1;
        }
        let used: u32 = page
            .tiles
            .iter()
            .map(|tile| u32::from(tile.place.width) * u32::from(tile.place.height))
            .sum();
        assert_eq!(used, 24 * 24, "{count} 枚で、すき間なく埋まる");
    }

    #[test]
    fn last_empty_line_is_removed_and_the_rest_is_packed() {
        // 6 列目と 7 列目が空いている。
        let page = dock();
        let moved = page.without(Line::Column).unwrap();
        assert!(!moved.is_empty());
        for (index, tile) in page.tiles.iter().enumerate() {
            let found = moved.iter().find(|(moved, _)| *moved == index);
            let expected = (tile.place.column > 7).then_some((
                index,
                Place {
                    column: tile.place.column - 1,
                    ..tile.place
                },
            ));
            assert_eq!(found.copied(), expected);
        }
        assert_eq!(page.without(Line::Row), None, "どの行にもタイルがある");
        // 端が空いていれば、何も動かさない。
        let ending = self::page(3, 2, &[[2, 1, 1, 1]]);
        assert_eq!(ending.without(Line::Column), Some(Vec::new()));
        assert_eq!(ending.without(Line::Row), Some(Vec::new()));
        // またいでいるタイルの中の列は、空いていない。
        assert_eq!(
            self::page(3, 1, &[[1, 1, 3, 1]]).without(Line::Column),
            None
        );
    }

    #[test]
    fn blank_area_grows_toward_the_pointer_and_stops_at_tiles() {
        // 3 列目の下の段だけに、タイルがある。
        let page = page(5, 3, &[[3, 2, 1, 1]]);
        for (from, to, expected) in [
            ([1, 1], [1, 1], [1, 1, 1, 1]),
            ([1, 1], [5, 1], [1, 1, 5, 1]),
            ([2, 3], [1, 1], [1, 1, 2, 3]),
            ([5, 3], [4, 1], [4, 1, 2, 3]),
            // 3 列目に当たる手前で止まる。
            ([1, 2], [4, 2], [1, 2, 2, 1]),
            ([5, 2], [1, 2], [4, 2, 2, 1]),
        ] {
            assert_eq!(page.spread(from, to), at(expected), "{from:?} {to:?}");
        }
    }
}
