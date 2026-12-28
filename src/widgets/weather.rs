//! 今の天気と、この先の予報。

use gpui::{Bounds, Pixels, Rgba, Size, point, px, size};

use super::{
    forecast::{State, Weather},
    part::{self, Align, MIN_TEXT, Part},
    schedule::stamp,
};
use crate::{
    config::Kind,
    date::WEEKDAYS,
    platform::clock::LocalTime,
    theme::Theme,
    weather::{Day, Forecast},
};

/// 場所を選んでいないときの文。
const MISSING: [&str; 2] = ["押して、天気を見る場所を選ぶ", "押して設定する"];

/// この先の日を並べるのに要る、中身の大きさ。
const WIDE: Pixels = px(230.);
const TALL: Pixels = px(200.);
/// この先の1日の、いちばん狭い幅。
const COLUMN: Pixels = px(52.);
/// 今日の分に使う高さの割合。
const TODAY: f32 = 0.46;
/// 行の高さの、文字の大きさに対する割合。
const LINE: f32 = 1.4;
/// いちばん幅の広い気温。
const WIDEST: &str = "-20°";

pub fn parts(time: LocalTime, weather: &Weather, tile: Size<Pixels>, theme: &Theme) -> Vec<Part> {
    let inner = part::inner(tile, theme);
    let (forecast, place, since) = match weather.state(stamp(time)) {
        State::Missing => return part::setup(Kind::Weather, &MISSING, inner, theme),
        State::Loading => return part::note(&["読み込んでいます"], inner, theme),
        State::Failed => return part::note(&["天気を読めません", "読めません"], inner, theme),
        State::Ready {
            forecast,
            place,
            since,
        } => (forecast, place, since),
    };
    // 日付が変わっても、読み直すまでは、昨日からの予報が残っている。
    let today = forecast.days.iter().position(|day| day.date == time.date);
    let next = today.map_or(&[][..], |today| &forecast.days[today + 1..]);
    let shown = Shown {
        forecast,
        today: today.map(|today| &forecast.days[today]),
        place,
        since: since.map(|at| format!("{}:{:02} の天気", at.hour(), at.minute_of_hour())),
        theme,
    };
    let area = inner.size;
    if area.width < WIDE || area.height < TALL || next.is_empty() {
        return shown.today(inner);
    }
    let (mut above, mut below) = (inner, inner);
    above.size.height = area.height * TODAY;
    below.origin.y += above.size.height + theme.gap;
    below.size.height -= above.size.height + theme.gap;
    let mut parts = shown.today(above);
    parts.extend(columns(next, below, theme));
    parts
}

struct Shown<'a> {
    forecast: &'a Forecast,
    today: Option<&'a Day>,
    place: &'a str,
    /// 古くなったときの、読めた時刻。
    since: Option<String>,
    theme: &'a Theme,
}

