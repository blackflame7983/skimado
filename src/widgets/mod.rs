//! 設定から作る各ウィジェット。Win32 の型を持ち込まない。

pub mod agents;
pub mod calendar;
pub mod clock;
mod events;
mod forecast;
pub mod items;
pub mod live;
pub mod media;
pub mod part;
pub mod schedule;
pub mod source;
pub mod system;
pub mod timer;
pub mod usage;
pub mod volume;
pub mod weather;

use gpui::{Bounds, Div, Pixels, Size};

use self::{
    live::{Needs, Values},
    part::Part,
    schedule::State,
    source::Source,
};
use crate::{
    config::{Product, View, Widget},
    plugin::agents::Feed,
    theme::Theme,
};

/// `view` が使う値を、`needs` に加える。
pub fn add_needs(view: &View, needs: &mut Needs) {
    match view {
        View::Clock { seconds, .. } => {
            needs.time = true;
            needs.seconds |= seconds;
        }
        View::Calendar { events, .. } => {
            needs.time = true;
            needs.events |= events;
        }
        View::Events { .. } => {
            needs.time = true;
            needs.events = true;
        }
        View::System(metrics) => needs.add(metrics),
        View::Usage(_) => {
            needs.time = true;
            needs.usage = true;
        }
        View::Weather => {
            needs.time = true;
            needs.weather = true;
        }
    }
}

/// 利用者の支度がまだで、出すもののないタイルなら、押すと開く設定のページ。
pub fn needs_setup(widget: &Widget, values: &Values) -> Option<Source> {
    let is_empty = match widget {
        Widget::Agents { .. } => values.agents.is_empty() && values.agents_feed == Feed::Off,
        Widget::View(View::Events { .. }) => values.schedule.state() == State::Missing,
        Widget::View(View::Usage(products)) => usage::is_off(products, values),
        Widget::View(View::Weather) => values.weather.is_missing(),
        _ => false,
    };
    Source::of(widget.kind()).filter(|_| is_empty)
}

/// `draw` の上に重ねる、製品の印と、その場所。
pub fn marks(
    view: &View,
    values: &Values,
    tile: Size<Pixels>,
    theme: &Theme,
) -> Vec<(Product, Bounds<Pixels>)> {
    match (view, values.time) {
        (View::Usage(products), Some(time)) => usage::marks(products, values, time, tile, theme),
        _ => Vec::new(),
    }
}

/// 大きさが `tile` のタイルに描く、`view` の中身。
pub fn draw(view: &View, values: &Values, tile: Size<Pixels>, theme: &Theme) -> Vec<Div> {
    let parts = match (view, values.time) {
        (&View::Clock { date, seconds }, Some(time)) => {
            clock::parts(time, date, seconds, tile, theme)
        }
        (&View::Calendar { holidays, events }, Some(time)) => {
            calendar::parts(time, holidays, events, &values.schedule, tile, theme)
        }
        (&View::Events { location }, Some(time)) => {
            events::parts(time, &values.schedule, location, tile, theme)
        }
        (View::Weather, Some(time)) => weather::parts(time, &values.weather, tile, theme),
        (View::Usage(products), Some(time)) => usage::parts(products, values, time, tile, theme),
        (
            View::Clock { .. }
            | View::Calendar { .. }
            | View::Events { .. }
            | View::Usage(_)
            | View::Weather,
            None,
        ) => Vec::new(),
        (View::System(metrics), _) => system::parts(metrics, values, tile, theme),
    };
    parts.into_iter().map(Part::draw).collect()
}

#[cfg(test)]
mod tests {
    use gpui::{px, size};

    use super::{schedule::Schedule, *};
    use crate::{
        config::{Grid, Metric, Place},
        date::Date,
        platform::clock::{HourStyle, LocalTime},
        ui::tile,
    };

    /// 隣り合うタイルで中身の左端がずれると、並びが雑に見える。
    #[test]
    fn every_widget_starts_at_the_same_edge_in_the_same_tile() {
        let theme = Theme::default();
        let time = LocalTime {
            date: Date::new(2026, 12, 24),
            hour: 14,
            minute: 20,
            second: 0,
            style: HourStyle {
                halves: false,
                padded: false,
            },
            week_start: 0,
        };
        let metrics = [Metric::Cpu, Metric::Memory];
        let grid = Grid {
            columns: 12,
            rows: 6,
        };
        for (width, height) in [(3, 2), (3, 3), (4, 3), (4, 4), (6, 3), (6, 6)] {
            let place = Place {
                column: 1,
                row: 1,
                width,
                height,
            };
            let tile = tile::bounds(place, grid, size(px(1920.), px(840.)), theme.tile_gap).size;
            let edge = part::inner(tile, &theme).left();
            let left = |parts: Vec<Part>| {
                let texts = parts.iter().filter(|part| part.says(""));
                texts.map(|part| part.bounds.left()).next()
            };
            let month = calendar::parts(time, true, false, &Schedule::default(), tile, &theme);
            assert_eq!(left(month), Some(edge), "カレンダー {width}×{height}");
            let system = system::parts(&metrics, &Values::default(), tile, &theme);
            assert_eq!(left(system), Some(edge), "リソース {width}×{height}");
            let media::Layout::Parts { words, buttons, .. } =
                media::Layout::fit(tile, false, &theme)
            else {
                panic!("曲名を書けない");
            };
            assert_eq!(
                [words.left(), buttons[0].1.left()],
                [edge; 2],
                "再生 {width}×{height}"
            );
            let agents::Layout::Rows(rows) = agents::Layout::fit(tile, 3, &theme) else {
                panic!("行を並べられない");
            };
            assert_eq!(rows.area.left(), edge, "エージェント {width}×{height}");
        }
    }
}
