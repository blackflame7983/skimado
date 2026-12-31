//! 繰り返しを展開して、`Entry` の並びにする。

use super::ical::{Ends, Feed, RawEvent, Span, When, address, read_when};
use super::{Date, Entry, Stamp, Zone, day_key, days_between, from_naive, plus_days, to_naive};
use chrono::{DateTime, NaiveDateTime, TimeDelta, TimeZone, Timelike};
use rrule::{Frequency, RRule, RRuleSet, Unvalidated, Validated};
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

/// 1つの規則から取る回の上限。
const MAX_PER_RULE: usize = 2_000;
/// 1回の `expand` が返す `Entry` の上限。
const MAX_ENTRIES: usize = 20_000;
/// 1回の `expand` にかける時間の上限。1万件のカレンダーは、10 ミリ秒ほどで終わる。
///
/// 規則は、始まりから1回ずつ数える。始まりが大昔だと、範囲に届くまでが終わらない。
const MAX_TIME: Duration = Duration::from_secs(5);
/// 1つの規則の文字の数の上限。
const MAX_RULE: usize = 1_000;
/// 1つの規則が、1日の中で作る時刻の数の上限。`rrule` は、組み合わせを先に全部並べる。
const MAX_TIMES: usize = 100;
/// 窓の外側に取っておく余白。時刻帯の差（最大で 26 時間ほど）を吸う。
const SLACK_DAYS: i64 = 2;

impl Feed {
    /// `from` から `until` まで（どちらの日も含む）にかかる予定を展開する。
    ///
    /// `me` は、自分のカレンダーの ID。`calendar_id` で作る。断った予定を外すのに使い、
    /// 持ち続けない。`zone` は、出す時刻の時刻帯。
    ///
    /// 返す並びは始まりの順。
    pub fn expand(
        &self,
        calendar: usize,
        from: Date,
        until: Date,
        me: Option<&str>,
        zone: Zone,
    ) -> Vec<Entry> {
        let mut out: Vec<Entry> = Vec::new();
        if self.events.is_empty() || day_key(until) < day_key(from) {
            return out;
        }
        let win_start = Stamp::new(from, 0);
        let win_end = Stamp::new(plus_days(until, 1), 0);
        let me = me.map(address);

        let deadline = Instant::now() + MAX_TIME;

        // UID ごとの、差し替えられている回。取り消しも同じ扱いで、元の回は出さない。
        let mut replacements: HashMap<&str, HashSet<i64>> = HashMap::new();
        for event in self.events.iter().filter(|event| !event.uid.is_empty()) {
            if let Some(at) = event.recurrence_id.and_then(|when| instant(when, zone)) {
                let replaced = replacements.entry(event.uid.as_str()).or_default();
                replaced.insert(at.timestamp());
            }
        }

        for event in &self.events {
            if out.len() >= MAX_ENTRIES {
                break;
            }
            if Instant::now() >= deadline {
                log::warn!(
                    "予定の展開が {} 秒で終わらないので、残りを出しません",
                    MAX_TIME.as_secs()
                );
                break;
            }
            if skipped(event, me.as_deref()) {
                continue;
            }
            let Some(span) = span_of(event, zone) else {
                continue;
            };
            if event.recurrence_id.is_some() {
                // 差し替えの回は、自分の DTSTART で1件だけ出す。
                let entry = instant(event.start, zone)
                    .and_then(|at| built(event, at, span, calendar, zone));
                push_in_window(&mut out, entry, win_start, win_end);
                continue;
            }
            let Some((after, before)) = bounds(from, until, span) else {
                continue;
            };
            let replaced = replacements.get(event.uid.as_str());
            for at in occurrences(event, zone, after, before, deadline) {
                if out.len() >= MAX_ENTRIES {
                    break;
                }
                if replaced.is_some_and(|replaced| replaced.contains(&at.timestamp())) {
                    continue;
                }
                push_in_window(
                    &mut out,
                    built(event, at, span, calendar, zone),
                    win_start,
                    win_end,
                );
            }
        }
        out.sort_by_key(|entry| entry.start);
        out
    }
}

/// 出さない予定。取り消したものと、自分が断ったもの。
///
/// `replacements` は、ここを通す前の全部から作る。だから `RECURRENCE-ID` を持つ子を
/// ここで外しても、親の `RRULE` はその回を出さない。
fn skipped(event: &RawEvent, me: Option<&str>) -> bool {
    event.hidden || me.is_some_and(|me| event.declined.iter().any(|who| who == me))
}

fn push_in_window(out: &mut Vec<Entry>, entry: Option<Entry>, win_start: Stamp, win_end: Stamp) {
    let Some(entry) = entry else {
        return;
    };
    // 窓に重なるものだけを残す。幅のない予定も1分ぶんは場所を取るとみなす。
    if entry.start < win_end && entry.reach() > win_start {
        out.push(entry);
    }
}

/// その予定の、1回ぶんの長さ。
///
/// RFC 5545 の 3.8.5.3 は、`DTEND` で書いた長さを、どの回にも瞬間の差（exact）で
/// 当てると定めている。それでも、始まりと終わりの時刻帯が同じときは、壁時計の差
/// （nominal）を足す。利用者が見ているのは書かれた時刻なので、夏時間をまたぐ回も
/// 同じ時刻に終わるほうが期待に合う。`America/New_York` の 22:00 から 06:00 までを
/// 毎日くり返す予定は、切り替えの日も 06:00 に終わる。
/// 時刻帯が違うか片方が `Z` のときは、そろえる壁時計がないので RFC のとおりにする。
fn span_of(event: &RawEvent, zone: Zone) -> Option<Span> {
    let end = match event.ends {
        Ends::After(span) => return Some(span),
        Ends::At(end) => end,
    };
    Some(match (event.start, end) {
        (When::Day(from), When::Day(to)) => Span::Days(days_between(from, to)),
        // 終日と時刻ありが混ざった予定は、読むときに捨ててある。
        (When::Day(_), _) | (_, When::Day(_)) => Span::Days(0),
        (When::Zoned(from, here), When::Zoned(to, there)) if here == there => {
            Span::Nominal(minutes_between(from, to))
        }
        (When::Floating(from), When::Floating(to)) => Span::Nominal(minutes_between(from, to)),
        _ => {
            let (from, to) = (instant(event.start, zone)?, instant(end, zone)?);
            Span::Exact(minutes_between(from.naive_utc(), to.naive_utc()))
        }
    })
}

