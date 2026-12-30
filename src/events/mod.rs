//! iCal の本文を読み、繰り返しを展開して、日ごとの予定にまとめる。
//!
//! 通信はしない。この module は取ってきた本文の `&str` を受け取るだけ。
//! 予定の題名、場所、カレンダーの名前は、ログにも誤りの文にも出さない。

mod agenda;
mod expand;
mod ical;

pub use agenda::{Agenda, Day};
pub use ical::Feed;

use crate::date::Date;
use chrono::{Datelike, NaiveDate};
use std::{cmp::Ordering, fmt};

/// 文字の中身を伏せて、長さだけを `Debug` に出す。
///
/// `log::debug!("{event:?}")` の1行で、予定の題名や場所、カレンダーの名前が
/// ログに残らないようにする。`config::ProtectedUrl` と同じ考え。
pub(crate) struct Masked<'a>(pub(crate) &'a str);

impl fmt::Debug for Masked<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} chars", self.0.chars().count())
    }
}

/// この PC の時刻帯。試験では別の時刻帯を渡す。
pub type Zone = rrule::Tz;

/// 予定の時刻。`Zone` の日付と、その日の 0 時からの分。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    pub date: Date,
    pub minute: u16,
}

impl Stamp {
    pub fn new(date: Date, minute: u16) -> Self {
        Self { date, minute }
    }

    /// 0 から 23。
    pub fn hour(self) -> u8 {
        (self.minute / 60) as u8
    }

    /// 0 から 59。
    pub fn minute_of_hour(self) -> u8 {
        (self.minute % 60) as u8
    }

    /// `self` から `other` までの分。`other` が前なら 0。
    pub fn minutes_until(self, other: Self) -> u32 {
        if other <= self {
            return 0;
        }
        let (Some(here), Some(there)) = (to_naive(self.date), to_naive(other.date)) else {
            return 0;
        };
        let days = (there - here).num_days().max(0) as u32;
        let from = days * MINUTES_PER_DAY + u32::from(other.minute);
        from.saturating_sub(u32::from(self.minute))
    }

    /// `n` 分あとの時刻。
    pub(crate) fn plus_minutes(self, n: u32) -> Self {
        let total = u32::from(self.minute).saturating_add(n);
        let date = plus_days(self.date, total / MINUTES_PER_DAY);
        Self::new(date, (total % MINUTES_PER_DAY) as u16)
    }

    /// `n` 日あとの、同じ時刻。
    pub(crate) fn plus_days(self, n: u32) -> Self {
        Self::new(plus_days(self.date, n), self.minute)
    }
}

/// `Date` は `Ord` を持たないので、`Stamp` の順序は手で書く。
impl Ord for Stamp {
    fn cmp(&self, other: &Self) -> Ordering {
        day_key(self.date)
            .cmp(&day_key(other.date))
            .then(self.minute.cmp(&other.minute))
    }
}

impl PartialOrd for Stamp {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// 展開した予定1件。
#[derive(Clone, PartialEq, Eq)]
pub struct Entry {
    pub start: Stamp,
    /// 始まり以上。終日の予定では、終わる日の次の日の 0 時。
    pub end: Stamp,
    pub all_day: bool,
    pub summary: String,
    /// なければ空。
    pub location: String,
    /// `[[calendars]]` の何番目か。0 から数える。
    pub calendar: usize,
}

/// 題名と場所は伏せる。時刻とカレンダーの番号は出してよい。
impl fmt::Debug for Entry {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Entry")
            .field("start", &self.start)
            .field("end", &self.end)
            .field("all_day", &self.all_day)
            .field("summary", &Masked(&self.summary))
            .field("location", &Masked(&self.location))
            .field("calendar", &self.calendar)
            .finish()
    }
}

impl Entry {
    /// 時間の幅を持たない予定も、1分ぶんは場所を取るとみなす。
    /// こうすると、重なりの判定を1つの式で書ける。
    pub(crate) fn reach(&self) -> Stamp {
        if self.end > self.start {
            self.end
        } else {
            self.start.plus_minutes(1)
        }
    }
}

/// URL から、カレンダーの ID を取り出す。
/// `…/calendar/ical/<ID>/private-…/basic.ics` の `<ID>` を、`%40` などを戻して返す。
/// 見つからなければ `None`。返した値は、呼ぶ側が使い捨てる。
pub fn calendar_id(url: &str) -> Option<String> {
    const MARK: &str = "/calendar/ical/";
    let at = url.find(MARK)?;
    let tail = url.get(at + MARK.len()..)?;
    // `<ID>/<公開の種類>/basic.ics` の3つに分かれる形だけを受ける。
    let mut parts = tail.split('/');
    let id = parts.next()?;
    let kind = parts.next()?;
    let file = parts.next()?;
    if parts.next().is_some() || id.is_empty() || kind.is_empty() || file != "basic.ics" {
        return None;
    }
    unpercent(id)
}

