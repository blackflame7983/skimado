//! タイルを、ちょうどよい大きさで、すき間なく並べる。
//!
//! 空いているマスを端から順に見て、そこに置くタイルと大きさを、いくつか試しながら進む。すべての並べ方は
//! 試せないので、途中までの点の高いものだけを残す。

use gpui::{Pixels, Size, px};

use super::sight::sight;
use crate::{
    config::{Action, Button, Grid, Place, Widget},
    theme::Theme,
    ui::tile,
};

/// 途中で残す並べ方の数。
const KEPT: usize = 60;
/// 1つのマスに、先頭から何枚目までのタイルを試すか。
const TRIED: usize = 5;
/// そのページで一番よく見える大きさと比べて、これより見えない大きさは、使わない。
const LEAST: f32 = 0.65;
/// 次のページへ移すタイルごとに、大事さに掛けて引く点。小さく詰め込むより、移すほうがよいことがある。
const MOVED: f32 = 0.5;
/// タイルの間のマスが、ページの全部だけ空いているときに引く点。タイル1枚が、およそ 1 点。
const HOLES: f32 = 3.;
/// 最後のタイルより後ろが空いているとき。まとまって空くので、タイルを無理に広げるより、見やすい。
const REST: f32 = 0.4;
/// 後ろが少しでも空いていれば引く点。1列か2列だけ空くなら、広げて埋めるほうがよい。
const UNEVEN: f32 = 0.15;
/// 前にあったタイルを、1枚追い越すごとに引く点。
const OVERTAKING: f32 = 0.04;
/// ボタンの集まりが、1つ増えるごとに引く点。
const SPLIT: f32 = 0.25;
/// 今の並びより、これだけよくなるときだけ、並べ直す。
const BETTER: f32 = 0.05;

/// 短い辺がこれより長ければ、広いページ。
const ROOMY: Pixels = px(400.);

/// タイルを並べるページ。
pub struct Sheet<'a> {
    pub grid: Grid,
    /// ドックか、ダッシュボードの大きさ。
    pub area: Size<Pixels>,
    /// タイルとタイルの間。
    pub gap: Pixels,
    pub theme: &'a Theme,
}

/// 並べた結果。
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// タイルごとの、ページと場所。ページは、今のページを 0 として、次に足すものを 1 から数える。
    pub places: Vec<(usize, Place)>,
}

impl Plan {
    /// 足すページの数。
    pub fn added(&self) -> usize {
        self.places.iter().map(|(page, _)| *page).max().unwrap_or(0)
    }
}

/// 途中までの並べ方。
#[derive(Clone)]
struct Draft {
    /// 行ごとの、埋まった列。
    rows: [u32; Grid::MAX as usize],
    placed: Vec<(usize, Place)>,
    /// まだ置いていないタイル。もとの順。
    left: Vec<usize>,
    score: f32,
    /// 最後に置いたのが、ボタンか。
    was_button: Option<bool>,
}

/// 1枚のタイルに使える大きさと、その点。
type Spans = Vec<([u8; 2], f32)>;