/// 2つの日時の差を分で。終わりが前なら 0。
fn minutes_between(from: NaiveDateTime, to: NaiveDateTime) -> u32 {
    (to - from).num_minutes().clamp(0, i64::from(u32::MAX)) as u32
}

/// 1回ぶんの `Entry`。`at` はその回の始まり。
fn built(
    event: &RawEvent,
    at: DateTime<Zone>,
    span: Span,
    calendar: usize,
    zone: Zone,
) -> Option<Entry> {
    let all_day = event.all_day();
    let start = stamp_of(&at, all_day, zone);
    let end = match span {
        Span::Days(days) => start.plus_days(days),
        Span::Nominal(minutes) => {
            // 壁時計に足すので、夏時間をまたぐ回も、書かれた時刻に終わる。
            let moved = at
                .naive_local()
                .checked_add_signed(TimeDelta::try_minutes(i64::from(minutes))?)?;
            stamp_of(&localize(at.timezone(), moved)?, false, zone)
        }
        Span::Exact(minutes) => {
            let moved = at.checked_add_signed(TimeDelta::try_minutes(i64::from(minutes))?)?;
            stamp_of(&moved, false, zone)
        }
    };
    Some(Entry {
        start,
        // 終わりが前に来ることはない、という約束をここで守る。
        end: end.max(start),
        all_day,
        summary: event.summary.clone(),
        location: event.location.clone(),
        calendar,
    })
}

/// 瞬間を、出す時刻帯の日付と分にする。終日は時刻帯を通さない。
fn stamp_of(at: &DateTime<Zone>, all_day: bool, zone: Zone) -> Stamp {
    let naive = if all_day {
        at.naive_utc()
    } else {
        at.with_timezone(&zone).naive_local()
    };
    let minute = naive.hour() * 60 + naive.minute();
    Stamp::new(from_naive(naive.date()), minute as u16)
}

/// 展開する範囲。窓の外に、予定の長さと余白のぶんだけ広げる。
/// こうすると、窓より前に始まってまだ終わっていない予定も拾える。
fn bounds(from: Date, until: Date, span: Span) -> Option<(DateTime<Zone>, DateTime<Zone>)> {
    let low = to_naive(from)?.and_hms_opt(0, 0, 0)?;
    let high = to_naive(plus_days(until, 1))?.and_hms_opt(0, 0, 0)?;
    let back = match span {
        Span::Days(days) => TimeDelta::try_days(i64::from(days).saturating_add(SLACK_DAYS))?,
        // nominal と exact は、夏時間のぶんしか違わない。余白が吸う。
        Span::Nominal(minutes) | Span::Exact(minutes) => {
            TimeDelta::try_minutes(i64::from(minutes))?
                .checked_add(&TimeDelta::try_days(SLACK_DAYS)?)?
        }
    };
    let low = low.checked_sub_signed(back)?;
    let high = high.checked_add_signed(TimeDelta::try_days(SLACK_DAYS)?)?;
    Some((
        Zone::UTC.from_utc_datetime(&low),
        Zone::UTC.from_utc_datetime(&high),
    ))
}

/// この予定が始まる瞬間を、範囲のぶんだけ並べる。`deadline` を過ぎたら、そこまでにする。
fn occurrences(
    event: &RawEvent,
    zone: Zone,
    after: DateTime<Zone>,
    before: DateTime<Zone>,
    deadline: Instant,
) -> Vec<DateTime<Zone>> {
    let Some(dt_start) = instant(event.start, zone) else {
        return Vec::new();
    };
    if event.rules.is_empty() && event.rdate.is_empty() {
        return vec![dt_start];
    }

    // `limit` は、次の回が見つからないまま回り続けるのを止める。範囲に届くまでの数は、止めない。
    let mut set = RRuleSet::new(dt_start).limit();
    let mut usable = 0usize;
    for text in &event.rules {
        if let Some(rule) = build_rule(text, dt_start, zone) {
            set = set.rrule(rule);
            usable += 1;
        }
    }
    if usable == 0 && event.rdate.is_empty() {
        // 読めない規則しかなければ、繰り返さない1件として扱う。
        return vec![dt_start];
    }
    if usable == 0 {
        // RDATE だけのときは、DTSTART 自身も1回に数える。
        set = set.rdate(dt_start);
    }
    for when in &event.rdate {
        if let Some(at) = instant(*when, zone) {
            set = set.rdate(at);
        }
    }
    for when in &event.exdate {
        if let Some(at) = instant(*when, zone) {
            set = set.exdate(at);
        }
    }
    (&set)
        .into_iter()
        .take_while(|at| *at <= before && Instant::now() < deadline)
        .filter(|at| *at >= after)
        .take(MAX_PER_RULE)
        .collect()
}

/// RRULE の1本を、`rrule` が使える形にする。細かすぎて、予定として出せない規則は使わない。
fn build_rule(text: &str, dt_start: DateTime<Zone>, zone: Zone) -> Option<RRule<Validated>> {
    if text.len() > MAX_RULE {
        return None;
    }
    let (body, until) = split_until(text)?;
    let mut rule: RRule<Unvalidated> = body.parse().ok()?;
    let times = [
        rule.get_by_hour(),
        rule.get_by_minute(),
        rule.get_by_second(),
    ];
    let times: usize = times.iter().map(|list| list.len().max(1)).product();
    if matches!(rule.get_freq(), Frequency::Secondly | Frequency::Minutely) || times > MAX_TIMES {
        return None;
    }
    if let Some(raw) = until {
        // UNTIL には TZID を書けない。Z がなければ、始まりと同じ時刻帯の壁時計とみなす。
        let at = match raw {
            When::Floating(naive) => localize(dt_start.timezone(), naive)?,
            other => instant(other, zone)?,
        };
        rule = rule.until(at.with_timezone(&Zone::UTC));
    }
    rule.validate(dt_start).ok()
}

