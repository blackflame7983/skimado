//! でたらめな頼みでも、タイルが黙って消えたり、動いたりしない。

use super::*;
use crate::config::{Action, Board, Pages, Place, Widget};

/// いつも同じ順に出る、でたらめな数。
struct Dice(u64);

impl Dice {
    fn below(&mut self, count: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as usize % count
    }

    fn one_in(&mut self, count: usize) -> bool {
        self.below(count) == 0
    }

    fn shuffle<T>(&mut self, items: &mut [T]) {
        for last in (1..items.len()).rev() {
            items.swap(last, self.below(last + 1));
        }
    }
}

/// 頼む1ページ。
struct Sheet {
    page: String,
    arrange: bool,
    /// 今あるタイルの、ページの番号と、その中での番号。
    kept: Vec<(usize, usize)>,
    added: Vec<&'static str>,
}

struct Seen {
    page: String,
    tiles: Vec<(String, Place)>,
}

/// すべてのページの、タイルの中身と場所。ボタンが開くページは、番号ではなく名前にする。
fn see(config: &Config) -> Vec<Seen> {
    let contents = |tile: &config::Tile, pages: &Pages| {
        let text = format!("{:?} {:?}", tile.widget, tile.colors);
        match &tile.widget {
            Widget::Button(button) => match &button.action {
                Some(Action::Page(id)) => text.replace(&format!("{id:?}"), &pages.get(*id).id),
                _ => text,
            },
            _ => text,
        }
    };
    let boards = [(Board::Dock, "dock"), (Board::Dashboard, "dashboard")];
    let boards = boards
        .into_iter()
        .filter_map(|(board, name)| Some((config.pages_of(board)?, name)));
    boards
        .flat_map(|(pages, name)| {
            pages.iter().map(move |page| Seen {
                page: format!("{name}/{}", page.id),
                tiles: page
                    .tiles
                    .iter()
                    .map(|tile| (contents(tile, pages), tile.place))
                    .collect(),
            })
        })
        .collect()
}

/// `before` のページをいくつか選び、並べ直し、移し、消し、足す頼み。
fn wish(dice: &mut Dice, before: &[Seen]) -> (Vec<Sheet>, Vec<(usize, usize)>, Vec<usize>) {
    let mut touched: Vec<_> = (0..before.len()).filter(|_| dice.one_in(2)).collect();
    dice.shuffle(&mut touched);
    let (gone, stay): (Vec<_>, Vec<_>) = touched.iter().partition(|_| dice.one_in(5));
    let mut sheet = |page: &str| Sheet {
        page: page.to_owned(),
        arrange: dice.one_in(2),
        kept: Vec::new(),
        added: Vec::new(),
    };
    let mut sheets: Vec<_> = stay
        .iter()
        .map(|&page: &usize| sheet(&before[page].page))
        .collect();
    sheets.push(sheet("dock/新しい"));
    sheets.push(sheet("dashboard/新 1"));
    dice.shuffle(&mut sheets);
    let mut removed = Vec::new();
    for (index, page) in before.iter().enumerate() {
        for tile in 0..page.tiles.len() {
            if !touched.contains(&index) && !dice.one_in(6) {
                continue;
            }
            let own = sheets.iter().position(|sheet| sheet.page == page.page);
            match own.filter(|_| !dice.one_in(4)) {
                Some(own) => sheets[own].kept.push((index, tile)),
                None if dice.one_in(4) => removed.push((index, tile)),
                None => {
                    let to = dice.below(sheets.len());
                    sheets[to].kept.push((index, tile));
                }
            }
        }
    }
    let kinds = ["clock", "volume", "system", "timer", "agents", "events"];
    for sheet in &mut sheets {
        let most = if sheet.arrange { 9 } else { 3 };
        sheet.added = (0..dice.below(most))
            .map(|_| kinds[dice.below(kinds.len())])
            .collect();
        dice.shuffle(&mut sheet.kept);
    }
    (sheets, removed, gone)
}