impl Sheet<'_> {
    /// `places` に置いた `tiles` の、並びとしての点。
    pub fn score(&self, tiles: &[&Widget], places: &[Place]) -> f32 {
        let room = self.room(tiles.iter().copied());
        let seen = tiles.iter().zip(places);
        let seen = seen.map(|(tile, place)| {
            weight(tile) * rate(self.quality(tile, *place, room), self.finest(tile, room))
        });
        let mut rows = [0; Grid::MAX as usize];
        places.iter().for_each(|place| fill(&mut rows, *place));
        let mut order: Vec<_> = (0..tiles.len()).collect();
        order.sort_by_key(|&tile| self.turn(places[tile]));
        let runs = order.chunk_by(|&a, &b| is_button(tiles[a]) == is_button(tiles[b]));
        let groups = runs.filter(|run| is_button(tiles[run[0]])).count();
        seen.sum::<f32>() - self.emptiness(&rows) - groups.saturating_sub(1) as f32 * SPLIT
    }

    /// `tiles` を並べ直す。入りきらないものは、次のページに置く。今の `places` のほうがよければ `None`。
    pub fn improve(&self, tiles: &[&Widget], places: &[Place]) -> Option<Plan> {
        // もとの並びは、見た目の順に数える。
        let mut order: Vec<_> = (0..tiles.len()).collect();
        order.sort_by_key(|&tile| self.turn(places[tile]));
        let sorted: Vec<_> = order.iter().map(|&tile| tiles[tile]).collect();
        let plan = self.arrange(&sorted);
        let mut found = vec![(0, places[0]); tiles.len()];
        for (&tile, place) in order.iter().zip(&plan.places) {
            found[tile] = *place;
        }
        let plan = Plan { places: found };
        if plan.added() == 0 {
            let new: Vec<_> = plan.places.iter().map(|(_, place)| *place).collect();
            if self.score(tiles, &new) < self.score(tiles, places) + BETTER {
                return None;
            }
        }
        Some(plan)
    }

    /// `tiles` を、この順をできるだけ保って並べる。
    pub fn arrange(&self, tiles: &[&Widget]) -> Plan {
        let mut places = vec![None; tiles.len()];
        let mut left: Vec<_> = (0..tiles.len()).collect();
        let mut page = 0;
        while !left.is_empty() {
            let mut filled = self.settle(tiles, &left);
            if filled.is_empty() {
                // 1枚も置かないと、いつまでも終わらない。
                filled.push((left[0], self.whole()));
            }
            for (tile, place) in &filled {
                places[*tile] = Some((page, *place));
            }
            left.retain(|tile| places[*tile].is_none());
            page += 1;
        }
        Plan {
            places: places.into_iter().flatten().collect(),
        }
    }

    /// `left` のタイルで、1ページを埋める。並べた順でもう一度試し、よくならなくなるまで続ける。
    ///
    /// 続けないと、並べ直した結果を、また並べ直せてしまう。
    fn settle(&self, tiles: &[&Widget], left: &[usize]) -> Vec<(usize, Place)> {
        let score = |filled: &[(usize, Place)]| {
            let (tiles, places): (Vec<_>, Vec<_>) = filled
                .iter()
                .map(|&(tile, place)| (tiles[tile], place))
                .unzip();
            self.score(&tiles, &places)
        };
        let mut best = self.fill(tiles, left);
        for _ in 0..6 {
            let mut order = best.clone();
            order.sort_by_key(|&(_, place)| self.turn(place));
            let order: Vec<_> = order.into_iter().map(|(tile, _)| tile).collect();
            let next = self.fill(tiles, &order);
            if next.len() < best.len() || score(&next) < score(&best) + BETTER {
                break;
            }
            best = next;
        }
        best
    }

    /// `left` のタイルで、1ページを埋める。少なくとも1枚は置く。
    fn fill(&self, tiles: &[&Widget], left: &[usize]) -> Vec<(usize, Place)> {
        let room = self.room(left.iter().map(|&tile| tiles[tile]));
        let spans: Vec<_> = tiles.iter().map(|tile| self.spans(tile, room)).collect();
        // ボタンの大きさは、ページの中でそろえる。どの大きさにするかは、並べてみて決める。
        let buttons: Vec<_> = left
            .iter()
            .copied()
            .filter(|&tile| is_button(tiles[tile]))
            .collect();
        let best = self
            .common(&spans, &buttons)
            .into_iter()
            .map(|common| self.search(tiles, left, &spans, common))
            .max_by(|a, b| a.score.total_cmp(&b.score));
        best.map(|best| best.placed).unwrap_or_default()
    }

    /// `buttons` がそろって使える大きさ。よいものから。ボタンがなければ、`None` だけ。
    fn common(&self, spans: &[Spans], buttons: &[usize]) -> Vec<Option<[u8; 2]>> {
        let Some(&first) = buttons.first() else {
            return vec![None];
        };
        let mut found: Vec<_> = spans[first]
            .iter()
            .filter_map(|&(span, _)| {
                let score = |&tile: &usize| {
                    let found = spans[tile].iter().find(|(other, _)| *other == span);
                    found.map(|(_, score)| *score)
                };
                let sum: f32 = buttons.iter().map(score).sum::<Option<f32>>()?;
                Some((span, sum))
            })
            .collect();
        found.sort_by(|a, b| b.1.total_cmp(&a.1));
        found.truncate(3);
        match found.is_empty() {
            true => vec![None],
            false => found.into_iter().map(|(span, _)| Some(span)).collect(),
        }
    }

    fn search(
        &self,
        tiles: &[&Widget],
        left: &[usize],
        spans: &[Spans],
        common: Option<[u8; 2]>,
    ) -> Draft {
        let empty = Draft {
            rows: [0; Grid::MAX as usize],
            placed: Vec::new(),
            left: left.to_vec(),
            score: 0.,
            was_button: None,
        };
        let finish = |draft: &Draft| {
            let missing: f32 = draft
                .left
                .iter()
                .map(|&tile| MOVED * weight(tiles[tile]))
                .sum();
            // 途中で空けたマスは、埋まったことにして、もう引いてある。
            draft.score - missing - self.emptiness(&draft.rows)
        };
        let mut best = Draft {
            score: f32::NEG_INFINITY,
            ..empty.clone()
        };
        let mut drafts = vec![empty];
        while !drafts.is_empty() {
            let mut next = Vec::new();
            for draft in drafts {
                let score = finish(&draft);
                if score > best.score {
                    best = Draft {
                        score,
                        ..draft.clone()
                    };
                }
                if draft.left.is_empty() {
                    continue;
                }
                let Some([column, row]) = self.first_free(&draft) else {
                    continue;
                };
                for (rank, &tile) in draft.left.iter().enumerate().take(TRIED) {
                    let button = is_button(tiles[tile]);
                    for &([width, height], quality) in &spans[tile] {
                        if button && common.is_some_and(|common| common != [width, height]) {
                            continue;
                        }
                        let place = Place {
                            column,
                            row,
                            width,
                            height,
                        };
                        if !self.is_free(&draft, place) {
                            continue;
                        }
                        let mut new = draft.clone();
                        fill(&mut new.rows, place);
                        new.placed.push((tile, place));
                        new.left.remove(rank);
                        new.score += weight(tiles[tile]) * quality - rank as f32 * OVERTAKING;
                        // ボタンから離れたあとで、また置くと、集まりが分かれる。
                        let has_more = new.left.iter().any(|&tile| is_button(tiles[tile]));
                        if draft.was_button == Some(true) && !button && has_more {
                            new.score -= SPLIT;
                        }
                        new.was_button = Some(button);
                        next.push(new);
                    }
                }
                // 何も置かずに、このマスを空ける。
                let mut hole = draft;
                hole.rows[usize::from(row) - 1] |= 1 << (column - 1);
                hole.score -= self.share(1) * HOLES;
                next.push(hole);
            }
            // 置いた枚数が違うものを比べるので、残りも、ふつうの大きさで置けるとみなす。
            let hope = |draft: &Draft| {
                let free = self.free(draft) as f32;
                let needed: f32 = draft
                    .left
                    .iter()
                    .map(|&tile| f32::from(spans[tile].first().map_or(1, |([w, h], _)| w * h)))
                    .sum();
                let share = (free / needed.max(1.)).min(1.);
                let rest: f32 = draft.left.iter().map(|&tile| weight(tiles[tile])).sum();
                draft.score + rest * 0.9 * share
            };
            next.sort_by(|a, b| hope(b).total_cmp(&hope(a)));
            next.truncate(KEPT);
            drafts = next;
        }
        best
    }

    /// ページの中で選べる、すべての大きさ。
    fn sizes(&self) -> impl Iterator<Item = Place> + use<> {
        let Grid { columns, rows } = self.grid;
        (1..=rows).flat_map(move |height| {
            (1..=columns).map(move |width| Place {
                column: 1,
                row: 1,
                width,
                height,
            })
        })
    }

    /// このページで、`tile` が一番よく見える大きさの点。
    ///
    /// 細いドックの音量のように、どの大きさでも見えるものが少ないこともある。その中での、よさで比べる。
    fn finest(&self, tile: &Widget, room: f32) -> f32 {
        self.sizes()
            .map(|place| self.quality(tile, place, room))
            .fold(f32::NEG_INFINITY, f32::max)
    }

    /// ページの全部。
    fn whole(&self) -> Place {
        Place {
            column: 1,
            row: 1,
            width: self.grid.columns,
            height: self.grid.rows,
        }
    }

    /// `tile` に使える大きさ。狭いものから。
    fn spans(&self, tile: &Widget, room: f32) -> Spans {
        let finest = self.finest(tile, room);
        let mut found: Spans = self
            .sizes()
            .map(|place| {
                let quality = rate(self.quality(tile, place, room), finest);
                ([place.width, place.height], quality)
            })
            .filter(|(_, quality)| *quality >= LEAST)
            .collect();
        // 同じ広さなら、よい形を2つまで。広さは、違うものを残す。すき間を埋めるのに使う。
        found.sort_by(|(a, first), (b, second)| {
            let area = |[width, height]: &[u8; 2]| u16::from(*width) * u16::from(*height);
            area(a).cmp(&area(b)).then(second.total_cmp(first))
        });
        let mut last = (0, 0);
        found.retain(|([width, height], _)| {
            let area = u16::from(*width) * u16::from(*height);
            last = if last.0 == area {
                (area, last.1 + 1)
            } else {
                (area, 1)
            };
            last.1 <= 2
        });
        found.truncate(14);
        found
    }

    fn quality(&self, tile: &Widget, place: Place, room: f32) -> f32 {
        let size = self.size(place);
        sight(tile, size, self.theme).score(size, room)
    }

    /// `tiles` だけを置くときに、ふつうの何倍の広さまで使ってよいか。
    ///
    /// ダッシュボードは離れて見ることも多いので、空けておくより、大きくするほうがよい。
    fn room<'t>(&self, tiles: impl Iterator<Item = &'t Widget>) -> f32 {
        let one = self.size(Place {
            column: 1,
            row: 1,
            width: 1,
            height: 1,
        });
        let enough: f32 = tiles.map(|tile| sight(tile, one, self.theme).enough).sum();
        let whole = self.area.width.as_f32() * self.area.height.as_f32();
        let is_broad = self.area.width.min(self.area.height) >= ROOMY;
        let most = if is_broad { 4. } else { 1.2 };
        (whole * 0.8 / enough.max(1.)).clamp(1., most)
    }

    fn size(&self, place: Place) -> Size<Pixels> {
        tile::bounds(place, self.grid, self.area, self.gap).size
    }

    /// 見た目の順。横に長いページは左から、そうでなければ上から数える。
    fn turn(&self, place: Place) -> (u8, u8) {
        match self.is_wide() {
            true => (place.column, place.row),
            false => (place.row, place.column),
        }
    }

    /// 空いているマスの分の点。
    fn emptiness(&self, rows: &[u32; Grid::MAX as usize]) -> f32 {
        let Grid {
            columns,
            rows: count,
        } = self.grid;
        let is_used =
            |[column, row]: [u8; 2]| rows[usize::from(row) - 1] & (1 << (column - 1)) != 0;
        // 後ろに続けて空いている、列か行の数。
        let lines: Vec<bool> = match self.is_wide() {
            true => (1..=columns)
                .map(|column| (1..=count).any(|row| is_used([column, row])))
                .collect(),
            false => (1..=count)
                .map(|row| (1..=columns).any(|column| is_used([column, row])))
                .collect(),
        };
        let rest = lines.iter().rev().take_while(|used| !**used).count() as u32;
        let rest = rest * self.total() / lines.len() as u32;
        let used: u32 = rows.iter().map(|row| row.count_ones()).sum();
        let holes = self.total() - used - rest;
        let uneven = if rest > 0 { UNEVEN } else { 0. };
        self.share(holes) * HOLES + self.share(rest) * REST + uneven
    }

    fn is_wide(&self) -> bool {
        self.area.width > self.area.height * 2.5
    }

    fn first_free(&self, draft: &Draft) -> Option<[u8; 2]> {
        let Grid { columns, rows } = self.grid;
        let is_free =
            |[column, row]: &[u8; 2]| draft.rows[usize::from(*row) - 1] & (1 << (column - 1)) == 0;
        match self.is_wide() {
            true => (1..=columns)
                .flat_map(|column| (1..=rows).map(move |row| [column, row]))
                .find(is_free),
            false => (1..=rows)
                .flat_map(|row| (1..=columns).map(move |column| [column, row]))
                .find(is_free),
        }
    }

    fn is_free(&self, draft: &Draft, place: Place) -> bool {
        place.is_within(self.grid)
            && draft.rows[usize::from(place.row) - 1..][..usize::from(place.height)]
                .iter()
                .all(|row| row & mask(place) == 0)
    }

    fn free(&self, draft: &Draft) -> u32 {
        let used: u32 = draft.rows.iter().map(|row| row.count_ones()).sum();
        self.total() - used
    }

    fn total(&self) -> u32 {
        u32::from(self.grid.columns) * u32::from(self.grid.rows)
    }

    fn share(&self, cells: u32) -> f32 {
        cells as f32 / self.total() as f32
    }
}

