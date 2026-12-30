//! 今月のカレンダー。

use gpui::{Bounds, Pixels, Rgba, Size, point, px, size};

use super::{
    part::{self, Align, MIN_TEXT, Part},
    schedule::Schedule,
};
use crate::{date::Date, holidays, platform::clock::LocalTime, text, theme::Theme};

const DAYS: u8 = 7;
/// 日付を並べる行の数の上限。
const MAX_WEEKS: u8 = 6;
/// 1日に出す点の数の上限。
const MAX_DOTS: usize = 3;

/// `holidays` は、祝日の色と名前を出すか。`events` は、予定のある日に点を出すか。
///
/// カレンダーが1本もなければ、点を出さず、点がなかったときと同じ所に日付を書く。
pub fn parts(
    time: LocalTime,
    holidays: bool,
    events: bool,
    schedule: &Schedule,
    tile: Size<Pixels>,
    theme: &Theme,
) -> Vec<Part> {
    let inner = part::inner(tile, theme);
    // 行の数は月によって違う。月が変わっても見せ方が変わらないように、いちばん多い月で決める。
    let cell = Month::cell(inner.size, MAX_WEEKS);
    // 数字の広い書体では、日付が今日の丸に収まる大きさまで。
    let fits = theme.face.width("28", MIN_TEXT) <= circle(cell);
    if cell.height >= px(18.) && cell.width >= px(24.) && fits {
        let dots = (events && schedule.calendars() > 0).then_some(schedule);
        month(time, holidays, dots, inner, theme)
    } else {
        // 今日だけの形では、点を出さない。
        today(time.date, holidays, inner, theme)
    }
}

/// `date` の祝日の名前。`shown` でなければ、祝日ではないものとする。
fn holiday(date: Date, shown: bool) -> Option<&'static str> {
    holidays::name(date).filter(|_| shown)
}

/// 月の日付を並べる表。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Month {
    /// 1日の前に空けるマスの数。
    blank: u8,
    weeks: u8,
}

impl Month {
    fn new(date: Date, week_start: u8) -> Self {
        let first = Date::new(date.year, date.month, 1).weekday();
        let blank = (first + DAYS - week_start) % DAYS;
        Self {
            blank,
            weeks: (blank + date.days_in_month()).div_ceil(DAYS),
        }
    }

    /// `area` に、年月と、曜日と、`weeks` 行の日付を並べたときの、1マスの大きさ。
    fn cell(area: Size<Pixels>, weeks: u8) -> Size<Pixels> {
        let rows = f32::from(weeks) + 1. + Self::head(area);
        size(area.width / f32::from(DAYS), area.height / rows)
    }

    /// 年月の行の高さ。1マスの高さに対する割合。
    fn head(area: Size<Pixels>) -> f32 {
        if area.height > px(250.) { 1.35 } else { 1.05 }
    }
}

/// 大きさが `cell` のマスに置く、今日の丸の直径。
fn circle(cell: Size<Pixels>) -> Pixels {
    (cell.width.min(cell.height) * 0.94).min(px(64.))
}