/// RRULE から UNTIL を抜く。残りと、書かれていた UNTIL を返す。
/// UNTIL があって読めなければ、この規則は使わない。
fn split_until(text: &str) -> Option<(String, Option<When>)> {
    let mut kept: Vec<&str> = Vec::new();
    let mut until = None;
    for part in text.split(';') {
        match part.split_once('=') {
            Some((key, value)) if key.trim().eq_ignore_ascii_case("UNTIL") => {
                until = Some(read_when(value, "")?);
            }
            _ => kept.push(part),
        }
    }
    Some((kept.join(";"), until))
}

/// 書かれたままの日時を、ひとつの瞬間にする。
fn instant(when: When, zone: Zone) -> Option<DateTime<Zone>> {
    match when {
        When::Day(date) => {
            // 終日は時刻帯を持たないので、UTC の 0 時に置いて日付だけを運ぶ。
            let naive = to_naive(date)?.and_hms_opt(0, 0, 0)?;
            Some(Zone::UTC.from_utc_datetime(&naive))
        }
        When::Utc(naive) => Some(Zone::UTC.from_utc_datetime(&naive)),
        When::Zoned(naive, tz) => localize(Zone::Tz(tz), naive),
        When::Floating(naive) => localize(zone, naive),
    }
}

/// 壁時計を、その時刻帯の瞬間にする。
fn localize(zone: Zone, naive: NaiveDateTime) -> Option<DateTime<Zone>> {
    zone.from_local_datetime(&naive).earliest().or_else(|| {
        // 夏時間で消えた時刻は、1時間あとに寄せる。
        let moved = naive.checked_add_signed(TimeDelta::try_hours(1)?)?;
        zone.from_local_datetime(&moved).earliest()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::Agenda;

    const JST: Zone = Zone::Tz(chrono_tz::Asia::Tokyo);
    const NY: Zone = Zone::Tz(chrono_tz::America::New_York);

    fn feed(lines: &str) -> Feed {
        Feed::parse(&format!("BEGIN:VCALENDAR\n{lines}END:VCALENDAR\n"))
    }

    fn event(body: &str) -> Feed {
        feed(&format!("BEGIN:VEVENT\n{body}\nEND:VEVENT\n"))
    }

    /// 始まりを `YYYY-MM-DD HH:MM` の形で並べる。見比べやすくするため。
    fn starts(entries: &[Entry]) -> Vec<String> {
        entries.iter().map(|e| show(e.start)).collect()
    }

    fn show(stamp: Stamp) -> String {
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}",
            stamp.date.year,
            stamp.date.month,
            stamp.date.day,
            stamp.hour(),
            stamp.minute_of_hour()
        )
    }

    fn day(year: u16, month: u8, d: u8) -> Date {
        Date::new(year, month, d)
    }

    #[test]
    fn a_single_event_comes_out_once() {
        let feed = event(
            "UID:a\nDTSTART;TZID=Asia/Tokyo:20261222T140000\nDTEND;TZID=Asia/Tokyo:20261222T153000\nSUMMARY:打ち合わせ\nLOCATION:3階",
        );
        let out = feed.expand(2, day(2026, 12, 1), day(2026, 12, 31), None, JST);
        assert_eq!(out.len(), 1);
        let entry = out.first().expect("1件");
        assert_eq!(entry.start, Stamp::new(day(2026, 12, 22), 14 * 60));
        assert_eq!(entry.end, Stamp::new(day(2026, 12, 22), 15 * 60 + 30));
        assert!(!entry.all_day);
        assert_eq!(entry.summary, "打ち合わせ");
        assert_eq!(entry.location, "3階");
        assert_eq!(entry.calendar, 2);
    }

    #[test]
    fn the_window_keeps_what_it_touches() {
        let feed = event(
            "UID:a\nDTSTART;VALUE=DATE:20261228\nDTEND;VALUE=DATE:20270104\nSUMMARY:年末年始",
        );
        // 窓の前に始まって、窓の中にかかる。
        let out = feed.expand(0, day(2027, 1, 1), day(2027, 1, 10), None, JST);
        assert_eq!(out.len(), 1);
        assert_eq!(
            out.first().map(|e| e.start),
            Some(Stamp::new(day(2026, 12, 28), 0))
        );
        // 窓のあとに始まる。
        assert!(
            feed.expand(0, day(2027, 1, 4), day(2027, 1, 10), None, JST)
                .is_empty()
        );
        // 窓の前に終わる。
        assert!(
            feed.expand(0, day(2026, 12, 1), day(2026, 12, 27), None, JST)
                .is_empty()
        );
        // ちょうど境に触れる。
        assert_eq!(
            feed.expand(0, day(2027, 1, 3), day(2027, 1, 10), None, JST)
                .len(),
            1
        );
        assert_eq!(
            feed.expand(0, day(2026, 12, 1), day(2026, 12, 28), None, JST)
                .len(),
            1
        );
    }

    #[test]
    fn a_cancelled_event_stays_out() {
        let feed = event("UID:a\nDTSTART:20261222T140000Z\nSTATUS:CANCELLED\nSUMMARY:やめた");
        assert!(
            feed.expand(0, day(2026, 12, 1), day(2026, 12, 31), None, JST)
                .is_empty()
        );
    }

    #[test]
    fn my_declined_events_stay_out() {
        let feed = event(
            "UID:a\nDTSTART:20261222T140000Z\nSUMMARY:断った\n\
             ATTENDEE;PARTSTAT=DECLINED:mailto:Me@Example.com",
        );
        let window = (day(2026, 12, 1), day(2026, 12, 31));
        assert!(
            feed.expand(0, window.0, window.1, Some("me@example.com"), JST)
                .is_empty()
        );
        // 大文字小文字は見ない。
        assert!(
            feed.expand(0, window.0, window.1, Some("ME@EXAMPLE.COM"), JST)
                .is_empty()
        );
        // ほかの人が断っただけなら残る。
        assert_eq!(
            feed.expand(0, window.0, window.1, Some("you@example.com"), JST)
                .len(),
            1
        );
        // 自分が分からないなら残る。
        assert_eq!(feed.expand(0, window.0, window.1, None, JST).len(), 1);
    }

    #[test]
    fn another_partstat_keeps_the_event() {
        let feed = event(
            "UID:a\nDTSTART:20261222T140000Z\nSUMMARY:出る\n\
             ATTENDEE;PARTSTAT=ACCEPTED:mailto:me@example.com",
        );
        assert_eq!(
            feed.expand(
                0,
                day(2026, 12, 1),
                day(2026, 12, 31),
                Some("me@example.com"),
                JST
            )
            .len(),
            1
        );
    }

    #[test]
    fn a_floating_time_follows_the_given_zone() {
        let feed = event("UID:a\nDTSTART:20261222T140000\nSUMMARY:時刻帯なし");
        let jst = feed.expand(0, day(2026, 12, 22), day(2026, 12, 22), None, JST);
        assert_eq!(starts(&jst), ["2026-12-22 14:00"]);
        // 別の時刻帯で読んでも、壁時計は同じ。
        let ny = feed.expand(0, day(2026, 12, 22), day(2026, 12, 22), None, NY);
        assert_eq!(starts(&ny), ["2026-12-22 14:00"]);
    }

    #[test]
    fn a_utc_time_moves_into_the_given_zone() {
        let feed = event("UID:a\nDTSTART:20261222T140000Z\nSUMMARY:UTC");
        assert_eq!(
            starts(&feed.expand(0, day(2026, 12, 22), day(2026, 12, 23), None, JST)),
            ["2026-12-22 23:00"]
        );
        assert_eq!(
            starts(&feed.expand(0, day(2026, 12, 22), day(2026, 12, 23), None, NY)),
            ["2026-12-22 09:00"]
        );
    }

    #[test]
    fn an_all_day_event_ignores_the_zone() {
        let feed =
            event("UID:a\nDTSTART;VALUE=DATE:20261222\nDTEND;VALUE=DATE:20261223\nSUMMARY:終日");
        for zone in [JST, NY, Zone::UTC] {
            let out = feed.expand(0, day(2026, 12, 22), day(2026, 12, 22), None, zone);
            assert_eq!(out.len(), 1);
            let entry = out.first().expect("1件");
            assert_eq!(entry.start, Stamp::new(day(2026, 12, 22), 0));
            assert_eq!(entry.end, Stamp::new(day(2026, 12, 23), 0));
            assert!(entry.all_day);
        }
    }

    #[test]
    fn an_unreadable_rule_leaves_one_occurrence() {
        let feed =
            event("UID:a\nDTSTART:20261222T140000Z\nRRULE:FREQ=なんだこれ\nSUMMARY:壊れた規則");
        assert_eq!(
            starts(&feed.expand(0, day(2026, 12, 1), day(2027, 1, 31), None, Zone::UTC)),
            ["2026-12-22 14:00"]
        );
    }

    #[test]
    fn rdate_adds_to_the_start() {
        let feed = event(
            "UID:a\nDTSTART;TZID=Asia/Tokyo:20261222T100000\n\
             RDATE;TZID=Asia/Tokyo:20261225T100000,20261228T100000\nSUMMARY:追加",
        );
        assert_eq!(
            starts(&feed.expand(0, day(2026, 12, 1), day(2026, 12, 31), None, JST)),
            ["2026-12-22 10:00", "2026-12-25 10:00", "2026-12-28 10:00"]
        );
    }

    #[test]
    fn a_recurrence_id_replaces_and_cancels_one_turn() {
        let lines = "BEGIN:VEVENT\nUID:series\nDTSTART;TZID=Asia/Tokyo:20261222T100000\n\
            DTEND;TZID=Asia/Tokyo:20261222T110000\nRRULE:FREQ=DAILY;COUNT=5\nSUMMARY:毎日\nEND:VEVENT\n\
            BEGIN:VEVENT\nUID:series\nRECURRENCE-ID;TZID=Asia/Tokyo:20261224T100000\n\
            DTSTART;TZID=Asia/Tokyo:20261224T160000\nDTEND;TZID=Asia/Tokyo:20261224T170000\n\
            SUMMARY:ずらした\nEND:VEVENT\n\
            BEGIN:VEVENT\nUID:series\nRECURRENCE-ID;TZID=Asia/Tokyo:20261225T100000\n\
            DTSTART;TZID=Asia/Tokyo:20261225T100000\nSTATUS:CANCELLED\nSUMMARY:消した\nEND:VEVENT\n";
        let out = feed(lines).expand(0, day(2026, 12, 20), day(2026, 12, 31), None, JST);
        assert_eq!(
            starts(&out),
            [
                "2026-12-22 10:00",
                "2026-12-23 10:00",
                "2026-12-24 16:00",
                "2026-12-26 10:00"
            ]
        );
        let moved = out.get(2).expect("3件目");
        assert_eq!(moved.summary, "ずらした");
        assert_eq!(moved.end, Stamp::new(day(2026, 12, 24), 17 * 60));
    }

    /// 親の RRULE と、1回ぶんを差し替える子。`taken` は子の PARTSTAT。
    fn series_with_one_answer(master: &str, taken: &str) -> Feed {
        feed(&format!(
            "BEGIN:VEVENT\nUID:series\nDTSTART;TZID=Asia/Tokyo:20261222T100000\n\
             DTEND;TZID=Asia/Tokyo:20261222T110000\nRRULE:FREQ=DAILY;COUNT=5\nSUMMARY:毎日\n\
             ATTENDEE;PARTSTAT={master}:mailto:me@example.com\nEND:VEVENT\n\
             BEGIN:VEVENT\nUID:series\nRECURRENCE-ID;TZID=Asia/Tokyo:20261224T100000\n\
             DTSTART;TZID=Asia/Tokyo:20261224T100000\nDTEND;TZID=Asia/Tokyo:20261224T110000\n\
             SUMMARY:毎日\nATTENDEE;PARTSTAT={taken}:mailto:me@example.com\nEND:VEVENT\n"
        ))
    }

    /// 断った予定の外し方は2通りある。どちらでも同じ並びになることを確かめる。
    fn both_ways(make: impl Fn() -> Feed, want: &[&str]) {
        let window = (day(2026, 12, 20), day(2026, 12, 31));
        let given = make().expand(0, window.0, window.1, Some("me@example.com"), JST);
        assert_eq!(starts(&given), want, "expand に自分を渡した道");

        let mut forgotten = make();
        forgotten.forget_declined("Me@Example.com");
        let given = forgotten.expand(0, window.0, window.1, None, JST);
        assert_eq!(starts(&given), want, "forget_declined を通した道");
    }

    #[test]
    fn a_declined_turn_of_a_series_stays_out() {
        // 12/24 だけを断った。残りの4回は出る。
        both_ways(
            || series_with_one_answer("ACCEPTED", "DECLINED"),
            &[
                "2026-12-22 10:00",
                "2026-12-23 10:00",
                "2026-12-25 10:00",
                "2026-12-26 10:00",
            ],
        );
    }

    #[test]
    fn declining_a_series_keeps_only_the_turn_i_took() {
        // 親を断つと、すべての回が消える。子で受けた 12/24 だけが残る。
        both_ways(
            || series_with_one_answer("DECLINED", "ACCEPTED"),
            &["2026-12-24 10:00"],
        );
    }

    #[test]
    fn declining_a_series_without_an_answer_hides_every_turn() {
        let lines = "BEGIN:VEVENT\nUID:series\nDTSTART;TZID=Asia/Tokyo:20261222T100000\n\
            DTEND;TZID=Asia/Tokyo:20261222T110000\nRRULE:FREQ=DAILY;COUNT=5\nSUMMARY:毎日\n\
            ATTENDEE;PARTSTAT=DECLINED:mailto:me@example.com\nEND:VEVENT\n";
        both_ways(|| feed(lines), &[]);
    }

    #[test]
    fn a_replacement_without_a_master_still_shows() {
        let lines = "BEGIN:VEVENT\nUID:orphan\nRECURRENCE-ID;TZID=Asia/Tokyo:20261224T100000\n\
            DTSTART;TZID=Asia/Tokyo:20261224T160000\nSUMMARY:親がいない\nEND:VEVENT\n";
        assert_eq!(
            starts(&feed(lines).expand(0, day(2026, 12, 20), day(2026, 12, 31), None, JST)),
            ["2026-12-24 16:00"]
        );
    }

    #[test]
    fn the_local_zone_reads_a_floating_time_as_jst() {
        // この PC の時刻帯は JST。`Zone::LOCAL` でも壁時計はそのまま。
        let feed = event("UID:a\nDTSTART:20261222T140000\nSUMMARY:local");
        assert_eq!(
            starts(&feed.expand(0, day(2026, 12, 22), day(2026, 12, 22), None, Zone::LOCAL)),
            ["2026-12-22 14:00"]
        );
        // UTC の 14 時は JST の 23 時。
        let utc = event("UID:a\nDTSTART:20261222T140000Z\nSUMMARY:local");
        assert_eq!(
            starts(&utc.expand(0, day(2026, 12, 22), day(2026, 12, 23), None, Zone::LOCAL)),
            ["2026-12-22 23:00"]
        );
    }

    #[test]
    fn a_rule_stops_at_the_entry_limit() {
        let feed = event(
            "UID:a\nDTSTART;TZID=Asia/Tokyo:20200101T100000\nRRULE:FREQ=DAILY\nSUMMARY:ずっと",
        );
        // 1つの規則からは 2000 回まで。
        let out = feed.expand(0, day(2020, 1, 1), day(2040, 1, 1), None, JST);
        assert_eq!(out.len(), MAX_PER_RULE);
    }

    /// どれも、そのまま展開すると、終わらないか、メモリを使い切る。
    #[test]
    fn rules_too_fine_for_a_calendar_come_out_once() {
        let numbers = |until: u32| {
            let numbers: Vec<_> = (0..until).map(|number| number.to_string()).collect();
            numbers.join(",")
        };
        let all = format!(
            "FREQ=YEARLY;BYHOUR={};BYMINUTE={};BYSECOND={}",
            numbers(24),
            numbers(60),
            numbers(60)
        );
        let long = format!("FREQ=DAILY;BYHOUR={}", "1,".repeat(MAX_RULE));
        for rule in ["FREQ=SECONDLY", "FREQ=MINUTELY", &all, &long] {
            let feed = event(&format!("UID:a\nDTSTART:20261222T000000Z\nRRULE:{rule}"));
            let out = feed.expand(0, day(2026, 12, 1), day(2026, 12, 31), None, JST);
            assert_eq!(out.len(), 1, "{rule}");
        }
    }

    #[test]
    fn a_rule_from_long_ago_still_reaches_the_window() {
        let feed = event("UID:a\nDTSTART;VALUE=DATE:19000101\nRRULE:FREQ=DAILY");
        let out = feed.expand(0, day(2026, 12, 1), day(2026, 12, 31), None, JST);
        assert_eq!(out.len(), 31);
    }

    #[test]
    fn expansion_gives_up_at_the_deadline() {
        let feed = event("UID:a\nDTSTART:00010101T000000Z\nRRULE:FREQ=HOURLY");
        let event = &feed.events[0];
        let at = |year| Zone::UTC.with_ymd_and_hms(year, 1, 1, 0, 0, 0).unwrap();
        let started = Instant::now();
        let deadline = started + Duration::from_millis(50);
        assert!(occurrences(event, JST, at(2026), at(2027), deadline).is_empty());
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn expand_stops_at_twenty_thousand_entries() {
        let mut lines = String::new();
        for i in 0..30 {
            lines.push_str(&format!(
                "BEGIN:VEVENT\nUID:e{i}\nDTSTART;TZID=Asia/Tokyo:20260101T100000\n\
                 RRULE:FREQ=DAILY;COUNT=1000\nSUMMARY:{i}\nEND:VEVENT\n"
            ));
        }
        let out = feed(&lines).expand(0, day(2026, 1, 1), day(2030, 1, 1), None, JST);
        assert_eq!(out.len(), MAX_ENTRIES);
    }

    #[test]
    fn a_time_that_daylight_saving_skipped_moves_an_hour_on() {
        // America/New_York は 2027-03-14 の 2 時に 3 時へ飛ぶので、2:30 は存在しない。
        let feed = event("UID:a\nDTSTART;TZID=America/New_York:20270314T023000\nSUMMARY:ない時刻");
        assert_eq!(
            starts(&feed.expand(0, day(2027, 3, 14), day(2027, 3, 14), None, NY)),
            ["2027-03-14 03:30"]
        );
    }

    #[test]
    fn a_time_that_happens_twice_takes_the_earlier_one() {
        // 2027-11-07 の 1:30 は、夏時間と標準時で2回ある。早いほう（-04:00）を取る。
        let feed =
            event("UID:a\nDTSTART;TZID=America/New_York:20271107T013000\nSUMMARY:2回ある時刻");
        assert_eq!(
            starts(&feed.expand(0, day(2027, 11, 7), day(2027, 11, 7), None, NY)),
            ["2027-11-07 01:30"]
        );
        // どちらを取ったかは、東京で見ると分かる。-04:00 なら 14:30、-05:00 なら 15:30。
        assert_eq!(
            starts(&feed.expand(0, day(2027, 11, 7), day(2027, 11, 7), None, JST)),
            ["2027-11-07 14:30"]
        );
    }

    #[test]
    fn an_all_day_series_can_be_replaced_too() {
        let lines = "BEGIN:VEVENT\nUID:holiday\nDTSTART;VALUE=DATE:20270102\nDTEND;VALUE=DATE:20270103\n\
            RRULE:FREQ=DAILY;COUNT=3\nSUMMARY:三日\nEND:VEVENT\n\
            BEGIN:VEVENT\nUID:holiday\nRECURRENCE-ID;VALUE=DATE:20270103\n\
            DTSTART;VALUE=DATE:20270110\nDTEND;VALUE=DATE:20270112\nSUMMARY:動かした\nEND:VEVENT\n";
        let out = feed(lines).expand(0, day(2027, 1, 1), day(2027, 1, 31), None, JST);
        assert_eq!(
            starts(&out),
            ["2027-01-02 00:00", "2027-01-04 00:00", "2027-01-10 00:00"]
        );
        let moved = out.get(2).expect("3件目");
        assert_eq!(moved.summary, "動かした");
        assert_eq!(moved.end, Stamp::new(day(2027, 1, 12), 0));
        assert!(moved.all_day);
    }

    /// 1件だけの予定の、始まりと終わりを `YYYY-MM-DD HH:MM` で返す。
    fn only(feed: &Feed, from: Date, until: Date, zone: Zone) -> (String, String, u32) {
        let out = feed.expand(0, from, until, None, zone);
        let entry = out.first().expect("1件");
        assert_eq!(out.len(), 1);
        (
            show(entry.start),
            show(entry.end),
            entry.start.minutes_until(entry.end),
        )
    }

    #[test]
    fn a_cross_zone_event_lasts_the_exact_difference() {
        // 東京の 17:00 は 08:00 UTC、ロサンゼルスの 10:00 は 18:00 UTC。差は 10 時間。
        // 壁時計の差（マイナス7時間）ではない。
        let feed = event(
            "UID:a\nDTSTART;TZID=Asia/Tokyo:20261222T170000\n\
             DTEND;TZID=America/Los_Angeles:20261222T100000\nSUMMARY:太平洋ごし",
        );
        assert_eq!(
            only(&feed, day(2026, 12, 22), day(2026, 12, 23), JST),
            (
                "2026-12-22 17:00".to_owned(),
                "2026-12-23 03:00".to_owned(),
                10 * 60
            )
        );
    }

    #[test]
    fn a_zulu_end_mixed_with_a_zoned_one_lasts_the_exact_difference() {
        // UTC の 22:00 は、東京の翌 07:00。東京の 09:00 まで2時間。
        let cases = [
            "DTSTART:20261222T220000Z\nDTEND;TZID=Asia/Tokyo:20261223T090000",
            "DTSTART;TZID=Asia/Tokyo:20261223T070000\nDTEND:20261223T000000Z",
        ];
        for lines in cases {
            let feed = event(&format!("UID:a\n{lines}\nSUMMARY:夜"));
            assert_eq!(
                only(&feed, day(2026, 12, 23), day(2026, 12, 23), JST),
                (
                    "2026-12-23 07:00".to_owned(),
                    "2026-12-23 09:00".to_owned(),
                    2 * 60
                ),
                "{lines}"
            );
        }
    }

    #[test]
    fn a_nightly_series_ends_at_the_written_clock_across_a_dst_change() {
        // America/New_York は 2027-03-14 の 2 時に 3 時へ飛ぶ。
        // DTEND は同じ時刻帯なので、どの回も書かれた 06:00 に終わる。
        let feed = event(
            "UID:a\nDTSTART;TZID=America/New_York:20270313T220000\n\
             DTEND;TZID=America/New_York:20270314T060000\n\
             RRULE:FREQ=DAILY;COUNT=3\nSUMMARY:夜勤",
        );
        let out = feed.expand(0, day(2027, 3, 1), day(2027, 3, 31), None, NY);
        assert_eq!(
            starts(&out),
            ["2027-03-13 22:00", "2027-03-14 22:00", "2027-03-15 22:00"]
        );
        let ends: Vec<String> = out.iter().map(|entry| show(entry.end)).collect();
        assert_eq!(
            ends,
            ["2027-03-14 06:00", "2027-03-15 06:00", "2027-03-16 06:00"]
        );

        // 同じ長さを DURATION の時間で書くと、RFC 5545 の 3.3.6 のとおり exact になる。
        // 切り替えの夜だけ、壁時計で1時間あとに終わる。
        let hours = event(
            "UID:a\nDTSTART;TZID=America/New_York:20270313T220000\nDURATION:PT8H\n\
             RRULE:FREQ=DAILY;COUNT=3\nSUMMARY:夜勤",
        );
        let out = hours.expand(0, day(2027, 3, 1), day(2027, 3, 31), None, NY);
        let ends: Vec<String> = out.iter().map(|entry| show(entry.end)).collect();
        assert_eq!(
            ends,
            ["2027-03-14 07:00", "2027-03-15 06:00", "2027-03-16 06:00"]
        );
    }

    #[test]
    fn an_event_with_no_length_still_lands_in_the_window() {
        let feed = event("UID:a\nDTSTART;TZID=Asia/Tokyo:20261222T000000\nSUMMARY:幅なし");
        // 窓の始まりちょうど。
        assert_eq!(
            feed.expand(0, day(2026, 12, 22), day(2026, 12, 22), None, JST)
                .len(),
            1
        );
        // 窓の終わりの次の日。
        assert!(
            feed.expand(0, day(2026, 12, 20), day(2026, 12, 21), None, JST)
                .is_empty()
        );
    }

    #[test]
    fn an_empty_window_gives_nothing() {
        let feed = event("UID:a\nDTSTART;VALUE=DATE:20261222\nSUMMARY:終日");
        // until が from より前。
        assert!(
            feed.expand(0, day(2026, 12, 31), day(2026, 12, 1), None, JST)
                .is_empty()
        );
    }

    // ここから下の期待値は、Python の `dateutil.rrule` に同じ規則を展開させて、その出力を写したもの。
    // 規則を変えるときは、同じようにして出し直す。

    /// その回を `YYYY-MM-DDTHH:MM:SS±HH:MM` の形で並べる。dateutil の出し方に合わせる。
    fn offsets(entries: &[Entry], zone: Zone) -> Vec<String> {
        entries
            .iter()
            .map(|e| {
                let naive = to_naive(e.start.date)
                    .and_then(|d| {
                        d.and_hms_opt(
                            u32::from(e.start.hour()),
                            u32::from(e.start.minute_of_hour()),
                            0,
                        )
                    })
                    .unwrap_or_default();
                match localize(zone, naive) {
                    Some(at) => at.format("%Y-%m-%dT%H:%M:%S%:z").to_string(),
                    None => "よめない".to_owned(),
                }
            })
            .collect()
    }

    #[test]
    fn weekly_byday_matches_dateutil() {
        let feed = event(
            "UID:a\nDTSTART;TZID=Asia/Tokyo:20261207T093000\n\
             RRULE:FREQ=WEEKLY;BYDAY=MO,WE,FR;COUNT=10\nSUMMARY:週",
        );
        let out = feed.expand(0, day(2026, 12, 1), day(2027, 2, 28), None, JST);
        assert_eq!(
            offsets(&out, JST),
            [
                "2026-12-07T09:30:00+09:00",
                "2026-12-09T09:30:00+09:00",
                "2026-12-11T09:30:00+09:00",
                "2026-12-14T09:30:00+09:00",
                "2026-12-16T09:30:00+09:00",
                "2026-12-18T09:30:00+09:00",
                "2026-12-21T09:30:00+09:00",
                "2026-12-23T09:30:00+09:00",
                "2026-12-25T09:30:00+09:00",
                "2026-12-28T09:30:00+09:00",
            ]
        );
    }

    #[test]
    fn monthly_nth_weekday_matches_dateutil() {
        let feed = event(
            "UID:a\nDTSTART;TZID=Asia/Tokyo:20261208T190000\n\
             RRULE:FREQ=MONTHLY;BYDAY=2TU;COUNT=6\nSUMMARY:第2火曜",
        );
        let out = feed.expand(0, day(2026, 12, 1), day(2027, 6, 30), None, JST);
        assert_eq!(
            offsets(&out, JST),
            [
                "2026-12-08T19:00:00+09:00",
                "2027-01-12T19:00:00+09:00",
                "2027-02-09T19:00:00+09:00",
                "2027-03-09T19:00:00+09:00",
                "2027-04-13T19:00:00+09:00",
                "2027-05-11T19:00:00+09:00",
            ]
        );
    }

    #[test]
    fn yearly_matches_dateutil() {
        let feed = event(
            "UID:a\nDTSTART;TZID=Asia/Tokyo:20260101T000000\n\
             RRULE:FREQ=YEARLY;COUNT=4\nSUMMARY:毎年",
        );
        let out = feed.expand(0, day(2026, 1, 1), day(2030, 12, 31), None, JST);
        assert_eq!(
            offsets(&out, JST),
            [
                "2026-01-01T00:00:00+09:00",
                "2027-01-01T00:00:00+09:00",
                "2028-01-01T00:00:00+09:00",
                "2029-01-01T00:00:00+09:00",
            ]
        );
    }

    #[test]
    fn a_zoned_start_with_a_utc_until_matches_dateutil() {
        let feed = event(
            "UID:a\nDTSTART;TZID=Asia/Tokyo:20261222T140000\n\
             RRULE:FREQ=WEEKLY;BYDAY=TU;UNTIL=20270210T000000Z\nSUMMARY:火曜",
        );
        let out = feed.expand(0, day(2026, 12, 1), day(2027, 3, 31), None, JST);
        assert_eq!(
            offsets(&out, JST),
            [
                "2026-12-22T14:00:00+09:00",
                "2026-12-29T14:00:00+09:00",
                "2027-01-05T14:00:00+09:00",
                "2027-01-12T14:00:00+09:00",
                "2027-01-19T14:00:00+09:00",
                "2027-01-26T14:00:00+09:00",
                "2027-02-02T14:00:00+09:00",
                "2027-02-09T14:00:00+09:00",
            ]
        );
    }

    #[test]
    fn a_zoned_exdate_removes_the_right_turns() {
        let feed = event(
            "UID:a\nDTSTART;TZID=Asia/Tokyo:20261222T080000\n\
             RRULE:FREQ=DAILY;COUNT=5\n\
             EXDATE;TZID=Asia/Tokyo:20261224T080000,20261226T080000\nSUMMARY:朝",
        );
        let out = feed.expand(0, day(2026, 12, 1), day(2027, 1, 31), None, JST);
        assert_eq!(
            offsets(&out, JST),
            [
                "2026-12-22T08:00:00+09:00",
                "2026-12-23T08:00:00+09:00",
                "2026-12-25T08:00:00+09:00",
            ]
        );
    }

    #[test]
    fn an_all_day_rule_matches_dateutil() {
        let feed = event(
            "UID:a\nDTSTART;VALUE=DATE:20261226\nDTEND;VALUE=DATE:20261227\n\
             RRULE:FREQ=WEEKLY;BYDAY=SA;COUNT=5\nSUMMARY:土曜",
        );
        let out = feed.expand(0, day(2026, 12, 1), day(2027, 2, 28), None, JST);
        assert_eq!(
            starts(&out),
            [
                "2026-12-26 00:00",
                "2027-01-02 00:00",
                "2027-01-09 00:00",
                "2027-01-16 00:00",
                "2027-01-23 00:00",
            ]
        );
        assert!(out.iter().all(|e| e.all_day));
        assert_eq!(
            out.first().map(|e| e.end),
            Some(Stamp::new(day(2026, 12, 27), 0))
        );
    }

    #[test]
    fn a_rule_across_a_dst_change_matches_dateutil() {
        // America/New_York は 2027-03-14 に夏時間へ移る。壁時計は 23:30 のまま。
        let feed = event(
            "UID:a\nDTSTART;TZID=America/New_York:20270228T233000\n\
             RRULE:FREQ=WEEKLY;BYDAY=SU;COUNT=6\nSUMMARY:日曜の夜",
        );
        let out = feed.expand(0, day(2027, 2, 1), day(2027, 5, 31), None, NY);
        assert_eq!(
            offsets(&out, NY),
            [
                "2027-02-28T23:30:00-05:00",
                "2027-03-07T23:30:00-05:00",
                "2027-03-14T23:30:00-04:00",
                "2027-03-21T23:30:00-04:00",
                "2027-03-28T23:30:00-04:00",
                "2027-04-04T23:30:00-04:00",
            ]
        );
    }

    #[test]
    fn a_dst_rule_seen_from_tokyo_keeps_the_same_instants() {
        // 同じ繰り返しを JST で出すと、夏時間の切り替えで壁時計が1時間ずれる。
        let feed = event(
            "UID:a\nDTSTART;TZID=America/New_York:20270228T233000\n\
             RRULE:FREQ=WEEKLY;BYDAY=SU;COUNT=6\nSUMMARY:日曜の夜",
        );
        let out = feed.expand(0, day(2027, 2, 1), day(2027, 5, 31), None, JST);
        assert_eq!(
            starts(&out),
            [
                "2027-03-01 13:30",
                "2027-03-08 13:30",
                "2027-03-15 12:30",
                "2027-03-22 12:30",
                "2027-03-29 12:30",
                "2027-04-05 12:30",
            ]
        );
    }

    #[test]
    fn a_long_feed_is_quick_enough() {
        use std::time::Instant;

        // `S/p38/feed/jp.ics` と同じくらいの大きさ。終日が 300 件。
        let mut small = String::from("BEGIN:VCALENDAR\nX-WR-CALNAME:祝日ふう\n");
        let mut date = Date::new(2026, 1, 1);
        for i in 0..300 {
            let next = plus_days(date, 1);
            small.push_str(&format!(
                "BEGIN:VEVENT\nDTSTART;VALUE=DATE:{:04}{:02}{:02}\nDTEND;VALUE=DATE:{:04}{:02}{:02}\n\
                 DTSTAMP:20261221T150552Z\nUID:{i}_x@example.invalid\nCLASS:PUBLIC\n\
                 DESCRIPTION:長い説明の行をここに置く\\n2行目\nSEQUENCE:0\nSTATUS:CONFIRMED\n\
                 SUMMARY:予定{i}\nTRANSP:TRANSPARENT\nEND:VEVENT\n",
                date.year, date.month, date.day, next.year, next.month, next.day
            ));
            date = plus_days(date, if i % 3 == 0 { 2 } else { 1 });
        }
        small.push_str("END:VCALENDAR\n");

        // 手で作った大きなもの。1万件、うち繰り返し 500 件。
        let mut big = String::from("BEGIN:VCALENDAR\nX-WR-CALNAME:大きい\n");
        for i in 0..10_000u32 {
            let start = plus_days(Date::new(2026, 1, 1), i % 700);
            let rule = if i < 500 {
                "RRULE:FREQ=WEEKLY;BYDAY=MO,WE,FR;COUNT=60\n"
            } else {
                ""
            };
            big.push_str(&format!(
                "BEGIN:VEVENT\nUID:big{i}@example.invalid\n\
                 DTSTART;TZID=Asia/Tokyo:{:04}{:02}{:02}T{:02}0000\n\
                 DTEND;TZID=Asia/Tokyo:{:04}{:02}{:02}T{:02}3000\n\
                 {rule}SUMMARY:予定{i}\nLOCATION:どこか\nEND:VEVENT\n",
                start.year,
                start.month,
                start.day,
                8 + i % 10,
                start.year,
                start.month,
                start.day,
                8 + i % 10,
            ));
        }
        big.push_str("END:VCALENDAR\n");

        for (name, body, from, until) in [
            (
                "祝日ふう 300 件",
                &small,
                day(2026, 12, 1),
                day(2027, 1, 31),
            ),
            (
                "1万件（繰り返し 500）",
                &big,
                day(2026, 12, 1),
                day(2027, 1, 31),
            ),
        ] {
            let at = Instant::now();
            let parsed = Feed::parse(body);
            let read = at.elapsed();
            let at = Instant::now();
            let out = parsed.expand(0, from, until, None, JST);
            let grown = at.elapsed();
            let at = Instant::now();
            let agenda = Agenda::new(out);
            let built = at.elapsed();
            println!(
                "{name}: 本文 {} KiB, 読み {read:?} ({} 件, 捨て {}), 展開 {grown:?} ({} 件), 日ごと {built:?}",
                body.len() / 1024,
                parsed.len(),
                parsed.dropped(),
                agenda.len()
            );
            assert_eq!(parsed.dropped(), 0, "{name}");
        }
    }
}