/// `place` のマスを、埋まったことにする。
fn fill(rows: &mut [u32; Grid::MAX as usize], place: Place) {
    for row in &mut rows[usize::from(place.row) - 1..][..usize::from(place.height)] {
        *row |= mask(place);
    }
}

/// `place` の列。
fn mask(place: Place) -> u32 {
    ((1 << place.width) - 1) << (place.column - 1)
}

fn is_button(tile: &Widget) -> bool {
    matches!(tile, Widget::Button(_))
}

/// ほかのタイルと比べた大事さ。入りきらないときは、低いものから次のページへ移す。
/// `finest` を 1 としたときの `quality`。
///
/// マスが粗いと、どの大きさの点も 0 以下になることがある。割れないので、差で比べる。
fn rate(quality: f32, finest: f32) -> f32 {
    match finest > 0.1 {
        true => quality / finest,
        false => 1. - (finest - quality),
    }
}

fn weight(tile: &Widget) -> f32 {
    match tile {
        // 開く手段がなくなると、困る。
        Widget::Button(Button {
            action: Some(Action::Page(_) | Action::NextPage | Action::Dashboard | Action::Settings),
            ..
        }) => 2.,
        Widget::Button(_) => 0.8,
        _ => 1.2,
    }
}

#[cfg(test)]
mod tests {
    use gpui::size;

