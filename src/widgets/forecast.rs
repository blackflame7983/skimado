//! 天気を読む時刻と、読めたものを持つ。通信は `Live` がする。
//!
//! ログには、場所の名前も座標も書かない。

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use super::schedule::stamp;
use crate::{
    config::Spot,
    events::Stamp,
    platform::{
        clock::LocalTime,
        http::{self, FetchError},
    },
    weather::{self, Forecast},
};

/// 読み直す間。
const EVERY: Duration = Duration::from_secs(30 * 60);
/// 失敗したあと、やり直すまでの間。続けて失敗すると、後ろのものになる。
const RETRY: [Duration; 3] = [
    Duration::from_secs(60),
    Duration::from_secs(5 * 60),
    Duration::from_secs(15 * 60),
];
/// 読んでいる途中でタイルが隠れたときに、読み直すまでの間。払って行き来しても、続けて読まない。
const AGAIN: Duration = Duration::from_secs(10);
/// 読めた時刻を添えるまでの時間。分。
const STALE: u32 = 60;
/// これより古いものは、もう出さない。分。
const EXPIRED: u32 = 6 * 60;

/// 天気の今の様子。見せる側は、これだけを読む。
#[derive(Debug, Clone, Default)]
pub struct Weather {
    /// 場所を選んでいなければ `None`。
    place: Option<Arc<str>>,
    /// 最後に読めたものと、その時刻。
    read: Option<(Arc<Forecast>, Stamp)>,
    is_failing: bool,
}

/// 今、出せるもの。
#[derive(Debug, PartialEq, Eq)]
pub enum State<'a> {
    /// 場所を選んでいない。
    Missing,
    Loading,
    Failed,
    /// `since` は、古くなったときの、読めた時刻。
    Ready {
        forecast: &'a Forecast,
        place: &'a str,
        since: Option<Stamp>,
    },
}

impl Weather {
    pub fn state(&self, now: Stamp) -> State<'_> {
        let Some(place) = &self.place else {
            return State::Missing;
        };
        let read = self.read.as_ref();
        let read = read.map(|(forecast, at)| (forecast, *at, at.minutes_until(now)));
        match read {
            Some((forecast, at, age)) if age <= EXPIRED => State::Ready {
                forecast,
                place,
                since: (age > STALE).then_some(at),
            },
            _ if self.is_failing => State::Failed,
            _ => State::Loading,
        }
    }

    pub fn is_missing(&self) -> bool {
        self.place.is_none()
    }

    #[cfg(test)]
    pub fn of(place: &str, forecast: Forecast, read_at: Stamp) -> Self {
        Self {
            place: Some(place.into()),
            read: Some((Arc::new(forecast), read_at)),
            is_failing: false,
        }
    }
}

/// 次にすること。
#[derive(Debug, PartialEq)]
pub enum Step {
    Read(Spot),
    /// これだけ待ってから、もう一度聞く。
    Wait(Duration),
}

/// 設定の場所の天気を、読み続ける。`Live` が、使うタイルが見えている間だけ動かす。
#[derive(Default)]
pub struct Station {
    spot: Option<Spot>,
    /// 次に読む時刻。なければ、すぐに読む。
    due: Option<Instant>,
    /// 続けて失敗した回数。
    failures: usize,
    weather: Weather,
}

impl Station {
    pub fn weather(&self) -> &Weather {
        &self.weather
    }

    /// 設定に合わせる。場所が変わったら、前の天気を捨てる。変わったところがなければ `false`。
    pub fn follow(&mut self, spot: Option<&Spot>) -> bool {
        if self.spot.as_ref() == spot {
            return false;
        }
        *self = Self {
            spot: spot.cloned(),
            weather: Weather {
                place: spot.map(|spot| spot.name.as_str().into()),
                ..Weather::default()
            },
            ..Self::default()
        };
        true
    }

    /// 次にすること。場所がなければ `None`。
    pub fn next(&mut self, now: Instant) -> Option<Step> {
        let spot = self.spot.as_ref()?;
        let wait = self.due.map(|due| due.saturating_duration_since(now));
        if let Some(wait) = wait.filter(|wait| !wait.is_zero()) {
            return Some(Step::Wait(wait));
        }
        let step = Step::Read(spot.clone());
        self.due = Some(now + AGAIN);
        Some(step)
    }

    /// `spot` を読んだ結果を入れる。
    pub fn store(
        &mut self,
        spot: &Spot,
        got: Result<Forecast, FetchError>,
        time: LocalTime,
        now: Instant,
    ) {
        // 読んでいる間に、場所が変わった。
        if self.spot.as_ref() != Some(spot) {
            return;
        }
        let wait = match got {
            Ok(forecast) => {
                self.failures = 0;
                self.weather.read = Some((Arc::new(forecast), stamp(time)));
                EVERY
            }
            Err(error) => {
                let wait = RETRY[self.failures.min(RETRY.len() - 1)];
                self.failures += 1;
                log::warn!(
                    "天気を読めません（{error:?}）。{} 秒後にやり直します",
                    wait.as_secs()
                );
                wait
            }
        };
        self.weather.is_failing = self.failures > 0;
        self.due = Some(now + wait);
    }
}

