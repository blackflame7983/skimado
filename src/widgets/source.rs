//! タイルに出すものの元と、それが済んでいるか。
//!
//! 予定と AI の様子は、設定の別のページで元を決めて、タイルも置かないと出ない。片方だけ
//! 済ませた人に、もう片方を案内するために使う。

use crate::{
    config::{Board, Config, Kind, Plugin},
    plugin::agents::{AGENTS, USAGE},
};

/// 元を決める、設定画面のページ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Calendars,
    Plugins,
    /// 天気の場所。天気のタイルの設定で選ぶ。
    Weather,
}

impl Source {
    pub const ALL: [Self; 3] = [Self::Calendars, Self::Plugins, Self::Weather];

    /// 設定画面を開くときに、`--page` のあとに書く名前。
    pub fn key(self) -> &'static str {
        match self {
            Self::Calendars => "events",
            Self::Plugins => "plugins",
            Self::Weather => "weather",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|source| source.key() == key)
    }

    /// `kind` のタイルの元。元を決めなくても出るものなら `None`。
    pub fn of(kind: Kind) -> Option<Self> {
        match kind {
            Kind::Events => Some(Self::Calendars),
            Kind::Agents | Kind::Usage => Some(Self::Plugins),
            Kind::Weather => Some(Self::Weather),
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
        Kind::Weather => config.weather.is_some(),
        _ => true,
    };
    Source::of(kind).filter(|_| !is_ready)
}

/// `plugin` が渡したものを出す、タイルの種類。
pub fn shown_in(plugin: Plugin) -> impl Iterator<Item = Kind> {
    let agents = AGENTS.contains(&plugin).then_some(Kind::Agents);
    let usage = USAGE.contains(&plugin).then_some(Kind::Usage);
    agents.into_iter().chain(usage)
}

/// `kind` のタイルのうち、最初のもの。どの画面の、何番目のページの、何番目のタイルか。
pub fn first(kind: Kind, config: &Config) -> Option<(Board, usize, usize)> {
    [Board::Dock, Board::Dashboard]
        .into_iter()
        .find_map(|board| {
            let mut pages = config.pages_of(board)?.iter().enumerate();
            pages.find_map(|(index, page)| {
                let mut tiles = page.tiles.iter();
                let tile = tiles.position(|tile| tile.widget.kind() == kind)?;
                Some((board, index, tile))
            })
        })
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
        assert_eq!(first(Kind::Events, &dock), Some((Board::Dock, 0, 0)));
        let there = first(Kind::Events, &dashboard);
        assert_eq!(there, Some((Board::Dashboard, 0, 0)));
        assert_eq!(first(Kind::Weather, &dock), None);
        for config in [dock, dashboard] {
            assert!(is_placed(&[Kind::Agents, Kind::Events], &config));
            assert!(!is_placed(&[Kind::Agents], &config));
        }
    }

    #[test]
    fn pages_are_named_the_same_way_back() {
        for source in Source::ALL {
            assert_eq!(Source::from_key(source.key()), Some(source));
        }
        assert_eq!(Source::from_key("look"), None);
    }
}
