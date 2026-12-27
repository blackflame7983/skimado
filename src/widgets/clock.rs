//! 時刻と日付。

use gpui::{Bounds, Pixels, Size, point, px, size};

use super::part::{self, Align, MIN_TEXT, Part};
use crate::{date::WEEKDAYS, platform::clock::LocalTime, theme::Theme};

/// ふつうの書体で、いちばん幅の広い `04:44` の幅。文字の大きさに対する割合。
const TIME_WIDTH: f32 = 2.57;
/// 秒も書いた、`04:44:44` の幅。
const LONG_WIDTH: f32 = 3.98;
/// 行の高さ。これも、文字の大きさに対する割合。
const TIME_LINE: f32 = 1.05;
const DATE_LINE: f32 = 1.5;
const MIN_DATE: Pixels = px(13.);

/// `date` と `seconds` は、日付と秒を出すか。
pub fn parts(
    time: LocalTime,
    date: bool,
    seconds: bool,
    tile: Size<Pixels>,
    theme: &Theme,
) -> Vec<Part> {
    let inner = part::inner(tile, theme);
    let area = inner.size;
    let width = |text: &str, usual: f32| usual.max(theme.face.width(text, px(1.)).as_f32());
    let long = width("04:44:44", LONG_WIDTH);
    // 読めないほど小さくなるなら、秒を省く。
    let seconds = seconds && area.width >= MIN_TEXT * long;
    let width = if seconds {
        long
    } else {
        width("04:44", TIME_WIDTH)
    };
    let widest = (area.width / width).min(px(200.));
    let clock = widest.min(area.height * 0.62);
    let line = |bounds, size| match seconds {
        true => ticking(bounds, size, time, theme),
        false => vec![number(bounds, digits(time), size, theme)],
    };
    let date = captions(time, date).into_iter().find_map(|text| {
        let size = (clock * 0.26)
            .clamp(MIN_DATE, px(34.))
            .min(area.width / theme.face.width(&text, px(1.)).as_f32());
        let height = clock * TIME_LINE + size * DATE_LINE;
        (size >= MIN_DATE && height <= area.height).then_some((text, size))
    });
    let Some((text, caption)) = date else {
        // 日付の分も、時刻に使う。
        let clock = widest.min(area.height / TIME_LINE);
        return line(inner, clock);
    };
    let clock_line = clock * TIME_LINE;
    let date_line = caption * DATE_LINE;
    let top = inner.top() + (area.height - clock_line - date_line) / 2.;
    let row = |top, height| Bounds::new(point(inner.left(), top), size(area.width, height));
    let mut parts = line(row(top, clock_line), clock);
    parts.push(Part::text(
        row(top + clock_line, date_line),
        Align::Center,
        text,
        caption,
        theme.muted,
    ));
    parts
}

fn number(bounds: Bounds<Pixels>, text: String, size: Pixels, theme: &Theme) -> Part {
    Part::text(bounds, Align::Center, text, size, theme.text).weight(theme.strong)
}

/// 秒まで書いた時刻。
fn ticking(row: Bounds<Pixels>, font: Pixels, time: LocalTime, theme: &Theme) -> Vec<Part> {
    let text = format!("{}:{:02}", digits(time), time.second);
    part::ticking(row, &text, font, theme.text, theme)
}

/// `18:42` の形の時刻。午前か午後かは、`captions` に入れる。
fn digits(time: LocalTime) -> String {
    let hour = match (time.style.halves, time.hour % 12) {
        (false, _) => time.hour,
        (true, 0) => 12,
        (true, hour) => hour,
    };
    match time.style.padded {
        true => format!("{hour:02}:{:02}", time.minute),
        false => format!("{hour}:{:02}", time.minute),
    }
}

/// 時刻の下に書く文。入らなければ、次のものを使う。`shows_date` は、日付も書くか。
fn captions(time: LocalTime, shows_date: bool) -> Vec<String> {
    let date = time.date;
    let weekday = WEEKDAYS[usize::from(date.weekday())];
    let date = shows_date.then(|| format!("{}月{}日（{weekday}）", date.month, date.day));
    if !time.style.halves {
        return date.into_iter().collect();
    }
    // 日付を出さなくても、午前か午後かは、ほかではわからない。
    let half = if time.hour < 12 { "午前" } else { "午後" };
    let both = date.map(|date| format!("{date}{half}"));
    both.into_iter().chain([half.into()]).collect()
}

