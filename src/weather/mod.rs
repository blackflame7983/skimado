//! Open-Meteo の天気と予報を読み解く。通信はしない。

pub mod place;

use serde::Deserialize;

use crate::{config::Spot, date::Date};

/// 天気を読む先を、利用者に見せる名前とページ。CC BY 4.0 なので、必ず出す。
pub const CREDIT: (&str, &str) = ("Open-Meteo.com", "https://open-meteo.com/");

/// 読む日数。今日を入れる。
const DAYS: usize = 7;

/// 空の様子。絵を描き分ける分だけに分ける。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sky {
    Clear,
    /// 晴れ時々曇り。
    Partly,
    Cloudy,
    Fog,
    Rain,
    Snow,
    Thunder,
}

impl Sky {
    /// WMO の天気の番号から決める。知らない番号なら `None`。
    fn of(code: u8) -> Option<Self> {
        Some(match code {
            0 | 1 => Self::Clear,
            2 => Self::Partly,
            3 => Self::Cloudy,
            45 | 48 => Self::Fog,
            51..=67 | 80..=82 => Self::Rain,
            71..=77 | 85 | 86 => Self::Snow,
            95..=99 => Self::Thunder,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Clear => "晴れ",
            Self::Partly => "晴れ時々曇り",
            Self::Cloudy => "曇り",
            Self::Fog => "霧",
            Self::Rain => "雨",
            Self::Snow => "雪",
            Self::Thunder => "雷雨",
        }
    }
}

/// 今の天気と、この先の予報。温度は摂氏。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Forecast {
    pub now: i32,
    pub sky: Sky,
    pub is_night: bool,
    /// 日付の順。
    pub days: Vec<Day>,
}

/// 1日の予報。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Day {
    pub date: Date,
    pub sky: Sky,
    pub high: i32,
    pub low: i32,
    /// 降水確率。%。
    pub rain: Option<u8>,
}

/// `spot` の天気を読む URL。
pub fn url(spot: &Spot) -> String {
    let [latitude, longitude] = spot.degrees();
    format!(
        "https://api.open-meteo.com/v1/forecast?latitude={latitude:.2}&longitude={longitude:.2}\
         &current=temperature_2m,weather_code,is_day\
         &daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max\
         &timezone=auto&forecast_days={DAYS}"
    )
}

#[derive(Deserialize)]
struct Answer {
    current: Current,
    daily: Daily,
}

#[derive(Deserialize)]
struct Current {
    temperature_2m: f64,
    weather_code: u8,
    is_day: u8,
}

/// どの並びも、`time` と同じ長さ。
#[derive(Deserialize)]
struct Daily {
    time: Vec<String>,
    weather_code: Vec<Option<u8>>,
    temperature_2m_max: Vec<Option<f64>>,
    temperature_2m_min: Vec<Option<f64>>,
    precipitation_probability_max: Vec<Option<f64>>,
}

/// 応答の本文を読む。天気の形でなければ `None`。欠けた日は飛ばす。
pub fn read(body: &str) -> Option<Forecast> {
    let Answer { current, daily } = serde_json::from_str(body).ok()?;
    let day = |index: usize| {
        Some(Day {
            date: date(&daily.time[index])?,
            sky: Sky::of((*daily.weather_code.get(index)?)?)?,
            high: degrees((*daily.temperature_2m_max.get(index)?)?),
            low: degrees((*daily.temperature_2m_min.get(index)?)?),
            rain: daily
                .precipitation_probability_max
                .get(index)
                .copied()
                .flatten()
                .map(|share| share.round().clamp(0., 100.) as u8),
        })
    };
    Some(Forecast {
        now: degrees(current.temperature_2m),
        sky: Sky::of(current.weather_code)?,
        is_night: current.is_day == 0,
        days: (0..daily.time.len()).filter_map(day).collect(),
    })
}

/// 小数は、横目で読むには細かい。
fn degrees(value: f64) -> i32 {
    value.round() as i32
}

/// `2026-12-28` の形。
fn date(text: &str) -> Option<Date> {
    let mut parts = text.split('-');
    let year = parts.next()?.parse().ok()?;
    let month = parts.next()?.parse().ok()?;
    let day = parts.next()?.parse().ok()?;
    let is_real = (1..=12).contains(&month)
        && (1..=Date::new(year, month, 1).days_in_month()).contains(&day)
        && parts.next().is_none();
    is_real.then(|| Date::new(year, month, day))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 本物の応答を、短くしたもの。
    const BODY: &str = r#"{"latitude":35.7,"longitude":139.75,"utc_offset_seconds":32400,
        "current_units":{"temperature_2m":"°C"},
        "current":{"time":"2026-12-28T12:00","interval":900,"temperature_2m":7.9,"weather_code":0,"is_day":1},
        "daily":{"time":["2026-12-28","2026-12-29","2026-12-30","2026-12-31"],
        "weather_code":[0,2,80,null],
        "temperature_2m_max":[10.2,10.9,-0.4,7.3],"temperature_2m_min":[0.5,2.7,-2.6,1.2],
        "precipitation_probability_max":[0,null,95,95]}}"#;

    #[test]
    fn answer_is_read_and_days_without_values_are_left_out() {
        let forecast = read(BODY).unwrap();
        assert_eq!(
            (forecast.now, forecast.sky, forecast.is_night),
            (8, Sky::Clear, false)
        );
        let day = |day, sky, high, low, rain| Day {
            date: Date::new(2026, 12, day),
            sky,
            high,
            low,
            rain,
        };
        assert_eq!(
            forecast.days,
            [
                day(28, Sky::Clear, 10, 1, Some(0)),
                day(29, Sky::Partly, 11, 3, None),
                day(30, Sky::Rain, 0, -3, Some(95)),
            ]
        );
    }

    #[test]
    fn other_answers_are_refused() {
        for body in [
            "",
            "{}",
            r#"{"error":true,"reason":"..."}"#,
            &BODY.replace("\"weather_code\":0,", "\"weather_code\":44,"),
        ] {
            assert_eq!(read(body), None, "{body}");
        }
        for text in ["2026-13-01", "2026-02-29", "2026-12", "2026-12-28-1", "x"] {
            assert_eq!(date(text), None, "{text}");
        }
    }

    #[test]
    fn only_the_rounded_place_is_sent() {
        let spot = Spot::new("横浜市", 35.44778, 139.6425).unwrap();
        let url = url(&spot);
        assert!(url.contains("latitude=35.45&longitude=139.64&"), "{url}");
        assert!(url.is_ascii() && !url.contains(' '), "{url}");
    }
}