fn month(
    time: LocalTime,
    holidays: bool,
    dots: Option<&Schedule>,
    inner: Bounds<Pixels>,
    theme: &Theme,
) -> Vec<Part> {
    let (date, area) = (time.date, inner.size);
    let month = Month::new(date, time.week_start);
    let cell = Month::cell(area, month.weeks);
    let text = (cell.height * 0.5)
        .min(cell.width * 0.42)
        .clamp(MIN_TEXT, px(30.));
    let head = size(area.width, cell.height * Month::head(area));

    // 左右の端の列の数字を、ほかのウィジェットの文字と同じく、`inner` の縁にそろえる。数字はマスの中央に
    // 書くので、マスは、縁の余白へはみ出す。
    let number = theme.face.width("28", text);
    let step = size((area.width - number) / f32::from(DAYS - 1), cell.height);
    let spill = ((step.width - number) / 2.).min(inner.left());
    let shown = size(number + spill * 2., step.height);

    let name = text::date::year_month(date.year, date.month_name());
    let title = (head.height * 0.62)
        .min(head.width / theme.face.width(&name, px(1.)).as_f32())
        .clamp(MIN_TEXT, px(30.));
    let line = Bounds::new(
        inner.origin,
        size(theme.face.width(&name, title), head.height),
    );
    let mut parts =
        vec![Part::text(line, Align::Left, name, title, theme.text).weight(theme.strong)];
    if let Some(holiday) = holiday(date, holidays) {
        let needed = theme.face.width(holiday, text);
        let left = inner.right() - needed;
        if left >= line.right() + text {
            let shift = theme.face.baseline_shift(title, text);
            // 行の下の端はそのままにして、中央だけを `shift` 下げる。
            let line = Bounds::new(
                point(left, inner.top() + shift * 2.),
                size(needed, head.height - shift * 2.),
            );
            parts.push(Part::text(line, Align::Right, holiday, text, theme.holiday));
        }
    }

    let top = inner.origin + point(-spill, head.height);
    let place = |column: u8, row: u8| {
        let shift = point(step.width * f32::from(column), step.height * f32::from(row));
        Bounds::new(top + shift, shown)
    };
    parts.extend((0..DAYS).map(|column| {
        let weekday = (time.week_start + column) % DAYS;
        let color = match weekday {
            0 => theme.holiday,
            6 => theme.saturday,
            _ => theme.muted,
        };
        let name = text::date::narrow_weekdays()[usize::from(weekday)];
        let size = (text * 0.85).max(MIN_TEXT);
        Part::text(place(column, 0), Align::Center, name, size, color)
    }));
    // 今日の丸と、点を置く場所。点を出すときは、丸の中を数字と点で分ける。
    let side = circle(cell);
    let face = |place: Bounds<Pixels>| Bounds::centered_at(place.center(), size(side, side));
    let dot_row = side * 0.28;
    for day in 1..=date.days_in_month() {
        let index = month.blank + day - 1;
        let place = place(index % DAYS, index / DAYS + 1);
        let this = Date { day, ..date };
        let is_today = this == date;
        let (numbers, below) = match dots {
            None => (place, None),
            Some(_) => {
                let face = face(place);
                let rest = Bounds::new(face.origin, size(side, side - dot_row));
                let under = Bounds::new(
                    point(face.left(), face.bottom() - dot_row),
                    size(side, dot_row),
                );
                (rest, Some(under))
            }
        };
        let number = |color| Part::text(numbers, Align::Center, day.to_string(), text, color);
        if is_today {
            parts.push(Part::fill(face(place), theme.accent));
            parts.push(number(theme.on_accent).weight(theme.heavy));
        } else {
            parts.push(number(color(this, holidays, theme)));
        }
        if let (Some(schedule), Some(under)) = (dots, below) {
            let on_today = is_today.then_some(theme.on_accent);
            parts.extend(marks(schedule, this, under, on_today, theme));
        }
    }
    parts
}

/// `date` の下に並べる、カレンダーの色の点。左から最大3つ。
fn marks(
    schedule: &Schedule,
    date: Date,
    under: Bounds<Pixels>,
    on_today: Option<Rgba>,
    theme: &Theme,
) -> Vec<Part> {
    let found = schedule.agenda().marks(date);
    let shown = &found[..found.len().min(MAX_DOTS)];
    if shown.is_empty() {
        return Vec::new();
    }
    let dot = under.size.height * 0.42;
    let gap = dot * 0.6;
    let width = dot * shown.len() as f32 + gap * (shown.len() - 1) as f32;
    let mut left = under.center().x - width / 2.;
    let top = under.center().y - dot / 2.;
    shown
        .iter()
        .map(|&calendar| {
            // 今日の丸の上では、丸と同じ文字の色にする。カレンダーの色では読めない。
            let color =
                on_today.unwrap_or_else(|| theme.visible(gpui::rgb(schedule.color(calendar).0)));
            let bounds = Bounds::new(point(left, top), size(dot, dot));
            left += dot + gap;
            Part::fill(bounds, color)
        })
        .collect()
}