    use super::*;
    use crate::config::{Fit, Icon, Metric, PageId, Picture, Product, View};

    fn button(label: &str) -> Widget {
        Widget::Button(Button {
            label: label.into(),
            icon: Icon::Glyph('\u{E713}'),
            action: None,
        })
    }

    fn clock() -> Widget {
        Widget::View(View::Clock {
            date: true,
            seconds: false,
        })
    }

    fn all() -> Vec<Widget> {
        vec![
            clock(),
            button("メモ帳"),
            Widget::View(View::System(vec![
                Metric::Cpu,
                Metric::Gpu,
                Metric::Memory,
                Metric::Vram,
            ])),
            button("音楽"),
            Widget::Volume,
            button("ダッシュボード"),
            Widget::Agents { replies: true },
            Widget::Media { artwork: true },
            Widget::View(View::Usage(vec![Product::Claude, Product::Codex])),
            Widget::Timer(vec![3, 5, 10]),
            Widget::View(View::Calendar {
                holidays: true,
                events: true,
            }),
            Widget::View(View::Events { location: true }),
            Widget::Picture(Picture {
                path: None,
                fit: Fit::Cover,
                align: [50, 50],
                every: 10,
                shuffle: false,
            }),
            Widget::Microphone,
            Widget::Brightness,
        ]
    }