impl Shown<'_> {
    /// 今の天気と、今日の予報。
    fn today(&self, area: Bounds<Pixels>) -> Vec<Part> {
        match area.size.width > area.size.height * 1.3 {
            true => self.beside(area),
            false => self.stacked(area),
        }
    }

    /// 絵、気温、今日の予報を、左から並べる。
    fn beside(&self, area: Bounds<Pixels>) -> Vec<Part> {
        let Size { width, height } = area.size;
        let gap = (height * 0.12).clamp(px(6.), px(20.));
        let per = self.per();
        let text = (height * 0.2).clamp(MIN_TEXT, px(18.));
        let line = text * LINE;
        // 絵の一辺は、気温の文字の 1.25 倍。
        let largest = (height * 0.62).min(px(72.));
        let font = |room: Pixels| largest.min((room - gap) / (per + 1.25));
        let used = |font: Pixels| font * (per + 1.25) + gap;
        // 半分に収めると、右に文を書ける。それで小さくなりすぎるなら、絵と気温だけにする。
        let half = font(width / 2.);
        let mut lines = match half < px(20.) {
            true => Vec::new(),
            false => self.lines(width - used(half) - gap, text),
        };
        let font = if lines.is_empty() { font(width) } else { half };
        let used = used(font);
        let (side, number) = (font * 1.25, font * per);
        lines.truncate((height / line) as usize);
        let widths = lines
            .iter()
            .map(|(words, _)| self.theme.face.width(words, text));
        let words = widths.fold(Pixels::ZERO, Pixels::max);
        let whole = match lines.is_empty() {
            true => used,
            false => used + gap + words,
        };
        let left = area.left() + (width - whole) / 2.;
        let middle = area.center().y;
        let picture = Bounds::new(point(left, middle - side / 2.), size(side, side));
        let row = Bounds::new(point(left + side + gap, area.top()), size(number, height));
        let mut parts = vec![self.now(picture), self.temperature(row, font)];
        let mut top = middle - line * lines.len() as f32 / 2.;
        for (words_of, color) in lines {
            let row = Bounds::new(point(left + used + gap, top), size(words, line));
            parts.push(Part::text(row, Align::Left, words_of, text, color));
            top += line;
        }
        parts
    }

    /// 絵、気温、今日の予報を、上から並べる。入らない行は省く。
    fn stacked(&self, area: Bounds<Pixels>) -> Vec<Part> {
        let Size { width, height } = area.size;
        let per = self.per();
        let text = (height * 0.09).clamp(MIN_TEXT, px(18.));
        let line = text * LINE;
        let mut lines = self.lines(width, text);
        // 絵と気温を、読めないほど小さくしない。
        let room = (height - px(64.)).max(Pixels::ZERO);
        lines.truncate((room / line) as usize);
        let rest = height - line * lines.len() as f32;
        let font = (rest * 0.4).min(px(72.)).min(width / per);
        let number = font * 1.2;
        let side = (rest - number).min(width).min(font * 1.5);
        let mut top = area.top() + (rest - number - side) / 2.;
        let mut row = |height| {
            let row = Bounds::new(point(area.left(), top), size(width, height));
            top += height;
            row
        };
        let picture = row(side);
        let corner = point(picture.center().x - side / 2., picture.top());
        let mut parts = vec![
            self.now(Bounds::new(corner, size(side, side))),
            self.temperature(row(number), font),
        ];
        for (words, color) in lines {
            parts.push(Part::text(row(line), Align::Center, words, text, color));
        }
        parts
    }

    fn now(&self, bounds: Bounds<Pixels>) -> Part {
        let Forecast { sky, is_night, .. } = *self.forecast;
        Part::sky(bounds, sky, is_night, self.theme.text, self.theme.accent)
    }

    /// 今の気温の幅の、文字の大きさに対する割合。1桁でも、2桁の幅を取る。
    fn per(&self) -> f32 {
        let now = format!("{}°", self.forecast.now);
        let widths = [now.as_str(), "20°"].map(|words| self.theme.face.width(words, px(1.)));
        widths[0].max(widths[1]).as_f32()
    }

    fn temperature(&self, row: Bounds<Pixels>, font: Pixels) -> Part {
        let now = format!("{}°", self.forecast.now);
        Part::text(row, Align::Center, now, font, self.theme.text).weight(self.theme.strong)
    }

    /// 添える文と色。大事な順。`width` に入らないものは、短い書き方にするか、省く。
    fn lines(&self, width: Pixels, text: Pixels) -> Vec<(String, Rgba)> {
        let theme = self.theme;
        let mut lines = Vec::new();
        // 古いことがわからないと、今の天気と取り違える。
        lines.extend(self.since.clone().map(|since| (vec![since], theme.text)));
        if let Some(Day {
            high, low, rain, ..
        }) = self.today
        {
            let long = format!("最高 {high}°  最低 {low}°");
            lines.push((vec![long, format!("{high}° / {low}°")], theme.muted));
            if let Some(rain) = *rain {
                let ways = vec![format!("降水 {rain}%"), format!("{rain}%")];
                lines.push((ways, rain_color(rain, theme)));
            }
        }
        lines.push((vec![self.forecast.sky.name().to_owned()], theme.muted));
        lines.push((vec![self.place.to_owned()], theme.muted));
        let fits = |line: &String| theme.face.width(line, text) <= width;
        lines
            .into_iter()
            .filter_map(|(ways, color)| Some((ways.into_iter().find(fits)?, color)))
            .collect()
    }
}

/// 傘が要りそうな降水確率は、目立たせる。
fn rain_color(rain: u8, theme: &Theme) -> Rgba {
    if rain >= 50 {
        theme.accent
    } else {
        theme.muted
    }
}