#[test]
fn no_tile_is_lost_or_moved_without_being_asked() {
    let example = include_str!("../../config/example.toml");
    let example = example.replace("assistant = false", "assistant = true");
    let crlf = CONFIG.replace('\n', "\r\n");
    let mut done = 0;
    for seed in 1..=60_u64 {
        let base = [CONFIG, &example, &crlf][seed as usize % 3];
        let mut dice = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let mut client = Client::with(&format!("mcp-random-{seed}"), base);
        let before = see(&client.config());
        let (sheets, removed, gone) = wish(&mut dice, &before);
        let name = |&(page, tile): &(usize, usize)| format!("{}/{tile}", before[page].page);
        let page = |sheet: &Sheet| {
            let kept = sheet.kept.iter().map(|tile| json!({ "tile": name(tile) }));
            let added = sheet.added.iter().map(|kind| json!({ "kind": kind }));
            let tiles: Vec<_> = kept.chain(added).collect();
            json!({ "page": sheet.page, "arrange": sheet.arrange, "tiles": tiles })
        };
        let wanted = json!({
            "pages": sheets.iter().map(page).collect::<Vec<_>>(),
            "remove": removed.iter().map(name).collect::<Vec<_>>(),
            "remove_pages": gone.iter().map(|&page| &before[page].page).collect::<Vec<_>>(),
        });
        if let Err(reason) = client.change(wanted.clone()) {
            // 頼みに無理があるときだけ断る。
            let is_fair = [
                "空きがありません",
                "のページはありません",
                "ページがありません",
            ]
            .iter()
            .any(|part| reason.contains(part));
            assert!(is_fair, "{seed}: {reason} {wanted}");
            assert_eq!(client.text(), base, "{seed}");
            continue;
        }
        done += 1;
        let after = see(&client.config());
        let find = |page: &str| after.iter().position(|seen| seen.page == page);
        for (index, page) in before.iter().enumerate() {
            let is_listed = sheets.iter().any(|sheet| sheet.page == page.page);
            if gone.contains(&index) || is_listed {
                continue;
            }
            let left = |tile: &usize| {
                let tile = (index, *tile);
                !removed.contains(&tile) && !sheets.iter().any(|sheet| sheet.kept.contains(&tile))
            };
            let left = (0..page.tiles.len()).filter(left);
            let left: Vec<_> = left.map(|tile| page.tiles[tile].clone()).collect();
            let found = &after[find(&page.page).unwrap()].tiles;
            assert_eq!(found, &left, "{seed}: 頼んでいないページ {wanted}");
        }
        for sheet in &sheets {
            let at = find(&sheet.page).unwrap();
            // 入りきらない分は、すぐ後ろに足したページにある。
            let is_known = |seen: &&Seen| {
                before.iter().any(|old| old.page == seen.page)
                    || sheets.iter().any(|sheet| sheet.page == seen.page)
            };
            let spilled = after[at + 1..].iter().take_while(|seen| !is_known(seen));
            let mut tiles: Vec<_> = after[at..=at]
                .iter()
                .chain(spilled)
                .flat_map(|seen| seen.tiles.clone())
                .collect();
            assert_eq!(tiles.len(), sheet.kept.len() + sheet.added.len(), "{seed}");
            for &(page, tile) in &sheet.kept {
                let (old, place) = &before[page].tiles[tile];
                let found = tiles.iter().position(|(new, _)| new == old);
                let (_, now) = tiles.remove(found.unwrap_or_else(|| panic!("{seed}: {old}")));
                if !sheet.arrange && before[page].page == sheet.page {
                    assert_eq!(now, *place, "{seed}: 場所を書いていない {wanted}");
                }
            }
        }
        client.call("undo_change", json!({})).unwrap();
        assert_eq!(client.text(), base, "{seed}");
    }
    assert!(done > 30, "{done} 回しか通っていない");
}
