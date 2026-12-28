//! 元に戻したかやり直したときに、変わった所のあるページを探す。

use super::view::Page;
use crate::{
    config::{Board, Config, Kind, Pages},
    widgets::source,
};

/// `old` から `new` で変わった所のあるページ。`Page::Board` には、変わったページの番号も付く。
///
/// いくつかあれば、`now` を優先する。見ている所が変わったのなら、移らない。
pub fn page(old: &Config, new: &Config, now: Page) -> Option<(Page, Option<usize>)> {
    let board = |board| {
        let [old, new] = [old, new].map(|config| config.pages_of(board).map(AsRef::as_ref));
        Some((Page::Board(board), Some(changed(old, new)?)))
    };
    let is = |page, is_changed: bool| is_changed.then_some((page, None));
    let dashboard = old.dashboard.as_ref().zip(new.dashboard.as_ref());
    let has_general = old.monitor != new.monitor
        || old.dock != new.dock
        || old.swipe != new.swipe
        // ページがなくなると、キーと動きも一緒になくなる。
        || dashboard.is_some_and(|(old, new)| {
            (old.hotkey, old.animation) != (new.hotkey, new.animation)
        });
    // 場所は、天気のタイルで選ぶ。
    let weather = source::first(Kind::Weather, new).filter(|_| old.weather != new.weather);
    let found = [
        board(Board::Dock),
        board(Board::Dashboard),
        is(Page::Look, old.look != new.look),
        is(Page::General, has_general),
        is(Page::Events, old.calendars != new.calendars),
        is(
            Page::Plugins,
            old.plugins != new.plugins || old.assistant != new.assistant,
        ),
        weather.map(|(board, page, _)| (Page::Board(board), Some(page))),
    ];
    let found = found.into_iter().flatten();
    let is_now = |(page, _): &(Page, _)| *page == now;
    found.clone().find(is_now).or_else(|| found.clone().next())
}

/// `new` の中で、変わったページの番号。同じなら `None`。
fn changed(old: Option<&Pages>, new: Option<&Pages>) -> Option<usize> {
    let (old, new) = match (old, new) {
        (None, None) => return None,
        (Some(old), Some(new)) if old == new => return None,
        (Some(old), Some(new)) => (old, new),
        _ => return Some(0),
    };
    let same = |id: &str| old.iter().find(|page| page.id == id);
    let is_gone = |id: &str| new.iter().all(|page| page.id != id);
    let find = |act: &dyn Fn(&crate::config::Page) -> bool| new.iter().position(act);
    // 戻ってきたページか、名前の変わったページ。
    find(&|page| same(&page.id).is_none())
        // 消えたページのあった所。
        .or_else(|| {
            Some(
                old.iter()
                    .position(|page| is_gone(&page.id))?
                    .min(new.last()),
            )
        })
        .or_else(|| {
            find(&|page| {
                same(&page.id).is_some_and(|old| {
                    let places = |page: &crate::config::Page| {
                        let tiles = page.tiles.iter();
                        tiles
                            .map(|tile| (tile.place, tile.colors))
                            .collect::<Vec<_>>()
                    };
                    old.grid != page.grid || places(old) != places(page)
                })
            })
        })
        .or_else(|| {
            // 順番だけが変わると、ページを開くボタンの行き先の番号も変わる。
            let mut pairs = old.iter().zip(new.iter());
            pairs.position(|(old, new)| old.id != new.id)
        })
        .or_else(|| find(&|page| same(&page.id) != Some(page)))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::config::{EXAMPLE, parse};

    fn read(text: &str) -> Config {
        parse(text, Path::new("")).unwrap()
    }

    #[test]
    fn page_of_the_changed_setting_is_found() {
        const DOCK: Page = Page::Board(Board::Dock);
        const BOARD: Page = Page::Board(Board::Dashboard);
        let old = read(EXAMPLE);
        assert_eq!(page(&old, &old, Page::Look), None);
        for (from, to, expected) in [
            ("thickness = 240", "thickness = 260", (Page::General, None)),
            ("wheel = true", "wheel = false", (Page::General, None)),
            (
                "animation = \"slide\"",
                "animation = \"none\"",
                (Page::General, None),
            ),
            ("radius = 8", "radius = 9", (Page::Look, None)),
            ("codex = false", "codex = true", (Page::Plugins, None)),
            (
                "assistant = false",
                "assistant = true",
                (Page::Plugins, None),
            ),
            ("label = \"メモ帳\"", "label = \"メモ\"", (DOCK, Some(0))),
            ("label = \"戻る\"", "label = \"帰る\"", (DOCK, Some(1))),
            (
                "pos = [4, 1]\nlabel = \"ミュート\"",
                "pos = [5, 1]\nlabel = \"ミュート\"",
                (DOCK, Some(1)),
            ),
            ("label = \"サウンド\"", "label = \"音\"", (BOARD, Some(0))),
        ] {
            assert!(EXAMPLE.contains(from), "{from}");
            let new = read(&EXAMPLE.replacen(from, to, 1));
            assert_eq!(page(&old, &new, Page::About), Some(expected), "{from}");
            assert_eq!(page(&new, &old, Page::About), Some(expected), "{from}");
        }
    }

    #[test]
    fn changed_weather_is_found_on_its_tile() {
        let read = |place: &str| {
            read(&format!(
                "version = 1\n{place}\n[[pages]]\nid = \"a\"\n[[pages]]\nid = \"b\"\n\
                 [[pages.tiles]]\nwidget = \"weather\"\npos = [1, 1]"
            ))
        };
        let new = read("[weather]\nplace = { name = \"a\", latitude = 35.0, longitude = 139.0 }");
        let found = page(&read(""), &new, Page::Look);
        assert_eq!(found, Some((Page::Board(Board::Dock), Some(1))));
    }

    #[test]
    fn page_being_looked_at_wins() {
        let both = EXAMPLE.replacen("radius = 8", "radius = 9", 1).replacen(
            "codex = false",
            "codex = true",
            1,
        );
        let (old, new) = (read(EXAMPLE), read(&both));
        for (now, expected) in [
            (Page::Plugins, Page::Plugins),
            (Page::Look, Page::Look),
            (Page::About, Page::Look),
        ] {
            assert_eq!(page(&old, &new, now), Some((expected, None)));
        }
    }

    #[test]
    fn added_removed_and_sorted_pages_are_found() {
        // どのページにも、最後のページを開くボタンがある。順番が変わると、行き先の番号も変わる。
        let pages = |names: &[&str]| {
            let page = |name: &&str| {
                format!(
                    "[[pages]]\nid = \"{name}\"\n[[pages.tiles]]\nwidget = \"button\"\npos = [1, 1]\n\
                     label = \"\"\naction = {{ type = \"page\", to = \"z\" }}\n"
                )
            };
            read(&format!(
                "version = 1\n{}",
                names.iter().map(page).collect::<String>()
            ))
        };
        for (old, new, expected) in [
            (&["a", "z"][..], &["a", "b", "z"][..], 1),
            (&["a", "b", "z"], &["a", "z"], 1),
            (&["a", "z", "b"], &["a", "z"], 1),
            (&["a", "b", "z"], &["a", "z", "b"], 1),
            (&["a", "b", "z"], &["a", "c", "z"], 1),
        ] {
            let found = page(&pages(old), &pages(new), Page::General);
            assert_eq!(
                found,
                Some((Page::Board(Board::Dock), Some(expected))),
                "{old:?} {new:?}"
            );
        }
    }
}