/// 月を並べられないほど小さいときの、今日だけの見せ方。
fn today(date: Date, holidays: bool, inner: Bounds<Pixels>, theme: &Theme) -> Vec<Part> {
    let area = inner.size;
    let weekday = date.long_weekday_name();
    let size_of = |caption: &str| {
        let fit = area.width / theme.face.width(caption, px(1.));
        (area.height * 0.2).clamp(MIN_TEXT, px(24.)).min(px(fit))
    };
    let with_month = text::date::month_weekday(date.month_name(), weekday);
    let mut captions = [with_month, weekday.to_owned()].into_iter();
    let caption = captions
        .find(|caption| size_of(caption) >= MIN_TEXT)
        .unwrap_or_else(|| date.weekday_name().to_owned());
    let small = size_of(&caption);
    let line = small * 1.35;
    let rest = area.height - line;
    let number = date.day.to_string();
    let large = rest
        .min(area.width / theme.face.width("28", px(1.)).as_f32())
        .min(px(200.));
    let top = inner.top() + (rest - large) / 2.;
    let row = |top: Pixels, height| Bounds::new(point(inner.left(), top), size(area.width, height));
    vec![
        Part::text(row(top, line), Align::Center, caption, small, theme.muted),
        Part::text(
            row(top + line, large),
            Align::Center,
            number,
            large,
            color(date, holidays, theme),
        )
        .weight(theme.strong),
    ]
}

