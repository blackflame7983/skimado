//! AI の製品の使用量。

use std::time::{Duration, SystemTime};

use gpui::{Bounds, Pixels, Size, point, px, size};

use super::{
    live::Values,
    part::{self, Align, MIN_TEXT, Part},
};
use crate::{
    config::{Kind, Product},
    date::Date,
    face::Face,
    platform::clock::LocalTime,
    plugin::agents::{Feed, Usage},
    text,
    theme::Theme,
};

/// 1つの枠の、高さと幅の下限。
const MIN_CELL: Size<Pixels> = size(px(80.), px(34.));
/// 横に並べ始める幅。
const COLUMN: Pixels = px(220.);
/// これより使っていれば、色で知らせる。
const HIGH: f32 = 80.;
/// 製品の印と、名前の間。
const MARK_GAP: Pixels = px(7.);
/// 名前、数字、戻る時刻の間。
const SPACE: Pixels = px(8.);

pub fn label(product: Product) -> &'static str {
    match product {
        Product::Claude => "Claude",
        Product::Codex => "Codex",
        Product::Antigravity => "Antigravity",
        Product::Grok => "Grok",
        Product::Cursor => "Cursor",
    }
}

/// 渡す追加機能がオフで、出すものがないか。
pub fn is_off(products: &[Product], values: &Values) -> bool {
    values.usage_feed == Feed::Off && windows(products, &values.usage).is_empty()
}

pub fn parts(
    products: &[Product],
    values: &Values,
    time: LocalTime,
    tile: Size<Pixels>,
    theme: &Theme,
) -> Vec<Part> {
    let inner = part::inner(tile, theme);
    let Some(table) = Table::fit(products, values, time, inner, theme.face) else {
        let line = match values.usage_feed {
            _ if !windows(products, &values.usage).is_empty() => text::usage::tight(),
            Feed::Off => return part::setup(Kind::Usage, &text::usage::off(), inner, theme),
            Feed::Loading => text::agents::loading(),
            Feed::Ready => text::usage::none(),
            Feed::Failed => text::usage::failed(),
        };
        return part::note(&line, inner, theme);
    };
    let rows = table.rows.iter().zip(&table.cells);
    rows.flat_map(|(row, cell)| table.columns.item(row, *cell, theme))
        .collect()
}

/// 製品の印を置く所。
pub fn marks(
    products: &[Product],
    values: &Values,
    time: LocalTime,
    tile: Size<Pixels>,
    theme: &Theme,
) -> Vec<(Product, Bounds<Pixels>)> {
    let inner = part::inner(tile, theme);
    let Some(table) = Table::fit(products, values, time, inner, theme.face) else {
        return Vec::new();
    };
    let rows = table.rows.iter().zip(&table.cells);
    rows.map(|(row, cell)| (row.product, table.columns.mark_in(*cell)))
        .collect()
}

/// 出す枠の、中身と場所。
struct Table {
    rows: Vec<Row>,
    cells: Vec<Bounds<Pixels>>,
    columns: Columns,
}

impl Table {
    /// 出す枠がないか、1つも入らなければ `None`。
    fn fit(
        products: &[Product],
        values: &Values,
        time: LocalTime,
        inner: Bounds<Pixels>,
        face: Face,
    ) -> Option<Self> {
        let now = SystemTime::now();
        let mut rows: Vec<_> = windows(products, &values.usage)
            .into_iter()
            .map(|(product, usage)| Row {
                product,
                window: window(usage.minutes),
                short: short_window(usage.minutes),
                reset: usage.resets_at.and_then(|at| reset(at, now, time)),
                // 戻る時刻を過ぎたら、前の割合は、もう今のものではない。
                percent: usage
                    .resets_at
                    .is_none_or(|at| !is_past(at, now))
                    .then_some(usage.percent),
            })
            .collect();
        if rows.is_empty() {
            return None;
        }
        let least = Columns::least(face, &rows).max(MIN_CELL.width);
        let cells: Vec<_> = cells(rows.len(), inner, least).collect();
        rows.truncate(cells.len());
        let cell = cells.first()?.size;
        let mut columns = Columns::fit(face, &rows, cell, true);
        if columns.window.is_none() {
            // 狭ければ、印でわかる名前を省く。枠の長さがないと、同じ製品の枠を見分けられない。
            columns = Columns::fit(face, &rows, cell, false);
        }
        Some(Self {
            rows,
            cells,
            columns,
        })
    }
}