/// `%41` のような書き換えを戻す。UTF-8 にならなければ `None`。
fn unpercent(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = text.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

pub(crate) const MINUTES_PER_DAY: u32 = 24 * 60;

/// 日付を、大小を比べられる1つの数にする。
pub(crate) fn day_key(date: Date) -> u32 {
    u32::from(date.year) * 10_000 + u32::from(date.month) * 100 + u32::from(date.day)
}

pub(crate) fn to_naive(date: Date) -> Option<NaiveDate> {
    NaiveDate::from_ymd_opt(
        i32::from(date.year),
        u32::from(date.month),
        u32::from(date.day),
    )
}

pub(crate) fn from_naive(date: NaiveDate) -> Date {
    Date::new(
        date.year().clamp(0, i32::from(u16::MAX)) as u16,
        date.month() as u8,
        date.day() as u8,
    )
}

/// `n` 日あとの日付。暦から外れたら、元の日付のまま返す。
pub(crate) fn plus_days(date: Date, n: u32) -> Date {
    if n == 0 {
        return date;
    }
    let Some(naive) = to_naive(date) else {
        return date;
    };
    match naive.checked_add_days(chrono::Days::new(u64::from(n))) {
        Some(moved) => from_naive(moved),
        None => date,
    }
}

/// `n` 日前の日付。暦から外れたら、元の日付のまま返す。
pub(crate) fn minus_days(date: Date, n: u32) -> Date {
    if n == 0 {
        return date;
    }
    let Some(naive) = to_naive(date) else {
        return date;
    };
    match naive.checked_sub_days(chrono::Days::new(u64::from(n))) {
        // 紀元前は `Date` で表せない。
        Some(moved) if moved.year() >= 0 => from_naive(moved),
        _ => date,
    }
}

/// `from` から `to` までの日数。`to` が前なら 0。
pub(crate) fn days_between(from: Date, to: Date) -> u32 {
    let (Some(a), Some(b)) = (to_naive(from), to_naive(to)) else {
        return 0;
    };
    (b - a).num_days().max(0) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamp_reads_its_clock() {
        let stamp = Stamp::new(Date::new(2026, 12, 22), 9 * 60 + 5);
        assert_eq!(stamp.hour(), 9);
        assert_eq!(stamp.minute_of_hour(), 5);
        assert_eq!(Stamp::new(Date::new(2026, 12, 22), 0).hour(), 0);
        assert_eq!(Stamp::new(Date::new(2026, 12, 22), 1439).hour(), 23);
        assert_eq!(
            Stamp::new(Date::new(2026, 12, 22), 1439).minute_of_hour(),
            59
        );
    }

    #[test]
    fn stamp_counts_minutes_forward_only() {
        let day = Date::new(2026, 12, 22);
        let noon = Stamp::new(day, 720);
        assert_eq!(noon.minutes_until(Stamp::new(day, 780)), 60);
        assert_eq!(noon.minutes_until(noon), 0);
        assert_eq!(noon.minutes_until(Stamp::new(day, 600)), 0);
        // 月をまたいでも数えられる。
        assert_eq!(
            Stamp::new(Date::new(2026, 12, 31), 1380)
                .minutes_until(Stamp::new(Date::new(2027, 1, 1), 60)),
            120
        );
    }

    #[test]
    fn stamps_sort_by_day_then_clock() {
        let mut stamps = [
            Stamp::new(Date::new(2027, 1, 1), 0),
            Stamp::new(Date::new(2026, 12, 22), 900),
            Stamp::new(Date::new(2026, 12, 22), 60),
            Stamp::new(Date::new(2026, 12, 31), 1439),
        ];
        stamps.sort();
        assert_eq!(
            stamps,
            [
                Stamp::new(Date::new(2026, 12, 22), 60),
                Stamp::new(Date::new(2026, 12, 22), 900),
                Stamp::new(Date::new(2026, 12, 31), 1439),
                Stamp::new(Date::new(2027, 1, 1), 0),
            ]
        );
    }

    #[test]
    fn stamp_moves_across_midnight() {
        let late = Stamp::new(Date::new(2026, 12, 31), 23 * 60);
        assert_eq!(
            late.plus_minutes(120),
            Stamp::new(Date::new(2027, 1, 1), 60)
        );
        assert_eq!(
            late.plus_days(1),
            Stamp::new(Date::new(2027, 1, 1), 23 * 60)
        );
        assert_eq!(late.plus_minutes(0), late);
    }

    #[test]
    fn calendar_id_comes_out_of_a_google_url() {
        assert_eq!(
            calendar_id(
                "https://calendar.google.com/calendar/ical/\
                 ja.japanese%23holiday%40group.v.calendar.google.com/public/basic.ics"
            )
            .as_deref(),
            Some("ja.japanese#holiday@group.v.calendar.google.com")
        );
        assert_eq!(
            calendar_id(
                "https://calendar.google.com/calendar/ical/\
                 someone%40example.com/private-0123456789abcdef/basic.ics"
            )
            .as_deref(),
            Some("someone@example.com")
        );
    }

    #[test]
    fn calendar_id_refuses_another_shape() {
        for url in [
            "https://calendar.google.com/calendar/ical/someone%40example.com/basic.ics",
            "https://calendar.google.com/calendar/ical/someone%40example.com/public/extra/basic.ics",
            "https://calendar.google.com/calendar/ical/someone%40example.com/public/other.ics",
            "https://calendar.google.com/calendar/ical//public/basic.ics",
            "https://example.com/feed.ics",
            "",
            // 壊れた %。
            "https://calendar.google.com/calendar/ical/a%zz/public/basic.ics",
            "https://calendar.google.com/calendar/ical/a%4/public/basic.ics",
        ] {
            assert_eq!(calendar_id(url), None, "{url}");
        }
    }

    #[test]
    fn debug_never_says_what_an_entry_says() {
        let entry = Entry {
            start: Stamp::new(Date::new(2026, 12, 22), 9 * 60),
            end: Stamp::new(Date::new(2026, 12, 22), 10 * 60),
            all_day: false,
            summary: "ひみつの打ち合わせ".to_owned(),
            location: "ひみつの会議室".to_owned(),
            calendar: 1,
        };
        let text = format!("{entry:?}");
        assert!(!text.contains("ひみつの打ち合わせ"), "{text}");
        assert!(!text.contains("ひみつの会議室"), "{text}");
    }

    #[test]
    fn day_arithmetic_crosses_months_and_years() {
        assert_eq!(
            plus_days(Date::new(2026, 12, 22), 10),
            Date::new(2027, 1, 1)
        );
        assert_eq!(plus_days(Date::new(2024, 2, 28), 1), Date::new(2024, 2, 29));
        assert_eq!(
            minus_days(Date::new(2027, 1, 1), 10),
            Date::new(2026, 12, 22)
        );
        // 暦から外れたら、元の日付のまま。
        assert_eq!(minus_days(Date::new(0, 1, 1), 2), Date::new(0, 1, 1));
        assert_eq!(
            minus_days(Date::new(2026, 12, 22), 0),
            Date::new(2026, 12, 22)
        );
        assert_eq!(
            days_between(Date::new(2026, 12, 22), Date::new(2027, 1, 1)),
            10
        );
        assert_eq!(
            days_between(Date::new(2027, 1, 1), Date::new(2026, 12, 22)),
            0
        );
    }
}

/// 読み解きと展開の速さを測る。`cargo test -- --ignored --nocapture` で動かす。
#[cfg(test)]
mod speed {
    use super::*;
    use std::time::Instant;

    /// 1万件のカレンダーを作る。うち 500 件は毎週の繰り返し。
    fn big() -> String {
        let mut body = String::from("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nX-WR-CALNAME:big\r\n");
        for n in 0..10_000 {
            let day = 1 + n % 28;
            let month = 1 + (n / 28) % 12;
            let year = 2026 + n / 336;
            body.push_str("BEGIN:VEVENT\r\n");
            body.push_str(&format!("UID:{n}@example.com\r\n"));
            body.push_str(&format!(
                "DTSTART;TZID=Asia/Tokyo:{year}{month:02}{day:02}T090000\r\n"
            ));
            body.push_str(&format!(
                "DTEND;TZID=Asia/Tokyo:{year}{month:02}{day:02}T100000\r\n"
            ));
            body.push_str(&format!("SUMMARY:yotei {n}\r\nLOCATION:basho {n}\r\n"));
            if n < 500 {
                body.push_str("RRULE:FREQ=WEEKLY;BYDAY=MO,WE,FR\r\n");
            }
            body.push_str("END:VEVENT\r\n");
        }
        body.push_str("END:VCALENDAR\r\n");
        body
    }

    /// 1本のカレンダーを、読み解き、展開し、日ごとにまとめる時間を出す。
    fn measure(what: &str, body: &str) {
        let from = Date::new(2026, 12, 1);
        let until = Date::new(2027, 1, 22);
        for round in 0..3 {
            let at = Instant::now();
            let feed = Feed::parse(body);
            let parsed = at.elapsed();
            let at = Instant::now();
            let entries = feed.expand(0, from, until, None, Zone::LOCAL);
            let expanded = at.elapsed();
            let taken = entries.len();
            let at = Instant::now();
            let agenda = Agenda::new(entries);
            let sorted = at.elapsed();
            println!(
                "{what} {round}: 本文 {} KB、予定 {} 件、読み解き {:?}、展開 {taken} 件 {:?}、まとめ {:?}、日 {} 件",
                body.len() / 1024,
                feed.len(),
                parsed,
                expanded,
                sorted,
                agenda.len()
            );
        }
    }

    #[test]
    #[ignore = "速さを測るだけ"]
    fn parsing_and_expanding_stay_quick() {
        if let Ok(path) = std::env::var("P38_FEED")
            && let Ok(body) = std::fs::read_to_string(&path)
        {
            measure("約300件", &body);
        } else {
            println!("P38_FEED がないので、300 件の計測は飛ばしました");
        }
        measure("1万件", &big());
    }
}