/// 日付の数字の色。
fn color(date: Date, holidays: bool, theme: &Theme) -> Rgba {
    match date.weekday() {
        _ if holiday(date, holidays).is_some() => theme.holiday,
        0 => theme.holiday,
        6 => theme.saturday,
        _ => theme.text,
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use super::super::schedule::State;
    use super::{
        super::part::{
            Shape,
            tests::{check, texts, themes, tiles},
        },
        *,
    };
    use crate::{
        config::Rgb,
        events::{Agenda, Entry, Stamp},
        platform::clock::HourStyle,
    };

    const SUNDAY: u8 = 0;
    const MONDAY: u8 = 1;

    /// カレンダーが1本もないときの中身。点は出ない。
    fn parts(time: LocalTime, holidays: bool, tile: Size<Pixels>, theme: &Theme) -> Vec<Part> {
        super::parts(time, holidays, true, &Schedule::default(), tile, theme)
    }

    /// 2026年12月の、`days` の日に予定があるカレンダー。`days` は (日, カレンダーの番号)。
    fn schedule(days: &[(u8, usize)], calendars: usize) -> Schedule {
        let entry = |&(day, calendar): &(u8, usize)| Entry {
            start: Stamp::new(Date::new(2026, 12, day), 10 * 60),
            end: Stamp::new(Date::new(2026, 12, day), 11 * 60),
            all_day: false,
            summary: "予定".into(),
            location: String::new(),
            calendar,
        };
        let colors = (0..calendars)
            .map(crate::config::calendar_color)
            .collect::<Vec<Rgb>>();
        Schedule::of(
            Agenda::new(days.iter().map(entry).collect()),
            colors,
            State::Ready,
        )
    }

    fn on(year: u16, month: u8, day: u8, week_start: u8) -> LocalTime {
        LocalTime {
            date: Date::new(year, month, day),
            hour: 0,
            minute: 0,
            second: 0,
            style: HourStyle {
                halves: false,
                padded: false,
            },
            week_start,
        }
    }

    /// 12列6行のダッシュボードの、4×4 のタイル。
    const LARGE: Size<Pixels> = size(px(621.), px(615.));

    /// 日付はマスの中央に書くので、マスの中心から、数字の幅の半分だけ離れた所が端になる。
    #[test]
    fn digits_of_the_outer_columns_touch_the_edges_of_the_contents() {
        for theme in themes() {
            for (width, height) in [(305., 208.), (463., 208.), (621., 535.), (938., 398.)] {
                let tile = size(px(width), px(height));
                let inner = part::inner(tile, &theme);
                let parts = parts(on(2026, 12, 24, 0), false, tile, &theme);
                let digits = |day: &str| {
                    let found = parts.iter().find_map(|part| match &part.shape {
                        Shape::Text { text, size, .. } if text == day => Some((part, *size)),
                        _ => None,
                    });
                    let (part, size) = found.unwrap();
                    (part.bounds.center().x, theme.face.width("28", size) / 2.)
                };
                // 2026年12月の、日曜と土曜。
                let ((first, half), (last, _)) = (digits("20"), digits("26"));
                assert!((first - half - inner.left()).abs() < px(0.1), "{tile:?}");
                assert!((last + half - inner.right()).abs() < px(0.1), "{tile:?}");
            }
        }
    }

    #[test]
    fn month_starts_under_its_weekday_and_takes_only_the_weeks_it_needs() {
        for ((year, month), week_start, blank, weeks) in [
            ((2026, 12), SUNDAY, 2, 5),
            ((2026, 12), MONDAY, 1, 5),
            // 日曜に始まる28日の月は、日曜始まりなら4行で足りる。
            ((2026, 2), SUNDAY, 0, 4),
            ((2026, 2), MONDAY, 6, 5),
            // 閏年の2月。
            ((2024, 2), SUNDAY, 4, 5),
            ((2032, 2), SUNDAY, 0, 5),
            ((2026, 5), SUNDAY, 5, 6),
            ((2026, 8), SUNDAY, 6, 6),
            ((2026, 11), MONDAY, 6, 6),
            ((2027, 1), SUNDAY, 5, 6),
        ] {
            let month = Month::new(Date::new(year, month, 15), week_start);
            assert_eq!(month, Month { blank, weeks }, "{year}-{month:?}");
        }
    }

    #[test]
    fn weekdays_start_on_the_chosen_day() {
        let weekdays = |week_start| {
            let parts = parts(on(2026, 12, 20, week_start), true, LARGE, &Theme::default());
            texts(&parts)[1..8].concat()
        };
        assert_eq!(weekdays(SUNDAY), "日月火水木金土");
        assert_eq!(weekdays(MONDAY), "月火水木金土日");
    }

    #[test]
    fn every_day_of_the_month_is_shown_once() {
        for (year, month, last) in [(2024, 2, 29), (2026, 2, 28), (2026, 12, 31), (2026, 4, 30)] {
            let parts = parts(on(year, month, 1, SUNDAY), true, LARGE, &Theme::default());
            // どの月も1日は祝日でないので、前にあるのは、年月と曜日だけ。
            let days: Vec<_> = texts(&parts)[8..].iter().map(|day| day.parse()).collect();
            assert_eq!(days, (1..=last).map(Ok).collect::<Vec<_>>());
        }
    }

    /// `parts` の中の、`text` の色。
    fn color_of(parts: &[Part], text: &str) -> Rgba {
        let color = |part: &Part| match &part.shape {
            Shape::Text {
                text: found, color, ..
            } if found == text => Some(*color),
            _ => None,
        };
        parts.iter().find_map(color).unwrap()
    }

    #[test]
    fn colors_tell_the_kind_of_the_day() {
        let theme = Theme::default();
        let parts = parts(on(2026, 9, 10, SUNDAY), true, LARGE, &theme);
        for (day, expected) in [
            ("日", theme.holiday),
            ("月", theme.muted),
            ("土", theme.saturday),
            ("10", theme.on_accent),
            ("11", theme.text),
            ("12", theme.saturday),
            ("13", theme.holiday),
            // 敬老の日、国民の休日、秋分の日。
            ("21", theme.holiday),
            ("22", theme.holiday),
            ("23", theme.holiday),
        ] {
            assert_eq!(color_of(&parts, day), expected, "{day}");
        }
        let circles: Vec<_> = parts
            .iter()
            .filter(|part| part.shape == Shape::Fill(theme.accent))
            .collect();
        let [circle] = circles[..] else {
            panic!("今日の丸は1つ");
        };
        let today = parts
            .iter()
            .find(|part| matches!(&part.shape, Shape::Text { text, .. } if text == "10"));
        assert!((circle.bounds.center() - today.unwrap().bounds.center()).magnitude() < 0.01);
    }

    #[test]
    fn name_of_the_holiday_is_shown_only_today_and_where_it_fits() {
        let theme = Theme::default();
        let name = |day, tile| {
            let parts = parts(on(2026, 5, day, SUNDAY), true, tile, &theme);
            texts(&parts).contains(&"こどもの日")
        };
        assert!(name(5, LARGE));
        assert!(!name(4, LARGE));
        // ドックの 2×2 のタイル。
        assert!(name(5, size(px(305.), px(208.))));
        assert!(!name(5, size(px(200.), px(300.))));
    }

    #[test]
    fn holidays_can_be_hidden() {
        let theme = Theme::default();
        let hidden = |day, tile| parts(on(2026, 5, day, SUNDAY), false, tile, &theme);
        let month = hidden(5, LARGE);
        assert!(!texts(&month).contains(&"こどもの日"));
        // 4日はみどりの日。3日は、日曜でもある。
        assert_eq!(color_of(&month, "4"), theme.text);
        assert_eq!(color_of(&month, "3"), theme.holiday);
        let small = size(px(64.), px(64.));
        assert_eq!(color_of(&hidden(5, small), "5"), theme.text);
        assert_eq!(color_of(&hidden(3, small), "3"), theme.holiday);
    }

    #[test]
    fn small_tiles_show_only_today() {
        let theme = Theme::default();
        let shown = |width, height| {
            let parts = parts(
                on(2026, 12, 20, SUNDAY),
                true,
                size(px(width), px(height)),
                &theme,
            );
            texts(&parts)
                .into_iter()
                .map(String::from)
                .collect::<Vec<_>>()
        };
        assert_eq!(shown(305., 98.), ["12月 日曜日", "20"]);
        assert_eq!(shown(146., 208.), ["12月 日曜日", "20"]);
        assert_eq!(shown(64., 64.), ["日曜日", "20"]);
    }

    /// 丸の中にある点を、左から並べて返す。
    fn dots(parts: &[Part]) -> Vec<Rgba> {
        let mut found: Vec<_> = parts
            .iter()
            // 点は小さい丸。今日の丸は、これよりずっと大きい。
            .filter(|part| part.bounds.size.width < px(20.))
            .filter_map(|part| match part.shape {
                Shape::Fill(color) => Some((part.bounds.origin.y, part.bounds.origin.x, color)),
                _ => None,
            })
            .collect();
        let key = |&(y, x, _): &(Pixels, Pixels, Rgba)| (y.as_f32() * 10_000. + x.as_f32()) as i64;
        found.sort_by_key(key);
        found.into_iter().map(|(_, _, color)| color).collect()
    }

    #[test]
    fn a_day_with_events_gets_one_dot_for_each_calendar() {
        let theme = Theme::default();
        let schedule = schedule(&[(3, 0), (3, 2), (4, 1)], 3);
        let parts = super::parts(
            on(2026, 12, 22, SUNDAY),
            true,
            true,
            &schedule,
            LARGE,
            &theme,
        );
        check(&parts, LARGE, &theme);
        let color = |index| theme.visible(gpui::rgb(crate::config::calendar_color(index).0));
        // 3日は2本、4日は1本。並び順の色で、左から。
        assert_eq!(dots(&parts), [color(0), color(2), color(1)]);
    }

    #[test]
    fn at_most_three_dots_are_shown_and_today_wears_the_color_of_the_circle() {
        let theme = Theme::default();
        let many: Vec<_> = (0..6).map(|calendar| (22, calendar)).collect();
        let schedule = schedule(&many, 6);
        let parts = super::parts(
            on(2026, 12, 22, SUNDAY),
            true,
            true,
            &schedule,
            LARGE,
            &theme,
        );
        check(&parts, LARGE, &theme);
        assert_eq!(dots(&parts), [theme.on_accent; 3]);
    }

    /// カレンダーがなければ、点を出さず、日付の場所も変えない。
    #[test]
    fn a_calendar_without_feeds_looks_exactly_as_before() {
        let theme = Theme::default();
        let empty = Schedule::default();
        // 予定はあるが、タイルの項目を切っている形も同じ。
        let off = schedule(&[(3, 0), (22, 1)], 2);
        for tile in tiles() {
            let plain = super::parts(on(2026, 12, 22, SUNDAY), true, true, &empty, tile, &theme);
            let without = super::parts(on(2026, 12, 22, SUNDAY), true, false, &off, tile, &theme);
            assert_eq!(plain, without, "{tile:?}");
        }
    }

    /// 今日だけの形では、点を出さない。
    #[test]
    fn the_smallest_calendar_has_no_dots() {
        let theme = Theme::default();
        let schedule = schedule(&[(20, 0), (20, 1)], 2);
        for tile in [size(px(305.), px(98.)), size(px(64.), px(64.))] {
            let parts = super::parts(
                on(2026, 12, 20, SUNDAY),
                true,
                true,
                &schedule,
                tile,
                &theme,
            );
            check(&parts, tile, &theme);
            assert!(dots(&parts).is_empty(), "{tile:?}");
        }
    }

    #[test]
    fn dots_never_stick_out_or_overlap() {
        let check_all = |(year, month, day)| {
            let many: Vec<_> = (1..=31)
                .flat_map(|day| (0..3).map(move |c| (day, c)))
                .collect();
            let schedule = schedule(&many, 3);
            let time = on(year, month, day, SUNDAY);
            for theme in themes() {
                for tile in tiles() {
                    let parts = super::parts(time, true, true, &schedule, tile, &theme);
                    assert!(!parts.is_empty());
                    check(&parts, tile, &theme);
                }
            }
        };
        // 部品がいちばん多く、時間がかかる。言語はスレッドごとなので、月ごとに同時に動かせる。
        thread::scope(|scope| {
            for date in [(2026, 12, 20), (2026, 5, 31), (2026, 2, 11)] {
                scope.spawn(move || check_all(date));
            }
        });
    }

    /// 厚さ 240 px のドックでは、6行の月も、ほかの月と同じように並べる。
    #[test]
    fn months_look_the_same_in_the_dock_all_year() {
        for month in 1..=12 {
            for week_start in [SUNDAY, MONDAY] {
                let tile = size(px(305.), px(208.));
                let parts = parts(
                    on(2026, month, 1, week_start),
                    true,
                    tile,
                    &Theme::default(),
                );
                assert!(parts.len() > 28, "{month}月");
            }
        }
    }

    #[test]
    fn nothing_sticks_out_or_overlaps() {
        for theme in themes() {
            for tile in tiles() {
                // 5行、6行、4行の月と、名前の長い祝日。
                for (year, month, day) in
                    [(2026, 12, 20), (2026, 5, 31), (2026, 2, 11), (2026, 11, 23)]
                {
                    let parts = parts(on(year, month, day, SUNDAY), true, tile, &theme);
                    assert!(!parts.is_empty());
                    check(&parts, tile, &theme);
                }
            }
        }
    }
}