/// 1つの枠に書くもの。
struct Row {
    product: Product,
    /// 枠の長さ。
    window: String,
    /// 狭いタイルに書く、枠の長さ。
    short: String,
    /// リセットされる時刻。
    reset: Option<String>,
    /// わからなければ `None`。
    percent: Option<f32>,
}

/// 出す枠。`products` の順に並べ、同じ製品の中では、短い枠から並べる。
fn windows<'a>(products: &[Product], usage: &'a [Usage]) -> Vec<(Product, &'a Usage)> {
    products
        .iter()
        .flat_map(|&product| {
            let own = usage.iter().filter(|usage| usage.product == product.name());
            let mut own: Vec<_> = own.map(|usage| (product, usage)).collect();
            own.sort_by_key(|(_, usage)| usage.minutes);
            own
        })
        .collect()
}

/// `count` 個の枠の場所。1列で入らなければ、列を増やす。それでも入らない分は、後ろから省く。
///
/// `least` は、1つの枠の幅の下限。
fn cells(
    count: usize,
    inner: Bounds<Pixels>,
    least: Pixels,
) -> impl Iterator<Item = Bounds<Pixels>> {
    let Size { width, height } = inner.size;
    let gap = size(px(24.), (height * 0.04).clamp(px(4.), px(20.)));
    let fitting = |length: Pixels, each: Pixels, gap: Pixels| {
        (((length + gap) / (each + gap)).floor() as usize).max(1)
    };
    let most = fitting(height, MIN_CELL.height, gap.height);
    let columns = count.div_ceil(most).min(fitting(width, COLUMN, gap.width));
    let count = match width >= least && height >= MIN_CELL.height * 0.9 {
        true => count.min(most * columns),
        false => 0,
    };
    let rows = count.div_ceil(columns).max(1);
    let side = |length: Pixels, gap: Pixels, cells: usize| {
        (length - gap * (cells - 1) as f32) / cells as f32
    };
    let cell = size(
        side(width, gap.width, columns),
        side(height, gap.height, rows),
    );
    // 同じ製品の枠が、縦に続くように並べる。
    (0..count).map(move |index| {
        let (column, row) = (index / rows, index % rows);
        let step = cell + gap;
        let corner = point(step.width * column as f32, step.height * row as f32);
        Bounds::new(inner.origin + corner, cell)
    })
}

/// 枠の中の、文字の大きさと、左右の位置。どの枠でも同じにして、縦にそろえる。
struct Columns {
    text: Pixels,
    small: Pixels,
    /// 製品の印の一辺。
    mark: Pixels,
    /// 印の左から、名前の左まで。
    lead: Pixels,
    /// 省くなら 0。
    name: Pixels,
    /// 枠の長さを、短く書くか。
    is_short: bool,
    /// 入らなければ `None`。
    window: Option<Pixels>,
    reset: Option<Pixels>,
}

impl Columns {
    /// 印と、短く書いた枠の長さと、割合だけを、いちばん小さい文字で並べる幅。
    fn least(face: Face, rows: &[Row]) -> Pixels {
        let window = |row: &Row| face.width(&row.short, MIN_TEXT);
        let window = rows.iter().map(window).fold(px(0.), Pixels::max);
        let lead = (MIN_TEXT * 1.25).round() + MARK_GAP;
        lead + window + SPACE + face.width("100%", MIN_TEXT)
    }

