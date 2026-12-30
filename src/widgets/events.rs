//! この先の予定。
//!
//! 読み解きと展開は `crate::events`、取ってくるのは `widgets::schedule` にある。ここは、
//! 展開した予定を、タイルの大きさに合わせて並べるだけ。

use gpui::{Bounds, Pixels, Rgba, Size, point, px, size};

use super::{
    part::{self, Align, MIN_TEXT, Part, Shape},
    schedule::{Schedule, State},
};
use crate::{
    config::Kind,
    date::Date,
    events::{Day, Entry, Stamp},
    face::Face,
    platform::clock::LocalTime,
    text,
    theme::Theme,
};

/// 予定を行で並べるのに要る、中身の幅。
const WIDE: Pixels = px(300.);
/// 日の見出しを出すのに要る、中身の高さ。
const TALL: Pixels = px(260.);
/// 進んでいる予定に敷く、強調の色の濃さ。
const TINT: f32 = 0.18;

/// `location` は、場所を出すか。
pub fn parts(
    time: LocalTime,
    schedule: &Schedule,
    location: bool,
    tile: Size<Pixels>,
    theme: &Theme,
) -> Vec<Part> {
    let inner = part::inner(tile, theme);
    let now = stamp(time);
    let days = schedule.agenda().days_from(now);
    if schedule.state() == State::Missing {
        return part::setup(Kind::Events, &text::events::missing(), inner, theme);
    }
    if let Some(line) = message(schedule, &days) {
        return part::note(&[line], inner, theme);
    }
    // 読めなくなって1時間を超えたら、最後に読めた時刻を小さく添える。
    let (area, foot) = match schedule.stale_since(now) {
        Some(read_at) => aside(read_at, inner, theme),
        None => (inner, Vec::new()),
    };
    let mut parts = if area.size.width >= WIDE {
        let board = Board {
            now,
            today: time.date,
            location,
            size: Metrics::new(area.size, theme.face),
            schedule,
            theme,
        };
        match area.size.height >= TALL {
            true => board.with_headings(&days, area),
            false => board.in_a_row(&days, area),
        }
    } else {
        next_one(&days, now, time.date, area, schedule, theme)
    };
    parts.extend(foot);
    // 幅が足りず、省略記号も入らなかった文字は置かない。
    parts.retain(|part| !matches!(&part.shape, Shape::Text { text, .. } if text.is_empty()));
    parts
}