    const DOCK: Size<Pixels> = size(px(1920.), px(240.));

    /// ドックの4つの形と、ダッシュボード。
    fn sheets(theme: &Theme) -> Vec<Sheet<'_>> {
        [
            (12, 2, DOCK),
            (6, 1, size(px(1920.), px(120.))),
            (24, 3, size(px(1920.), px(300.))),
            (2, 12, size(px(240.), px(1200.))),
            (12, 6, size(px(1920.), px(960.))),
            (4, 3, size(px(1680.), px(1152.))),
        ]
        .into_iter()
        .map(|(columns, rows, area)| Sheet {
            grid: Grid { columns, rows },
            area,
            gap: px(12.),
            theme,
        })
        .collect()
    }

    /// 1枚ずつ、1マスに並べた場所。
    fn scattered(count: usize, grid: Grid) -> Vec<Place> {
        (0..count as u8)
            .map(|index| Place {
                column: index % grid.columns + 1,
                row: index / grid.columns + 1,
                width: 1,
                height: 1,
            })
            .collect()
    }

    /// マスが粗いと、どの大きさでも、広すぎて点が低い。
    #[test]
    fn coarse_grids_are_arranged_too() {
        let theme = Theme::default();
        let tiles = all();
        let areas = [
            DOCK,
            size(px(1920.), px(120.)),
            size(px(1920.), px(96.)),
            size(px(240.), px(1200.)),
            size(px(1920.), px(960.)),
        ];
        for area in areas {
            for (columns, rows) in [(1, 1), (2, 1), (1, 2), (2, 2), (3, 1)] {
                let sheet = Sheet {
                    grid: Grid { columns, rows },
                    area,
                    gap: px(12.),
                    theme: &theme,
                };
                let every: Vec<_> = tiles.iter().collect();
                let alone = tiles.iter().map(|tile| vec![tile]);
                for tiles in alone.chain([every]) {
                    let plan = sheet.arrange(&tiles);
                    assert_eq!(plan.places.len(), tiles.len());
                    let is_within = |(_, place): &(usize, Place)| place.is_within(sheet.grid);
                    assert!(
                        plan.places.iter().all(is_within),
                        "{columns}×{rows} {plan:?}"
                    );
                    let one = scattered(1, sheet.grid);
                    assert!(sheet.score(&tiles[..1], &one).is_finite());
                }
            }
        }
    }

    #[test]
    fn every_tile_gets_a_place_of_its_own() {
        let theme = Theme::default();
        let tiles = all();
        for sheet in sheets(&theme) {
            for count in 1..=tiles.len() {
                let tiles: Vec<_> = tiles[..count].iter().collect();
                let plan = sheet.arrange(&tiles);
                assert_eq!(plan.places.len(), count);
                for (index, (page, place)) in plan.places.iter().enumerate() {
                    assert!(place.is_within(sheet.grid), "{:?} {plan:?}", sheet.grid);
                    let others = &plan.places[..index];
                    let overlaps = others
                        .iter()
                        .any(|(other, taken)| other == page && taken.overlaps(*place));
                    assert!(!overlaps, "{:?} {plan:?}", sheet.grid);
                }
            }
        }
    }

    #[test]
    fn arranged_page_is_left_as_it_is() {
        let theme = Theme::default();
        let tiles = all();
        for sheet in sheets(&theme) {
            let tiles: Vec<_> = tiles.iter().collect();
            let plan = sheet.arrange(&tiles);
            for page in 0..=plan.added() {
                let (kept, places): (Vec<_>, Vec<_>) = tiles
                    .iter()
                    .zip(&plan.places)
                    .filter(|(_, (at, _))| *at == page)
                    .map(|(tile, (_, place))| (*tile, *place))
                    .unzip();
                let again = sheet.improve(&kept, &places);
                assert_eq!(again, None, "{:?} の {page} ページ目", sheet.grid);
            }
        }
    }

    #[test]
    fn dock_with_room_keeps_every_tile_and_leaves_no_hole() {
        let theme = Theme::default();
        let sheet = &sheets(&theme)[0];
        let tiles = all();
        // 時計、ボタン3つ、リソース、音量、エージェント。
        let tiles: Vec<_> = tiles[..7].iter().collect();
        let plan = sheet
            .improve(&tiles, &scattered(7, sheet.grid))
            .expect("よくなる");
        assert_eq!(plan.added(), 0);
        let mut rows = [0; Grid::MAX as usize];
        plan.places
            .iter()
            .for_each(|(_, place)| fill(&mut rows, *place));
        let used: u32 = rows.iter().map(|row| row.count_ones()).sum();
        assert_eq!(used, sheet.total(), "{plan:?}");
        let buttons: Vec<_> = [1, 3, 5].map(|tile| plan.places[tile].1).into();
        assert!(
            buttons
                .iter()
                .all(|place| (place.width, place.height) == (buttons[0].width, buttons[0].height)),
            "ボタンの大きさがそろう: {plan:?}"
        );
    }

    #[test]
    fn button_that_opens_a_page_stays_when_the_page_is_full() {
        let theme = Theme::default();
        let sheet = &sheets(&theme)[0];
        let mut tiles = all();
        tiles.push(Widget::Button(Button {
            label: "2ページ目".into(),
            icon: Icon::None,
            action: Some(Action::Page(PageId::default())),
        }));
        let tiles: Vec<_> = tiles.iter().collect();
        let plan = sheet
            .improve(&tiles, &scattered(tiles.len(), sheet.grid))
            .expect("よくなる");
        assert!(plan.added() > 0, "入りきらない");
        assert_eq!(plan.places.last().unwrap().0, 0, "{plan:?}");
    }
}