    fn fit(face: Face, rows: &[Row], cell: Size<Pixels>, has_names: bool) -> Self {
        let text = (cell.height * 0.36)
            .min(cell.width * 0.075)
            .clamp(MIN_TEXT, px(20.));
        let small = (text * 0.85).max(MIN_TEXT);
        let widest =
            |width: &dyn Fn(&Row) -> Pixels| rows.iter().map(width).fold(px(0.), Pixels::max);
        let number = face.width("100%", text);
        let mark = (text * 1.25).round();
        let lead = mark + MARK_GAP;
        let rest = cell.width - lead - number;
        let (name, rest) = match has_names {
            true => {
                let name = widest(&|row| face.width(label(row.product), text));
                let name = name.min(rest - SPACE);
                (name, rest - name - SPACE)
            }
            false => (Pixels::ZERO, rest),
        };
        let reset = widest(&|row| {
            let reset = row.reset.as_deref();
            reset.map_or(px(0.), |reset| face.width(reset, small))
        });
        let long = widest(&|row| face.width(&row.window, small));
        let is_short = rest < long + SPACE;
        let window = match is_short {
            true => widest(&|row| face.width(&row.short, small)),
            false => long,
        };
        let has_window = rest >= window + SPACE;
        let has_reset = has_window && reset > px(0.) && rest >= window + reset + SPACE * 2.;
        Self {
            text,
            small,
            mark,
            lead,
            name,
            is_short,
            window: has_window.then_some(window),
            reset: has_reset.then_some(reset),
        }
    }

    /// 文字の行の、上の端と高さ。棒の太さと、棒との間も返す。
    fn line_in(&self, cell: Bounds<Pixels>) -> (Pixels, Pixels, Pixels, Pixels) {
        let line = self.text * 1.35;
        let bar = (cell.size.height * 0.14).clamp(px(5.), px(10.));
        let space = ((cell.size.height - line - bar) * 0.3).clamp(px(2.), px(8.));
        let top = cell.top() + (cell.size.height - line - space - bar) / 2.;
        (top, line, bar, space)
    }

    /// `cell` の中の、製品の印の場所。
    fn mark_in(&self, cell: Bounds<Pixels>) -> Bounds<Pixels> {
        let (top, line, ..) = self.line_in(cell);
        let corner = point(cell.left(), top + (line - self.mark) / 2.);
        Bounds::new(corner, size(self.mark, self.mark))
    }

    /// 名前、枠の長さ、数字、戻る時刻と、その下の棒。
    fn item(&self, row: &Row, cell: Bounds<Pixels>, theme: &Theme) -> Vec<Part> {
        let (top, line, bar, space) = self.line_in(cell);
        let start = cell.left() + self.lead;
        let place = |left: Pixels, width: Pixels| Bounds::new(point(left, top), size(width, line));
        let quiet = |left, width, align, text: &str| {
            Part::text(place(left, width), align, text, self.small, theme.muted)
        };
        let is_high = row.percent.is_some_and(|percent| percent >= HIGH);

        let name = theme.face.clip(label(row.product), self.text, self.name);
        let at = place(start, self.name);
        let mut parts = Vec::new();
        let mut left = start;
        if self.name > Pixels::ZERO {
            parts.push(Part::text(at, Align::Left, name, self.text, theme.text));
            left += self.name + SPACE;
        }
        let window = match self.is_short {
            true => &row.short,
            false => &row.window,
        };
        parts.extend(
            self.window
                .map(|width| quiet(left, width, Align::Left, window)),
        );
        let mut right = cell.right();
        if let Some(width) = self.reset {
            let reset = row.reset.as_deref();
            parts.extend(reset.map(|reset| quiet(right - width, width, Align::Right, reset)));
            right -= width + SPACE;
        }
        let number = theme.face.width("100%", self.text);
        let color = match is_high {
            true => theme.readable(theme.warning),
            false => theme.text,
        };
        let text = match row.percent {
            Some(percent) => format!("{percent:.0}%"),
            None => "―".into(),
        };
        parts.push(
            Part::text(
                place(right - number, number),
                Align::Right,
                text,
                self.text,
                color,
            )
            .weight(theme.strong),
        );

        let track = Bounds::new(
            point(cell.left(), top + line + space),
            size(cell.size.width, bar),
        );
        parts.push(Part::fill(track, theme.track));
        if let Some(percent) = row.percent.filter(|percent| *percent > 0.) {
            let length = (track.size.width * (percent / 100.)).max(bar);
            let color = if is_high { theme.warning } else { theme.accent };
            parts.push(Part::fill(
                Bounds::new(track.origin, size(length, bar)),
                color,
            ));
        }
        parts
    }
}