/// `spot` の天気を読む。つながるまで戻らないので、バックグラウンドのスレッドから呼ぶ。
pub fn read(spot: &Spot) -> Result<Forecast, FetchError> {
    let body = http::fetch_json(&weather::url(spot))?;
    weather::read(&body).ok_or(FetchError::Malformed)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::{
        date::Date,
        platform::clock::HourStyle,
        weather::{Day, Sky},
    };

    pub fn at(hour: u8, minute: u8) -> LocalTime {
        LocalTime {
            date: Date::new(2026, 12, 28),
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

    /// 12月28日から 7 日分。文字がいちばん長くなる値。
    pub fn week() -> Forecast {
        let skies = [
            Sky::Partly,
            Sky::Rain,
            Sky::Snow,
            Sky::Thunder,
            Sky::Fog,
            Sky::Cloudy,
            Sky::Clear,
        ];
        let mut date = Date::new(2026, 12, 28);
        let days = skies.map(|sky| {
            let day = Day {
                date,
                sky,
                high: -10,
                low: -20,
                rain: Some(100),
            };
            date = date.next();
            day
        });
        Forecast {
            now: -15,
            sky: Sky::Partly,
            is_night: false,
            days: days.into(),
        }
    }

    fn spot(name: &str) -> Spot {
        Spot::new(name, 35., 139.).unwrap()
    }

    #[test]
    fn weather_is_read_every_half_hour_and_sooner_after_a_failure() {
        let start = Instant::now();
        let after = |seconds| start + Duration::from_secs(seconds);
        let mut station = Station::default();
        assert_eq!(station.next(start), None);
        let here = spot("a");
        assert!(station.follow(Some(&here)));
        assert!(!station.follow(Some(&here)));
        assert_eq!(station.next(start), Some(Step::Read(here.clone())));
        // 読み終わる前に隠れて、また見えた。
        assert_eq!(
            station.next(after(1)),
            Some(Step::Wait(Duration::from_secs(9)))
        );
        assert_eq!(station.next(after(10)), Some(Step::Read(here.clone())));

        for wait in [60, 300, 900, 900] {
            station.store(&here, Err(FetchError::Timeout), at(9, 0), start);
            assert_eq!(
                station.next(start),
                Some(Step::Wait(Duration::from_secs(wait)))
            );
        }
        station.store(&here, Ok(week()), at(9, 0), start);
        assert_eq!(station.next(start), Some(Step::Wait(EVERY)));
        station.store(&here, Err(FetchError::Timeout), at(9, 0), start);
        assert_eq!(station.next(start), Some(Step::Wait(RETRY[0])));
    }

    #[test]
    fn old_weather_is_shown_with_its_time_and_then_given_up() {
        let here = spot("a");
        let now = Instant::now();
        let mut station = Station::default();
        let stamp = |hour, minute| stamp(at(hour, minute));
        assert_eq!(station.weather().state(stamp(9, 0)), State::Missing);
        station.follow(Some(&here));
        assert_eq!(station.weather().state(stamp(9, 0)), State::Loading);
        station.store(&here, Err(FetchError::Unreachable), at(9, 0), now);
        assert_eq!(station.weather().state(stamp(9, 0)), State::Failed);

        station.store(&here, Ok(week()), at(9, 0), now);
        let since = |hour, minute| match station.weather().state(stamp(hour, minute)) {
            State::Ready { since, .. } => since,
            state => panic!("{state:?}"),
        };
        assert_eq!(since(10, 0), None);
        assert_eq!(since(10, 1), Some(stamp(9, 0)));
        assert_eq!(since(15, 0), Some(stamp(9, 0)));
        // 長く隠れていて、まだ読み直していない。
        assert_eq!(station.weather().state(stamp(15, 1)), State::Loading);
        station.store(&here, Err(FetchError::Unreachable), at(15, 1), now);
        assert_eq!(station.weather().state(stamp(15, 1)), State::Failed);
    }

    #[test]
    fn weather_of_the_last_place_is_thrown_away() {
        let (here, there) = (spot("a"), spot("b"));
        let now = Instant::now();
        let mut station = Station::default();
        station.follow(Some(&here));
        station.store(&here, Ok(week()), at(9, 0), now);
        station.follow(Some(&there));
        let nine = stamp(at(9, 0));
        assert_eq!(station.weather().state(nine), State::Loading);
        // 前の場所の結果が、あとから届いた。
        station.store(&here, Ok(week()), at(9, 0), now);
        assert_eq!(station.weather().state(nine), State::Loading);
        assert_eq!(station.next(now), Some(Step::Read(there)));
        station.follow(None);
        assert_eq!(station.weather().state(nine), State::Missing);
    }

    #[test]
    #[ignore = "本物の通信をする"]
    fn the_weather_and_the_places_are_really_read() {
        let tokyo = Spot::new("東京都", 35.69, 139.69).unwrap();
        assert_eq!(read(&tokyo).unwrap().days.len(), 7);
        for query in ["横浜", "箱根", "世田谷区", "軽井沢町", "London", "高知"] {
            let (found, problem) = weather::place::search(query, http::fetch_json);
            assert_eq!(problem, None);
            assert!(!found.is_empty(), "{query}");
            let shown = found.iter();
            let shown: Vec<_> = shown
                .map(|found| format!("{}／{}", found.spot.name, found.region))
                .collect();
            println!("{query}: {}", shown.join("、"));
        }
    }
}
