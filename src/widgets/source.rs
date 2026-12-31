//! タイルに出すものの元と、それが済んでいるか。
//!
//! 予定と AI の様子は、設定の別のページで元を決めて、タイルも置かないと出ない。片方だけ
//! 済ませた人に、もう片方を案内するために使う。

use crate::{
    config::{Board, Config, Kind, Plugin, Widget},
    plugin::agents::{AGENTS, USAGE},
};

/// 元を決める、設定画面のページ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Calendars,
    Plugins,
    /// 出す画像。そのタイルの設定で選ぶ。
    Pictures,
    /// タイルの元ではなく、Skimado の更新。開くと、すぐに入れ始める。
    Update,
}

impl Source {
    pub const ALL: [Self; 4] = [Self::Calendars, Self::Plugins, Self::Pictures, Self::Update];

    /// 設定画面を開くときに、`--page` のあとに書く名前。
    pub fn key(self) -> &'static str {
        match self {
            Self::Calendars => "events",
            Self::Plugins => "plugins",
            Self::Pictures => "pictures",
            Self::Update => "update",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|source| source.key() == key)
    }

    /// 動いている設定画面へ、ウィンドウメッセージで渡す番号。
    pub fn number(self) -> usize {
        self as usize
    }

    pub fn from_number(number: usize) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|source| source.number() == number)
    }

    /// `kind` のタイルの元。元を決めなくても出るものなら `None`。
    pub fn of(kind: Kind) -> Option<Self> {
        match kind {
            Kind::Events => Some(Self::Calendars),
            Kind::Agents | Kind::Usage => Some(Self::Plugins),
            Kind::Picture => Some(Self::Pictures),
            _ => None,
        }
    }
}

/// `kind` のタイルを置いたのに、元がまだなら、それを決めるページ。
pub fn missing(kind: Kind, config: &Config) -> Option<Source> {
    let is_on = |plugins: &[Plugin]| plugins.iter().any(|on| config.plugins.contains(on));
    let is_ready = match kind {
        Kind::Events => !config.calendars.is_empty(),
        Kind::Agents => is_on(&AGENTS),
        Kind::Usage => is_on(&USAGE),
        Kind::Picture => first_without_picture(config).is_none(),
        _ => true,
    };
    Source::of(kind).filter(|_| !is_ready)
}

/// 画像をまだ選んでいない、最初のタイル。どの画面の、何番目のページの、何番目のタイルか。
pub fn first_without_picture(config: &Config) -> Option<(Board, usize, usize)> {
    let is_empty =
        |widget: &Widget| matches!(widget, Widget::Picture(shown) if shown.path.is_none());
    [Board::Dock, Board::Dashboard]
        .into_iter()
        .find_map(|board| {
            let mut pages = config.pages_of(board)?.iter().enumerate();
            pages.find_map(|(index, page)| {
                let mut tiles = page.tiles.iter();
                Some((board, index, tiles.position(|tile| is_empty(&tile.widget))?))
            })
        })
}

/// `plugin` が渡したものを出す、タイルの種類。
pub fn shown_in(plugin: Plugin) -> impl Iterator<Item = Kind> {
    let agents = AGENTS.contains(&plugin).then_some(Kind::Agents);
    let usage = USAGE.contains(&plugin).then_some(Kind::Usage);
    agents.into_iter().chain(usage)
}

/// `kinds` のどれかのタイルが、ドックかダッシュボードにあるか。
pub fn is_placed(kinds: &[Kind], config: &Config) -> bool {
    [Board::Dock, Board::Dashboard]
        .into_iter()
        .filter_map(|board| config.pages_of(board))
        .flat_map(|pages| pages.iter())
        .flat_map(|page| &page.tiles)
        .any(|tile| kinds.contains(&tile.widget.kind()))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::config;

    fn config(text: &str) -> Config {
        let text = format!("version = 1\n{text}");
        config::parse(&text, Path::new("")).unwrap()
    }

    #[test]
    fn tiles_point_to_the_page_that_is_still_needed() {
        let empty = config("[[pages]]\nid = \"main\"");
        assert_eq!(missing(Kind::Events, &empty), Some(Source::Calendars));
        assert_eq!(missing(Kind::Agents, &empty), Some(Source::Plugins));
        assert_eq!(missing(Kind::Clock, &empty), None);
        // Claude Code は、使用量を渡さない。
        let on = config("[plugins]\nclaude_code = true\n[[pages]]\nid = \"main\"");
        assert_eq!(missing(Kind::Agents, &on), None);
        assert_eq!(missing(Kind::Usage, &on), Some(Source::Plugins));
        let kinds = |plugin| shown_in(plugin).collect::<Vec<_>>();
        assert_eq!(kinds(Plugin::ClaudeCode), [Kind::Agents]);
        assert_eq!(kinds(Plugin::Orca), [Kind::Agents, Kind::Usage]);
        assert_eq!(kinds(Plugin::AmazonMusic), []);
    }

    #[test]
    fn tiles_are_found_on_the_dock_and_the_dashboard() {
        let tile = "tiles]]\nwidget = \"events\"\npos = [1, 1]";
        let dock = config(&format!("[[pages]]\nid = \"a\"\n[[pages.{tile}"));
        let dashboard = config(&format!(
            "[[pages]]\nid = \"a\"\n[[dashboard.pages]]\nid = \"b\"\n[[dashboard.pages.{tile}"
        ));
        for config in [dock, dashboard] {
            assert!(is_placed(&[Kind::Agents, Kind::Events], &config));
            assert!(!is_placed(&[Kind::Agents], &config));
        }
    }

    #[test]
    fn first_tile_without_a_picture_is_found() {
        let tile = |board: &str, column, line| {
            format!("[[{board}.tiles]]\nwidget = \"picture\"\npos = [{column}, 1]\n{line}\n")
        };
        let filled = tile("pages", 1, "path = 'a.png'");
        let all = |rest: &str| {
            config(&format!(
                "[[pages]]\nid = \"a\"\n{filled}[[dashboard.pages]]\nid = \"b\"\n{rest}"
            ))
        };
        assert_eq!(first_without_picture(&all("")), None);
        let empty = all(&tile("dashboard.pages", 2, ""));
        assert_eq!(
            first_without_picture(&empty),
            Some((Board::Dashboard, 0, 0))
        );
    }

    #[test]
    fn pages_are_named_the_same_way_back() {
        for source in Source::ALL {
            assert_eq!(Source::from_key(source.key()), Some(source));
            assert_eq!(Source::from_number(source.number()), Some(source));
        }
        assert_eq!(Source::from_key("look"), None);
        assert_eq!(Source::from_number(Source::ALL.len()), None);
    }
}