/// 枠の長さの名前。
fn window(minutes: u32) -> String {
    const DAY: u32 = 24 * 60;
    match minutes / DAY {
        0 => text::usage::hours((minutes / 60).max(1)),
        7 => text::usage::week().into(),
        28..=31 => text::usage::month().into(),
        days => text::usage::days(days),
    }
}

fn short_window(minutes: u32) -> String {
    match minutes < 24 * 60 {
        true => format!("{}h", (minutes / 60).max(1)),
        false => window(minutes),
    }
}

/// 1970 年からのミリ秒の `at` が、`now` より前か。
fn is_past(at: u64, now: SystemTime) -> bool {
    let now = now
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    u128::from(at) <= now.as_millis()
}

/// `at` にリセットされることの書き方。1日より先なら曜日、1週間より先なら日付。もう過ぎていれば `None`。
fn reset(at: u64, now: SystemTime, time: LocalTime) -> Option<String> {
    let at = SystemTime::UNIX_EPOCH.checked_add(Duration::from_millis(at))?;
    let left = at.duration_since(now).ok()?;
    let start = u64::from(time.hour) * 60 + u64::from(time.minute);
    // 秒の端数で、1分早く書かないようにする。
    let minutes = start + left.as_secs().div_ceil(60);
    let (days, minute) = (minutes / (24 * 60), minutes % (24 * 60));
    if left < Duration::from_secs(24 * 60 * 60) {
        return Some(text::usage::reset_at(
            &minute / 60,
            format_args!("{:02}", minute % 60),
        ));
    }
    let mut date: Date = time.date;
    // 月の枠でも、30 回ほどで着く。
    for _ in 0..days.min(400) {
        date = date.next();
    }
    Some(match days {
        ..7 => text::usage::reset_weekday(date.weekday_name()),
        _ => text::usage::reset_date(date.short()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        platform::clock::HourStyle,
        widgets::part::{Shape, tests::themes},
    };

    fn usage(product: &str, minutes: u32, percent: f32) -> Usage {
        Usage {
            product: product.into(),
            minutes,
            percent,
            resets_at: None,
        }
    }

    /// 2026-12-24（木）の 22:30。
    fn time() -> LocalTime {
        LocalTime {
            date: Date::new(2026, 12, 24),
            hour: 22,
            minute: 30,
            second: 0,
            style: HourStyle {
                halves: false,
                padded: false,
            },
            week_start: 0,
        }
    }

    #[test]
    fn windows_follow_the_chosen_order_and_the_shorter_one_comes_first() {
        let usage = [
            usage("claude", 10080, 1.),
            usage("codex", 300, 2.),
            usage("claude", 300, 3.),
            usage("cursor", 43200, 4.),
        ];
        let percents = |products: &[Product]| -> Vec<_> {
            let windows = windows(products, &usage);
            windows.iter().map(|(_, usage)| usage.percent).collect()
        };
        assert_eq!(percents(&[Product::Codex, Product::Claude]), [2., 3., 1.]);
        assert!(percents(&[Product::Grok]).is_empty());
    }

    #[test]
    fn end_of_the_window_is_told_by_the_time_the_weekday_or_the_date() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_798_000_000);
        let text = |hours: f64| {
            let now_millis = 1_798_000_000_000_f64;
            reset((now_millis + hours * 3_600_000.) as u64, now, time())
        };
        assert_eq!(text(-1.), None);
        assert_eq!(text(0.5).unwrap(), "23:00 にリセット");
        assert_eq!(text(3.).unwrap(), "1:30 にリセット");
        assert_eq!(text(26.).unwrap(), "土曜にリセット");
        assert_eq!(text(24. * 6.).unwrap(), "水曜にリセット");
        assert_eq!(text(24. * 10.).unwrap(), "1/3 にリセット");
    }

    #[test]
    fn share_is_unknown_after_the_window_ends() {
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
        let now = now.unwrap().as_millis() as u64;
        let text = |resets_at| {
            let mut values = Values::default();
            let usage = Usage {
                resets_at,
                ..usage("claude", 300, 95.)
            };
            values.usage = vec![usage].into();
            let tile = size(px(400.), px(200.));
            let parts = parts(&[Product::Claude], &values, time(), tile, &Theme::default());
            let texts = parts.into_iter().filter_map(|part| match part.shape {
                Shape::Text { text, .. } => Some(text),
                _ => None,
            });
            texts.collect::<Vec<_>>()
        };
        assert!(text(Some(now + 60_000)).contains(&"95%".into()));
        assert!(text(None).contains(&"95%".into()));
        assert!(text(Some(now - 1)).contains(&"―".into()));
    }

    #[test]
    fn length_of_the_window_has_a_short_name() {
        for (minutes, expected) in [
            (300, "5 時間"),
            (30, "1 時間"),
            (10080, "週"),
            (43200, "月"),
            (2880, "2 日"),
        ] {
            assert_eq!(window(minutes), expected);
        }
    }

    #[test]
    fn nothing_to_show_is_told_in_every_tile() {
        let theme = Theme::default();
        let mut values = Values::default();
        for feed in [Feed::Off, Feed::Loading, Feed::Ready, Feed::Failed] {
            values.usage_feed = feed;
            for (width, height) in [(20., 20.), (146., 98.), (780., 208.)] {
                let tile = size(px(width), px(height));
                let shown = parts(&Product::ALL, &values, time(), tile, &theme);
                // オフのときは、何のタイルかも書く。
                let most = if feed == Feed::Off { 2 } else { 1 };
                let lines = if width < 100. { 0..=1 } else { most..=most };
                assert!(lines.contains(&shown.len()), "{feed:?} {width}×{height}");
                assert!(marks(&Product::ALL, &values, time(), tile, &theme).is_empty());
            }
        }
    }

    #[test]
    fn parts_stay_in_the_tile_without_overlapping() {
        for theme in themes() {
            let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
            let later = now.unwrap().as_millis() as u64 + 3_600_000;
            let usage: Vec<_> = Product::ALL
                .iter()
                .flat_map(|product| [300, 10080].map(|minutes| (product.name(), minutes)))
                .map(|(product, minutes)| Usage {
                    resets_at: Some(later),
                    ..usage(product, minutes, 100.)
                })
                .collect();
            let mut values = Values::default();
            values.usage = usage.into();
            let mut shown = 0;
            for width in (60..1900).step_by(41) {
                for height in (60..900).step_by(31) {
                    let tile = size(px(width as f32), px(height as f32));
                    let parts = parts(&Product::ALL, &values, time(), tile, &theme);
                    let texts: Vec<_> = parts
                        .iter()
                        .filter(|part| matches!(part.shape, Shape::Text { .. }))
                        .collect();
                    shown += texts.len();
                    // 枠の長さがないと、同じ製品の枠を見分けられない。
                    let marks = marks(&Product::ALL, &values, time(), tile, &theme);
                    let has_length = |part: &&Part| match &part.shape {
                        Shape::Text { text, .. } => {
                            [&text::usage::hours(5), "5h", text::usage::week()]
                                .contains(&text.as_str())
                        }
                        _ => false,
                    };
                    assert_eq!(
                        parts.iter().filter(has_length).count(),
                        marks.len(),
                        "{tile:?}"
                    );
                    assert!(!marks.is_empty() || texts.len() <= 1, "{tile:?}");
                    for (index, part) in texts.iter().enumerate() {
                        let bounds = part.bounds;
                        assert!(
                            bounds.left() >= px(0.)
                                && bounds.top() >= px(0.)
                                && bounds.right() <= tile.width + px(0.1)
                                && bounds.bottom() <= tile.height + px(0.1),
                            "{tile:?} {part:?}"
                        );
                        let inside = bounds.inset(px(0.1));
                        let overlaps = |other: &&&Part| inside.intersects(&other.bounds);
                        assert!(
                            texts[..index].iter().find(overlaps).is_none(),
                            "{tile:?} {part:?}"
                        );
                    }
                }
            }
            assert!(shown > 10_000, "{shown}");
        }
    }
}