/// 明日から先を、1日1列で並べる。入らない日は、後ろから省く。
fn columns(days: &[Day], area: Bounds<Pixels>, theme: &Theme) -> Vec<Part> {
    let text = (area.size.height * 0.13).clamp(MIN_TEXT, px(18.));
    let widest = ["100%", WIDEST].map(|words| theme.face.width(words, text));
    let widest = widest.into_iter().fold(COLUMN, Pixels::max);
    let count = ((area.size.width / widest) as usize).clamp(1, days.len());
    let width = area.size.width / count as f32;
    let line = text * LINE;
    // 曜日、最高、最低、降水確率。絵に 24 px が残らなければ、後ろから省く。
    let lines = (((area.size.height - px(24.)) / line) as usize).clamp(1, 4);
    let rest = area.size.height - line * lines as f32;
    let side = rest.min(width * 0.7).min(px(64.));
    let top = area.top() + (rest - side) / 2.;
    let mut parts = Vec::new();
    for (index, day) in days.iter().take(count).enumerate() {
        let left = area.left() + width * index as f32;
        let row = |top| Bounds::new(point(left, top), size(width, line));
        let weekday = usize::from(day.date.weekday());
        let color = match weekday {
            0 => theme.holiday,
            6 => theme.saturday,
            _ => theme.muted,
        };
        let name = WEEKDAYS[weekday];
        parts.push(Part::text(row(top), Align::Center, name, text, color));
        let corner = point(left + (width - side) / 2., top + line);
        let picture = Bounds::new(corner, size(side, side));
        parts.push(Part::sky(picture, day.sky, false, theme.text, theme.accent));
        let rain = match day.rain {
            Some(rain) => (format!("{rain}%"), rain_color(rain, theme)),
            None => ("–".to_owned(), theme.muted),
        };
        let below = [
            (format!("{}°", day.high), theme.text),
            (format!("{}°", day.low), theme.muted),
            rain,
        ];
        let mut top = top + line + side;
        for (words, color) in below.into_iter().take(lines - 1) {
            parts.push(Part::text(row(top), Align::Center, words, text, color));
            top += line;
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::{
        super::{
            forecast::tests::{at, week},
            part::tests::{check, texts, themes, tiles},
        },
        *,
    };

    fn weather() -> Weather {
        Weather::of("さいたま市", week(), stamp(at(9, 0)))
    }

    fn shown(width: f32, height: f32, time: LocalTime) -> Vec<String> {
        let tile = size(px(width), px(height));
        let parts = parts(time, &weather(), tile, &Theme::default());
        texts(&parts).into_iter().map(String::from).collect()
    }

    #[test]
    fn everything_fits_in_any_tile() {
        let (weather, missing) = (weather(), Weather::default());
        let now = format!("{}°", week().now);
        for theme in themes() {
            for tile in tiles() {
                // 読めたばかりと、古くなったあと。
                for time in [at(9, 0), at(12, 0)] {
                    let parts = parts(time, &weather, tile, &theme);
                    assert!(texts(&parts).contains(&now.as_str()), "{tile:?}");
                    check(&parts, tile, &theme);
                }
                check(&parts(at(9, 0), &missing, tile, &theme), tile, &theme);
            }
        }
    }

    #[test]
    fn larger_tiles_tell_more() {
        assert_eq!(shown(74., 74., at(9, 0)).len(), 1);
        let dock = shown(300., 210., at(9, 0));
        assert!(dock.iter().any(|line| line.contains("-10°")), "{dock:?}");
        assert!(dock.iter().any(|line| line.contains("降水")), "{dock:?}");
        let board = shown(620., 420., at(9, 0));
        let days = |line: &&String| WEEKDAYS.contains(&line.as_str());
        assert_eq!(board.iter().filter(days).count(), week().days.len() - 1);
        assert!(board.contains(&"さいたま市".to_owned()), "{board:?}");
    }

    #[test]
    fn old_weather_is_told_with_its_time() {
        let old = shown(300., 210., at(12, 0));
        assert!(old.contains(&"9:00 の天気".to_owned()), "{old:?}");
        assert_eq!(shown(300., 210., at(15, 1)), ["読み込んでいます"]);
    }
}