/// 予定を出せないときの、1行の知らせ。出せるなら `None`。
fn message(schedule: &Schedule, days: &[Day<'_>]) -> Option<&'static str> {
    // 読めたカレンダーが1本でもあれば、その予定を出す。
    if !days.is_empty() {
        return None;
    }
    match schedule.state() {
        State::Missing | State::Loading => Some(text::events::loading()),
        State::Failed if schedule.agenda().is_empty() => Some(text::events::failed()),
        State::Ready | State::Failed => Some(text::events::none()),
    }
}

/// 最後に読めた時刻を、下に小さく添える。残りの場所も返す。
fn aside(read_at: Stamp, inner: Bounds<Pixels>, theme: &Theme) -> (Bounds<Pixels>, Vec<Part>) {
    let text = (inner.size.height * 0.08).clamp(MIN_TEXT, px(16.));
    let line = text * 1.4;
    let label = text::events::updated(clock(read_at));
    if line * 3. > inner.size.height || theme.face.width(&label, text) > inner.size.width {
        return (inner, Vec::new());
    }
    let row = Bounds::new(
        point(inner.left(), inner.bottom() - line),
        size(inner.size.width, line),
    );
    let area = Bounds::new(
        inner.origin,
        size(inner.size.width, inner.size.height - line),
    );
    (
        area,
        vec![Part::text(row, Align::Left, label, text, theme.muted)],
    )
}

/// 行を並べるときの寸法。文字の大きさから、すべてが決まる。
struct Metrics {
    /// 題名と、始まりの時刻。
    text: Pixels,
    /// 終わりの時刻、場所、添え書き。
    small: Pixels,
    /// 時刻の予定、1行の高さ。
    row: Pixels,
    /// 終日の予定、1行の高さ。
    all_day: Pixels,
    /// 日の見出しの高さ。
    head: Pixels,
    /// 日と日の間。
    day_gap: Pixels,
    /// 時刻の列の幅。
    time: Pixels,
    /// 色の縦線の幅。
    bar: Pixels,
    /// 列と列の間。
    gap: Pixels,
}

impl Metrics {
    fn new(area: Size<Pixels>, face: Face) -> Self {
        let text = (area.width * 0.038)
            .min(area.height / 2.6)
            .clamp(MIN_TEXT, px(22.));
        let small = (text * 0.72).max(MIN_TEXT);
        Self {
            text,
            small,
            row: text * 2.6,
            all_day: text * 1.9,
            head: text * 1.35,
            day_gap: text * 1.1,
            // 日付は、時刻より広くなることがある。
            time: (1..=12)
                .map(|month| Date::new(2026, month, 24).short())
                .chain([text::events::all_day(), text::events::tomorrow_short()].map(Into::into))
                .map(|day| face.width(&day, small))
                .fold(face.width("00:00", text), Pixels::max),
            bar: (text * 0.23).max(px(3.)),
            gap: text * 0.6,
        }
    }

    fn height_of(&self, entry: &Entry) -> Pixels {
        match entry.all_day {
            true => self.all_day,
            false => self.row,
        }
    }
}

/// 行を1つ描くのに要る、そろいの値。
struct Board<'a> {
    now: Stamp,
    today: Date,
    location: bool,
    size: Metrics,
    schedule: &'a Schedule,
    theme: &'a Theme,
}

impl Board<'_> {
    /// 大きいとき。日ごとの見出しを付けて並べる。
    fn with_headings(&self, days: &[Day<'_>], area: Bounds<Pixels>) -> Vec<Part> {
        let size = &self.size;
        let mut parts = Vec::new();
        let mut top = area.top();
        for (index, day) in days.iter().enumerate() {
            let gap = if index == 0 { px(0.) } else { size.day_gap };
            let Some(first) = day.entries.first() else {
                continue;
            };
            // 見出しだけを残さない。
            if top + gap + size.head + size.height_of(first) > area.bottom() {
                break;
            }
            top += gap;
            let line = row(area, top, size.head);
            parts.push(heading(day.date, self.today, line, size, self.theme));
            top += size.head;
            for entry in &day.entries {
                let height = size.height_of(entry);
                if top + height > area.bottom() {
                    return parts;
                }
                parts.extend(self.one(entry, None, row(area, top, height)));
                top += height;
            }
        }
        parts
    }

    /// 小さいとき。見出しを省いて続けて並べ、上下の中央にそろえる。
    fn in_a_row(&self, days: &[Day<'_>], area: Bounds<Pixels>) -> Vec<Part> {
        let mut used = px(0.);
        let entries = days.iter().flat_map(|day| {
            // 明日以降の予定には、時刻の前に「明日」や日付を付ける。
            let when = (day.date != self.today).then(|| match day.date == self.today.next() {
                true => text::events::tomorrow_short().to_owned(),
                false => day.date.short(),
            });
            day.entries.iter().map(move |entry| (entry, when.clone()))
        });
        let entries: Vec<_> = entries
            .map(|(entry, when)| (entry, when, self.size.height_of(entry)))
            .take_while(|(.., height)| {
                used += *height;
                used <= area.size.height
            })
            .collect();
        let used = entries
            .iter()
            .fold(px(0.), |used, (.., height)| used + *height);
        let mut top = area.center().y - used / 2.;
        let mut parts = Vec::new();
        for (entry, when, height) in entries {
            parts.extend(self.one(entry, when.as_deref(), row(area, top, height)));
            top += height;
        }
        parts
    }

    /// 予定1件の行。`when` があれば、時刻の上に日を書く。
    fn one(&self, entry: &Entry, when: Option<&str>, line: Bounds<Pixels>) -> Vec<Part> {
        let (now, location) = (self.now, self.location);
        let (size, schedule, theme) = (&self.size, self.schedule, self.theme);
        let is_now = !entry.all_day && entry.start <= now && now < entry.end;
        let mut parts = Vec::new();
        if is_now {
            let tint = Rgba {
                a: TINT,
                ..theme.accent
            };
            let radius = theme.inner_radius.min(line.size.height / 2.);
            parts.push(Part::plate(line, tint, radius));
        }

        // 控えめな文字は、敷いた色の上では読みにくくなる。
        let ground = match is_now {
            true => theme.tinted(theme.accent, TINT),
            false => theme.tile,
        };
        let muted = theme.readable_on(theme.muted, ground);

        // 時刻の列。
        let times = Bounds::new(line.origin, size_of(size.time, line.size.height));
        match (entry.all_day, when) {
            (true, _) => parts.push(middle(
                times,
                Align::Right,
                text::events::all_day(),
                size.small,
                muted,
            )),
            (false, None) => {
                let (over, under) = halves(times, size);
                parts.push(middle(
                    over,
                    Align::Right,
                    clock(entry.start),
                    size.text,
                    theme.text,
                ));
                let end = clock(entry.end);
                parts.push(middle(under, Align::Right, end, size.small, muted));
            }
            (false, Some(day)) => {
                // 日を時刻の前に書き、終わりの時刻は省く。
                let (over, under) = halves(times, size);
                parts.push(middle(over, Align::Right, day, size.small, muted));
                let start = clock(entry.start);
                parts.push(middle(under, Align::Right, start, size.text, theme.text));
            }
        }

        // 色の縦線。
        let color = theme.visible(rgba(schedule.color(entry.calendar)));
        let inset = line.size.height * 0.18;
        let bar = Bounds::new(
            point(times.right() + size.gap, line.top() + inset),
            size_of(size.bar, line.size.height - inset * 2.),
        );
        parts.push(Part::fill(bar, color));

        // 「いま」の札。
        let left = bar.right() + size.gap;
        let mut right = line.right();
        if is_now {
            let badge = theme.face.width(text::events::now(), size.small);
            if left + badge * 3. < right {
                right -= badge;
                let at = Bounds::new(point(right, line.top()), size_of(badge, line.size.height));
                let accent = theme.readable_on(theme.accent, ground);
                let badge = middle(at, Align::Right, text::events::now(), size.small, accent);
                parts.push(badge.weight(theme.strong));
                right -= size.gap;
            }
        }

        // 題名と場所。
        let width = right - left;
        if width <= px(0.) {
            return parts;
        }
        let names = Bounds::new(point(left, line.top()), size_of(width, line.size.height));
        let place = location
            .then(|| entry.location.trim())
            .filter(|place| !place.is_empty());
        let title = match entry.all_day {
            true => (size.text * 0.9).max(MIN_TEXT),
            false => size.text,
        };
        match place {
            Some(place) if !entry.all_day => {
                let (over, under) = halves(names, size);
                parts.push(middle(
                    over,
                    Align::Left,
                    theme.face.clip(&entry.summary, title, width),
                    title,
                    theme.text,
                ));
                let place = theme.face.clip(place, size.small, width);
                parts.push(middle(under, Align::Left, place, size.small, muted));
            }
            _ => {
                let text = theme.face.clip(&entry.summary, title, width);
                parts.push(middle(names, Align::Left, text, title, theme.text));
            }
        }
        parts
    }
}

/// いちばん小さいとき。次の予定だけを出す。
fn next_one(
    days: &[Day<'_>],
    now: Stamp,
    today: Date,
    area: Bounds<Pixels>,
    schedule: &Schedule,
    theme: &Theme,
) -> Vec<Part> {
    // 時刻のある予定を先に選ぶ。終日しかなければ、それを出す。
    let all = || days.iter().flat_map(|day| &day.entries);
    let Some(entry) = all().find(|entry| !entry.all_day).or_else(|| all().next()) else {
        return Vec::new();
    };
    let is_now = !entry.all_day && entry.start <= now && now < entry.end;
    let big = (area.size.width * 0.17)
        .min(area.size.height * 0.28)
        .clamp(MIN_TEXT, px(48.));
    let small = (big * 0.37).clamp(MIN_TEXT, px(18.));
    let title = (big * 0.48).clamp(MIN_TEXT, px(22.));
    let head = if is_now {
        text::events::now()
    } else {
        text::events::next()
    };
    let when = match entry.start {
        start if entry.all_day => short(start.date, today),
        start => clock(start),
    };
    let left = match (is_now, entry.all_day) {
        (true, _) => text::events::left(span(now.minutes_until(entry.end))),
        (false, true) => String::new(),
        (false, _) if entry.start.date == today => {
            text::events::until(span(now.minutes_until(entry.start)))
        }
        (false, _) => format!("{} {}", short(entry.start.date, today), clock(entry.start)),
    };
    let name = entry.summary.clone();

    // 入る行だけを、上から順に残す。
    let mut rows = vec![
        (0, head.to_owned(), small * 1.3, small),
        (1, when, big * 1.2, big),
        (2, name, title * 1.35, title),
        (3, left, small * 1.4, small),
    ];
    rows.retain(|(_, text, _, _)| !text.is_empty());
    // 見出しと残りの時間は、幅に入らなければ省く。切ると読めない。
    rows.retain(|&(at, ref text, _, font)| {
        !matches!(at, 0 | 3) || theme.face.width(text, font) <= area.size.width
    });
    // 落とす順は、残りの時間、見出し、題名。時刻は必ず残す。
    for drop in [3, 0, 2] {
        let total: Pixels = rows.iter().map(|(_, _, height, _)| *height).sum();
        if total <= area.size.height {
            break;
        }
        rows.retain(|(at, _, _, _)| *at != drop);
    }
    let total: Pixels = rows.iter().map(|(_, _, height, _)| *height).sum();
    if total > area.size.height {
        return Vec::new();
    }

    let mut parts = Vec::new();
    let mut top = area.top() + (area.size.height - total) / 2.;
    for (at, text, height, font) in rows {
        let line = row(area, top, height);
        top += height;
        match at {
            // 見出しと、残りの時間。
            0 => parts.push(middle(line, Align::Left, text, font, theme.muted)),
            3 => {
                parts.push(middle(line, Align::Left, text, font, theme.accent).weight(theme.strong))
            }
            1 => {
                let text = theme.face.clip(&text, font, line.size.width);
                parts.push(middle(line, Align::Left, text, font, theme.text).weight(theme.strong));
            }
            // 題名には、色の縦線を付ける。
            _ => {
                let color = theme.visible(rgba(schedule.color(entry.calendar)));
                let bar_width = (font * 0.23).max(px(3.));
                let inset = height * 0.18;
                let bar = Bounds::new(
                    point(line.left(), line.top() + inset),
                    size_of(bar_width, height - inset * 2.),
                );
                let left = line.left() + bar_width + font * 0.45;
                let width = line.right() - left;
                if width <= px(0.) {
                    continue;
                }
                parts.push(Part::fill(bar, color));
                let names = Bounds::new(point(left, line.top()), size_of(width, height));
                let text = theme.face.clip(&text, font, width);
                parts.push(middle(names, Align::Left, text, font, theme.text));
            }
        }
    }
    parts
}

/// 日の見出し。「今日」「明日」と日付、それより先は日付だけ。
fn heading(date: Date, today: Date, line: Bounds<Pixels>, size: &Metrics, theme: &Theme) -> Part {
    let full = date.full();
    let text = match near(date, today) {
        Some(near) => text::events::heading(near, full),
        None => full,
    };
    let font = size
        .text
        .min(line.size.width / theme.face.width(&text, px(1.)).as_f32())
        .max(MIN_TEXT);
    let text = theme.face.clip(&text, font, line.size.width);
    Part::text(line, Align::Left, text, font, theme.text).weight(theme.strong)
}

/// 行の上半分と下半分。小さい方の文字が、下に来る。
fn halves(line: Bounds<Pixels>, size: &Metrics) -> (Bounds<Pixels>, Bounds<Pixels>) {
    let (over, under) = (size.text * 1.25, size.small * 1.25);
    let top = line.top() + (line.size.height - over - under) / 2.;
    let row = |top, height| Bounds::new(point(line.left(), top), size_of(line.size.width, height));
    (row(top, over), row(top + over, under))
}

/// 上下の中央に書く1行。
fn middle(
    bounds: Bounds<Pixels>,
    align: Align,
    text: impl Into<String>,
    font: Pixels,
    color: Rgba,
) -> Part {
    Part::text(bounds, align, text, font, color)
}

fn row(area: Bounds<Pixels>, top: Pixels, height: Pixels) -> Bounds<Pixels> {
    Bounds::new(point(area.left(), top), size_of(area.size.width, height))
}

fn size_of(width: Pixels, height: Pixels) -> Size<Pixels> {
    size(width, height)
}

fn rgba(color: crate::config::Rgb) -> Rgba {
    gpui::rgb(color.0)
}

fn stamp(time: LocalTime) -> Stamp {
    Stamp::new(
        time.date,
        u16::from(time.hour) * 60 + u16::from(time.minute),
    )
}

/// `14:00` の形。予定の列は狭いので、午前と午後には分けない。
fn clock(at: Stamp) -> String {
    format!("{}:{:02}", at.hour(), at.minute_of_hour())
}

/// 「今日」「明日」。それより先は `None`。
fn near(date: Date, today: Date) -> Option<&'static str> {
    if date == today {
        Some(text::events::today())
    } else if date == today.next() {
        Some(text::events::tomorrow())
    } else {
        None
    }
}

/// 短く書く日。「明日」か「12/24」。
fn short(date: Date, today: Date) -> String {
    match near(date, today) {
        Some(near) => near.to_owned(),
        None => date.short(),
    }
}

/// 「1 時間 40 分」の形。
fn span(minutes: u32) -> String {
    match (minutes / 60, minutes % 60) {
        (0, minutes) => text::date::minutes(minutes),
        (hours, 0) => text::date::hours(hours),
        (hours, minutes) => text::date::hours_minutes(hours, minutes),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::part::tests::{check, texts, themes, tiles},
        *,
    };
    use crate::{config::Rgb, events::Agenda, platform::clock::HourStyle, theme::Theme};

    /// 12列6行のダッシュボードの、4×4 のタイル。
    const LARGE: Size<Pixels> = size(px(621.), px(615.));
    /// ドックの1段、4×2。
    const STRIP: Size<Pixels> = size(px(621.), px(208.));
    /// ドックの 2×2。
    const SMALL: Size<Pixels> = size(px(305.), px(208.));

    fn at(day: u8, hour: u8, minute: u8) -> LocalTime {
        LocalTime {
            date: Date::new(2026, 12, day),
            hour,
            minute,
            second: 0,
            style: HourStyle {
                halves: false,
                padded: false,
            },
            week_start: 0,
        }
    }

    fn mark(day: u8, minute: u16) -> Stamp {
        Stamp::new(Date::new(2026, 12, day), minute)
    }

    fn entry(day: u8, from: u16, to: u16, summary: &str, place: &str, calendar: usize) -> Entry {
        Entry {
            start: mark(day, from),
            end: mark(day, to),
            all_day: false,
            summary: summary.into(),
            location: place.into(),
            calendar,
        }
    }

    fn all_day(from: u8, to: u8, summary: &str, calendar: usize) -> Entry {
        Entry {
            start: mark(from, 0),
            end: mark(to, 0),
            all_day: true,
            summary: summary.into(),
            location: String::new(),
            calendar,
        }
    }

    /// 見本（`S/p38/mock/board.png`）と同じ予定。
    fn board() -> Schedule {
        let entries = vec![
            all_day(22, 23, "資源ごみの日", 1),
            entry(22, 14 * 60, 15 * 60, "進捗の確認", "オンライン", 0),
            entry(22, 16 * 60, 17 * 60, "企画の打ち合わせ", "会議室 A", 0),
            entry(22, 19 * 60 + 30, 20 * 60, "歯医者", "", 2),
            entry(23, 10 * 60, 11 * 60, "週次の定例", "オンライン", 0),
            entry(24, 18 * 60, 21 * 60, "家族と夕食", "", 2),
            all_day(25, 26, "燃えるごみの日", 1),
            entry(25, 13 * 60, 15 * 60, "年末の振り返り", "会議室 B", 0),
        ];
        let colors = vec![Rgb(0x5b9dff), Rgb(0x2dd4bf), Rgb(0xf472b6)];
        Schedule::of(Agenda::new(entries), colors, State::Ready)
    }

    fn empty(state: State, calendars: usize) -> Schedule {
        let colors = (0..calendars).map(crate::config::calendar_color).collect();
        Schedule::of(Agenda::default(), colors, state)
    }

    fn shown(schedule: &Schedule, time: LocalTime, tile: Size<Pixels>) -> Vec<String> {
        let theme = Theme::default();
        let parts = parts(time, schedule, true, tile, &theme);
        check(&parts, tile, &theme);
        texts(&parts).into_iter().map(String::from).collect()
    }

    #[test]
    fn a_large_tile_shows_a_heading_for_every_day() {
        let lines = shown(&board(), at(22, 14, 20), LARGE);
        assert_eq!(lines[0], "今日　12月22日（火）");
        assert!(lines.contains(&"明日　12月23日（水）".to_owned()));
        assert!(lines.contains(&"12月24日（木）".to_owned()));
        assert!(lines.contains(&"終日".to_owned()));
        assert!(lines.contains(&"資源ごみの日".to_owned()));
        assert!(lines.contains(&"オンライン".to_owned()), "場所も出る");
    }

    #[test]
    fn the_event_that_is_running_is_marked_now() {
        let board = board();
        let lines = shown(&board, at(22, 14, 20), LARGE);
        assert!(lines.contains(&"いま".to_owned()));
        // 終わった予定は消える。
        let later = shown(&board, at(22, 17, 30), LARGE);
        assert!(!later.contains(&"進捗の確認".to_owned()));
        assert!(!later.contains(&"いま".to_owned()));
        assert!(later.contains(&"歯医者".to_owned()));
    }

    #[test]
    fn a_strip_leaves_out_the_headings_and_marks_the_other_days() {
        let lines = shown(&board(), at(22, 14, 20), STRIP);
        assert!(!lines.iter().any(|line| line.contains("12月22日")));
        // 終日の予定が先に来て、そのあとに時刻の予定が続く。
        assert_eq!(lines[0], "終日");
        assert_eq!(lines[1], "資源ごみの日");
        assert!(lines.contains(&"14:00".to_owned()));
        assert!(lines.contains(&"進捗の確認".to_owned()));
        // 入りきらない分は、後ろから省く。
        assert!(!lines.contains(&"年末の振り返り".to_owned()));
        // 明日以降には、日を付ける。
        // 今日の終日の予定が終わるまでは、それが先に残る。
        let tomorrow = shown(&board(), at(22, 21, 0), STRIP);
        let at = |text: &str| tomorrow.iter().position(|line| line == text);
        assert_eq!(at("明日").map(|at| at + 1), at("10:00"));
        assert!(at("明日") < at("週次の定例"));
    }

    #[test]
    fn a_strip_keeps_a_few_events_in_the_middle() {
        for count in 1..=3 {
            let entries = (0..count).map(|index| {
                let start = 16 * 60 + index * 60;
                entry(22, start, start + 30, "打ち合わせ", "", 0)
            });
            let entries = Agenda::new(entries.collect());
            let schedule = Schedule::of(entries, vec![Rgb(0x5b9dff)], State::Ready);
            let theme = Theme::default();
            let parts = parts(at(22, 14, 20), &schedule, true, STRIP, &theme);
            // 行の高さいっぱいに引く、色の縦線。
            let lines = parts
                .iter()
                .filter(|part| matches!(part.shape, Shape::Fill(_)));
            let lines: Vec<_> = lines.map(|part| part.bounds).collect();
            assert_eq!(lines.len(), usize::from(count));
            let middle = (lines[0].top() + lines[lines.len() - 1].bottom()) / 2.;
            assert!(
                (middle - STRIP.height / 2.).abs() < px(0.1),
                "{count} 件で {middle}"
            );
        }
    }

    #[test]
    fn the_smallest_tile_shows_only_the_next_event() {
        let lines = shown(&board(), at(22, 14, 20), SMALL);
        assert_eq!(lines, ["いま", "14:00", "進捗の確認", "あと 40 分"]);
        let next = shown(&board(), at(22, 15, 20), SMALL);
        assert_eq!(
            next,
            ["次の予定", "16:00", "企画の打ち合わせ", "あと 40 分"]
        );
        let far = shown(&board(), at(22, 20, 30), SMALL);
        assert_eq!(far, ["次の予定", "10:00", "週次の定例", "明日 10:00"]);
    }

    #[test]
    fn the_remaining_time_is_written_in_hours_and_minutes() {
        for (minutes, expected) in [
            (0, "0 分"),
            (40, "40 分"),
            (59, "59 分"),
            (60, "1 時間"),
            (100, "1 時間 40 分"),
            (1500, "25 時間"),
        ] {
            assert_eq!(span(minutes), expected, "{minutes}");
        }
        let lines = shown(&board(), at(22, 14, 20), SMALL);
        assert!(lines.contains(&"あと 40 分".to_owned()));
    }

    #[test]
    fn each_state_has_its_own_line() {
        for (state, calendars, expected) in [
            (State::Loading, 1, "読み込んでいます"),
            (State::Failed, 1, "予定を読み込めません"),
            (State::Ready, 1, "この先 1 か月の予定はありません"),
        ] {
            let schedule = empty(state, calendars);
            for tile in [LARGE, STRIP, SMALL] {
                let lines = shown(&schedule, at(22, 14, 20), tile);
                assert_eq!(lines, [expected], "{state:?} {tile:?}");
            }
        }
    }

    #[test]
    fn tile_without_a_calendar_tells_what_it_is_and_what_to_do() {
        let schedule = empty(State::Missing, 0);
        let lines = shown(&schedule, at(22, 14, 20), LARGE);
        assert_eq!(lines, ["予定", text::events::missing()[0]]);
        let lines = shown(&schedule, at(22, 14, 20), SMALL);
        assert!(text::events::missing().contains(&&*lines.last().unwrap().clone()));
    }

    #[test]
    fn the_time_it_was_last_read_is_added_only_when_it_is_old() {
        let mut parts = Vec::new();
        for minutes in [30, 90] {
            let schedule = {
                let entries = vec![entry(22, 16 * 60, 17 * 60, "打ち合わせ", "", 0)];
                let mut schedule =
                    Schedule::of(Agenda::new(entries), vec![Rgb(0x5b9dff)], State::Failed);
                schedule.set_read_at(Some(mark(22, 14 * 60)));
                schedule
            };
            let time = at(22, 14 + minutes / 60, minutes % 60);
            parts.push(shown(&schedule, time, LARGE));
        }
        assert!(!parts[0].contains(&"14:00 に更新".to_owned()));
        assert!(parts[1].contains(&"14:00 に更新".to_owned()));
        assert!(
            parts[1].contains(&"打ち合わせ".to_owned()),
            "予定は出したまま"
        );
    }

    #[test]
    fn a_long_title_is_cut_with_an_ellipsis() {
        let long = "とても長い題名の打ち合わせ、関係者の全員が出ます、場所は未定";
        let entries = vec![entry(22, 16 * 60, 17 * 60, long, "", 0)];
        let schedule = Schedule::of(Agenda::new(entries), vec![Rgb(0x5b9dff)], State::Ready);
        for tile in [LARGE, STRIP, SMALL] {
            let lines = shown(&schedule, at(22, 14, 20), tile);
            assert!(lines.iter().any(|line| line.ends_with('…')), "{tile:?}");
            assert!(!lines.contains(&long.to_owned()), "{tile:?}");
        }
    }

    #[test]
    fn the_colors_of_the_calendars_stay_visible_on_a_white_palette() {
        use crate::config::{Colors, Look};
        let schedule = board();
        let theme = Theme::new(&Look {
            colors: Colors::White,
            ..Look::default()
        });
        let parts = parts(at(22, 14, 20), &schedule, true, LARGE, &theme);
        let bars: Vec<_> = parts
            .iter()
            .filter_map(|part| match part.shape {
                super::super::part::Shape::Fill(color) => Some(color),
                _ => None,
            })
            .collect();
        assert!(bars.len() >= 4, "予定ごとに1本");
        for bar in bars {
            assert_eq!(bar, theme.visible(bar), "すでに寄せてある");
        }
    }

    #[test]
    fn nothing_sticks_out_or_overlaps() {
        for theme in themes() {
            let boards = [board(), empty(State::Missing, 0), empty(State::Ready, 1)];
            for tile in tiles() {
                for schedule in &boards {
                    for location in [true, false] {
                        for time in [at(22, 14, 20), at(22, 23, 59), at(25, 13, 30)] {
                            let parts = parts(time, schedule, location, tile, &theme);
                            check(&parts, tile, &theme);
                        }
                    }
                }
            }
        }
    }
}