#[cfg(test)]
mod tests {
    use super::{
        super::part::tests::{check, texts, themes, tiles},
        *,
    };
    use crate::{date::Date, platform::clock::HourStyle};

    fn at(hour: u8, minute: u8, halves: bool, padded: bool) -> LocalTime {
        LocalTime {
            date: Date::new(2026, 12, 20),
            hour,
            minute,
            second: 7,
            style: HourStyle { halves, padded },
            week_start: 0,
        }
    }

    fn shown(time: LocalTime, width: f32, height: f32) -> Vec<String> {
        let tile = size(px(width), px(height));
        let parts = parts(time, true, false, tile, &Theme::default());
        texts(&parts).into_iter().map(String::from).collect()
    }

    #[test]
    fn time_is_written_as_chosen_in_windows() {
        for (hour, halves, padded, expected) in [
            (0, false, false, "0:05"),
            (0, false, true, "00:05"),
            (18, false, true, "18:05"),
            (0, true, false, "12:05"),
            (9, true, false, "9:05"),
            (9, true, true, "09:05"),
            (12, true, false, "12:05"),
            (18, true, true, "06:05"),
        ] {
            assert_eq!(digits(at(hour, 5, halves, padded)), expected);
        }
    }

    #[test]
    fn half_of_the_day_is_written_beside_the_date() {
        let shown = |hour, halves| shown(at(hour, 0, halves, false), 305., 208.);
        assert_eq!(shown(18, false), ["18:00", "12月20日（日）"]);
        assert_eq!(shown(11, true), ["11:00", "12月20日（日）午前"]);
        assert_eq!(shown(12, true), ["12:00", "12月20日（日）午後"]);
        assert_eq!(shown(0, true), ["12:00", "12月20日（日）午前"]);
    }

    #[test]
    fn small_tiles_drop_the_date_and_keep_the_time() {
        assert_eq!(
            shown(at(18, 42, false, false), 146., 98.),
            ["18:42", "12月20日（日）"]
        );
        assert_eq!(shown(at(18, 42, false, false), 98., 98.), ["18:42"]);
        assert_eq!(shown(at(18, 42, true, false), 98., 98.), ["6:42", "午後"]);
        assert_eq!(shown(at(18, 42, true, false), 64., 64.), ["6:42", "午後"]);
    }

    #[test]
    fn date_can_be_left_out_but_not_the_half_of_the_day() {
        let shown = |halves, seconds| {
            let tile = size(px(305.), px(208.));
            let time = at(18, 42, halves, false);
            let parts = parts(time, false, seconds, tile, &Theme::default());
            texts(&parts).concat()
        };
        assert_eq!(shown(false, false), "18:42");
        assert_eq!(shown(true, false), "6:42午後");
        assert_eq!(shown(false, true), "18:42:07");
        assert_eq!(shown(true, true), "6:42:07午後");
    }

    #[test]
    fn seconds_do_not_move_the_other_digits() {
        let places = |second| {
            let time = LocalTime {
                second,
                ..at(18, 42, false, false)
            };
            let tile = size(px(305.), px(208.));
            let parts = parts(time, true, true, tile, &Theme::default());
            parts.iter().map(|part| part.bounds).collect::<Vec<_>>()
        };
        assert_eq!(places(7), places(11));
        assert_eq!(places(7), places(44));
    }

    /// 見本の時刻は、幅の上限で決まる。フォントが違う分だけ、見本より小さい。
    #[test]
    fn time_grows_with_the_tile() {
        let digits = |width: f32, height: f32| {
            let tile = size(px(width), px(height));
            let time = at(18, 42, false, false);
            match &parts(time, true, false, tile, &Theme::default())[0].shape {
                part::Shape::Text { size, .. } => size.as_f32().round(),
                shape => panic!("{shape:?}"),
            }
        };
        assert_eq!(digits(621., 301.), 157.);
        assert_eq!(digits(305., 208.), 109.);
        assert_eq!(digits(146., 98.), 46.);
        assert_eq!(digits(1904., 900.), 200.);
    }

    #[test]
    fn nothing_sticks_out_or_overlaps() {
        for theme in themes() {
            for tile in tiles() {
                for time in [at(4, 44, false, true), at(22, 44, true, true)] {
                    for (date, seconds) in
                        [(true, false), (true, true), (false, false), (false, true)]
                    {
                        let parts = parts(time, date, seconds, tile, &theme);
                        assert!(!parts.is_empty());
                        check(&parts, tile, &theme);
                    }
                }
            }
        }
    }
}
