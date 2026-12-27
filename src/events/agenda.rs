//! 展開した予定を、1日ごとに引ける形にまとめる。

use super::{Date, Entry, Stamp, day_key, plus_days};
use std::collections::BTreeMap;

/// 1件の予定が点を出す日数の上限。これより長い予定は、先頭の日に寄せて出す。
const MAX_DAYS_PER_ENTRY: u32 = 400;

/// 1日ごとに引ける予定。
#[derive(Debug, Default, Clone)]
pub struct Agenda {
    /// 始まりの順。
    entries: Vec<Entry>,
    /// 日付の順。中身は `entries` の番号で、小さい順。
    days: Vec<Row>,
}

#[derive(Debug, Clone)]
struct Row {
    key: u32,
    date: Date,
    items: Vec<usize>,
}

/// 1日分。
#[derive(Debug, Clone)]
pub struct Day<'a> {
    pub date: Date,
    pub entries: Vec<&'a Entry>,
}

impl Agenda {
    /// `entries` をまとめる。何本のカレンダーの分を混ぜてもよい。
    pub fn new(mut entries: Vec<Entry>) -> Self {
        entries.sort_by_key(|entry| entry.start);
        let mut rows: BTreeMap<u32, Row> = BTreeMap::new();
        for (at, entry) in entries.iter().enumerate() {
            let mut date = entry.start.date;
            for _ in 0..covered_days(entry) {
                rows.entry(day_key(date))
                    .or_insert_with(|| Row {
                        key: day_key(date),
                        date,
                        items: Vec::new(),
                    })
                    .items
                    .push(at);
                date = plus_days(date, 1);
            }
        }
        Self {
            entries,
            days: rows.into_values().collect(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 全部で何件か。
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// `date` に点を出すカレンダーの番号。小さい順、重複なし。
    pub fn marks(&self, date: Date) -> Vec<usize> {
        let Some(row) = self.row(day_key(date)) else {
            return Vec::new();
        };
        let mut out: Vec<usize> = row
            .items
            .iter()
            .filter_map(|at| self.entries.get(*at))
            .map(|entry| entry.calendar)
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// `now` に終わっていない予定を、出す順に日ごとにまとめる。
    ///
    /// 先頭の日は `now.date`。予定のない日は飛ばす。各日の中は始まりの順。
    /// `now.date` より前に始まって、まだ終わっていない予定は、先頭の日の先頭に出す。
    pub fn days_from(&self, now: Stamp) -> Vec<Day<'_>> {
        let today = day_key(now.date);
        let mut out: Vec<Day<'_>> = Vec::new();

        // 先頭の日。今日の分に、今日より前に始まってまだ続いているものを足す。
        let mut first = self.carried(now, today);
        if let Some(row) = self.row(today) {
            first.extend(self.live(row, now));
        }
        if !first.is_empty() {
            first.sort_by_key(|entry| entry.start);
            out.push(Day {
                date: now.date,
                entries: first,
            });
        }

        for row in self.days.iter().filter(|row| row.key > today) {
            let entries = self.live(row, now);
            if !entries.is_empty() {
                out.push(Day {
                    date: row.date,
                    entries,
                });
            }
        }
        out
    }

    fn row(&self, key: u32) -> Option<&Row> {
        self.days
            .binary_search_by_key(&key, |row| row.key)
            .ok()
            .and_then(|at| self.days.get(at))
    }

    /// その日に出す予定。終日はその日が `now.date` 以降なら残し、時刻ありは終わっていなければ残す。
    fn live(&self, row: &Row, now: Stamp) -> Vec<&Entry> {
        row.items
            .iter()
            .filter_map(|at| self.entries.get(*at))
            .filter(|entry| entry.all_day || entry.end > now)
            .collect()
    }

    /// 今日より前に始まって、まだ終わっていない予定。今日の分にすでに入っているものは外す。
    fn carried(&self, now: Stamp, today: u32) -> Vec<&Entry> {
        let known = self
            .row(today)
            .map(|row| row.items.as_slice())
            .unwrap_or(&[]);
        self.entries
            .iter()
            .enumerate()
            .take_while(|(_, entry)| day_key(entry.start.date) < today)
            .filter(|(at, entry)| entry.end > now && known.binary_search(at).is_err())
            .map(|(_, entry)| entry)
            .collect()
    }
}

/// その予定が点を出す日数。
fn covered_days(entry: &Entry) -> u32 {
    if !entry.all_day {
        // 時刻の予定は、日をまたいでも始まりの日だけ。
        return 1;
    }
    let days = super::days_between(entry.start.date, entry.end.date);
    days.clamp(1, MAX_DAYS_PER_ENTRY)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(year: u16, month: u8, d: u8) -> Date {
        Date::new(year, month, d)
    }

    fn timed(date: Date, from: u16, to: Stamp, calendar: usize, summary: &str) -> Entry {
        Entry {
            start: Stamp::new(date, from),
            end: to,
            all_day: false,
            summary: summary.to_owned(),
            location: String::new(),
            calendar,
        }
    }

    fn all_day(from: Date, to: Date, calendar: usize, summary: &str) -> Entry {
        Entry {
            start: Stamp::new(from, 0),
            end: Stamp::new(to, 0),
            all_day: true,
            summary: summary.to_owned(),
            location: String::new(),
            calendar,
        }
    }

    fn names<'a>(days: &'a [Day<'a>]) -> Vec<(String, Vec<&'a str>)> {
        days.iter()
            .map(|d| {
                (
                    format!("{:04}-{:02}-{:02}", d.date.year, d.date.month, d.date.day),
                    d.entries.iter().map(|e| e.summary.as_str()).collect(),
                )
            })
            .collect()
    }

    #[test]
    fn an_empty_agenda_says_so() {
        let agenda = Agenda::new(Vec::new());
        assert!(agenda.is_empty());
        assert_eq!(agenda.len(), 0);
        assert!(agenda.marks(day(2026, 12, 22)).is_empty());
        assert!(
            agenda
                .days_from(Stamp::new(day(2026, 12, 22), 0))
                .is_empty()
        );
    }

    #[test]
    fn an_all_day_event_shows_on_every_day_it_covers() {
        let agenda = Agenda::new(vec![all_day(
            day(2026, 12, 23),
            day(2026, 12, 26),
            0,
            "三日間",
        )]);
        assert_eq!(agenda.len(), 1);
        for d in [23u8, 24, 25] {
            assert_eq!(agenda.marks(day(2026, 12, d)), [0], "12/{d}");
        }
        // DTEND の日には出ない。
        assert!(agenda.marks(day(2026, 12, 26)).is_empty());
        assert!(agenda.marks(day(2026, 12, 22)).is_empty());
    }

    #[test]
    fn a_timed_event_shows_only_on_the_day_it_starts() {
        // 22 日 22:00 から 23 日 02:00 まで。
        let agenda = Agenda::new(vec![timed(
            day(2026, 12, 22),
            22 * 60,
            Stamp::new(day(2026, 12, 23), 120),
            1,
            "夜ふかし",
        )]);
        assert_eq!(agenda.marks(day(2026, 12, 22)), [1]);
        assert!(agenda.marks(day(2026, 12, 23)).is_empty());
    }

    #[test]
    fn days_from_puts_an_unfinished_event_at_the_front() {
        let entries = vec![
            // 昨日の夜から今日の朝まで。
            timed(
                day(2026, 12, 21),
                22 * 60,
                Stamp::new(day(2026, 12, 22), 120),
                0,
                "夜ふかし",
            ),
            // 昨日のうちに終わった。
            timed(
                day(2026, 12, 21),
                10 * 60,
                Stamp::new(day(2026, 12, 21), 11 * 60),
                0,
                "終わった",
            ),
            timed(
                day(2026, 12, 22),
                9 * 60,
                Stamp::new(day(2026, 12, 22), 10 * 60),
                0,
                "朝",
            ),
            timed(
                day(2026, 12, 22),
                15 * 60,
                Stamp::new(day(2026, 12, 22), 16 * 60),
                0,
                "昼",
            ),
        ];
        let agenda = Agenda::new(entries);
        let days = agenda.days_from(Stamp::new(day(2026, 12, 22), 60));
        assert_eq!(
            names(&days),
            [("2026-12-22".to_owned(), vec!["夜ふかし", "朝", "昼"])]
        );
    }

    #[test]
    fn days_from_drops_what_has_already_ended() {
        let entries = vec![
            timed(
                day(2026, 12, 22),
                9 * 60,
                Stamp::new(day(2026, 12, 22), 10 * 60),
                0,
                "朝",
            ),
            timed(
                day(2026, 12, 22),
                15 * 60,
                Stamp::new(day(2026, 12, 22), 16 * 60),
                0,
                "昼",
            ),
        ];
        let agenda = Agenda::new(entries);
        // 10:00 ちょうどは、終わったとみなす。
        let days = agenda.days_from(Stamp::new(day(2026, 12, 22), 10 * 60));
        assert_eq!(names(&days), [("2026-12-22".to_owned(), vec!["昼"])]);
        // どちらも終わったら、その日は出ない。
        assert!(
            agenda
                .days_from(Stamp::new(day(2026, 12, 22), 23 * 60))
                .is_empty()
        );
    }

    #[test]
    fn days_from_skips_days_with_nothing() {
        let entries = vec![
            timed(
                day(2026, 12, 22),
                9 * 60,
                Stamp::new(day(2026, 12, 22), 10 * 60),
                0,
                "今日",
            ),
            timed(
                day(2026, 12, 25),
                9 * 60,
                Stamp::new(day(2026, 12, 25), 10 * 60),
                0,
                "三日後",
            ),
            all_day(day(2027, 1, 1), day(2027, 1, 2), 1, "元日"),
        ];
        let agenda = Agenda::new(entries);
        let days = agenda.days_from(Stamp::new(day(2026, 12, 22), 0));
        assert_eq!(
            names(&days),
            [
                ("2026-12-22".to_owned(), vec!["今日"]),
                ("2026-12-25".to_owned(), vec!["三日後"]),
                ("2027-01-01".to_owned(), vec!["元日"]),
            ]
        );
    }

    #[test]
    fn days_from_starts_at_today_even_when_today_is_empty() {
        let entries = vec![timed(
            day(2026, 12, 25),
            9 * 60,
            Stamp::new(day(2026, 12, 25), 10 * 60),
            0,
            "三日後",
        )];
        let agenda = Agenda::new(entries);
        let days = agenda.days_from(Stamp::new(day(2026, 12, 22), 0));
        // 今日は空なので飛ばす。昨日までは出さない。
        assert_eq!(names(&days), [("2026-12-25".to_owned(), vec!["三日後"])]);
    }

    #[test]
    fn an_all_day_event_in_the_middle_of_its_span_is_not_doubled() {
        let entries = vec![
            all_day(day(2026, 12, 21), day(2026, 12, 25), 0, "連休"),
            timed(
                day(2026, 12, 22),
                9 * 60,
                Stamp::new(day(2026, 12, 22), 10 * 60),
                1,
                "朝",
            ),
        ];
        let agenda = Agenda::new(entries);
        let days = agenda.days_from(Stamp::new(day(2026, 12, 22), 0));
        assert_eq!(
            names(&days),
            [
                ("2026-12-22".to_owned(), vec!["連休", "朝"]),
                ("2026-12-23".to_owned(), vec!["連休"]),
                ("2026-12-24".to_owned(), vec!["連休"]),
            ]
        );
    }

    #[test]
    fn marks_come_back_small_first_without_repeats() {
        let date = day(2026, 12, 22);
        let entries = vec![
            timed(date, 9 * 60, Stamp::new(date, 10 * 60), 3, "三"),
            timed(date, 11 * 60, Stamp::new(date, 12 * 60), 1, "一"),
            timed(date, 13 * 60, Stamp::new(date, 14 * 60), 3, "三のふたつ目"),
            timed(date, 15 * 60, Stamp::new(date, 16 * 60), 0, "零"),
            all_day(date, plus_days(date, 1), 1, "一の終日"),
        ];
        assert_eq!(Agenda::new(entries).marks(date), [0, 1, 3]);
    }

    #[test]
    fn a_very_long_all_day_event_still_shows_on_the_first_day() {
        // 400 日を超える終日は、先頭の日に寄せて出す。
        let start = day(2020, 1, 1);
        let agenda = Agenda::new(vec![all_day(start, day(2030, 1, 1), 0, "長い")]);
        assert_eq!(agenda.marks(start), [0]);
        assert_eq!(agenda.marks(plus_days(start, 399)), [0]);
        assert!(agenda.marks(plus_days(start, 400)).is_empty());
        // 点が出ない日でも、days_from は先頭に繰り越す。
        let days = agenda.days_from(Stamp::new(day(2026, 12, 22), 0));
        assert_eq!(names(&days), [("2026-12-22".to_owned(), vec!["長い"])]);
    }

    #[test]
    fn entries_sort_by_start_even_when_given_out_of_order() {
        let date = day(2026, 12, 22);
        let entries = vec![
            timed(date, 15 * 60, Stamp::new(date, 16 * 60), 0, "昼"),
            timed(date, 9 * 60, Stamp::new(date, 10 * 60), 0, "朝"),
        ];
        let agenda = Agenda::new(entries);
        let days = agenda.days_from(Stamp::new(date, 0));
        assert_eq!(names(&days), [("2026-12-22".to_owned(), vec!["朝", "昼"])]);
    }

    #[test]
    fn debug_never_says_what_the_entries_say() {
        let date = day(2026, 12, 22);
        let agenda = Agenda::new(vec![Entry {
            start: Stamp::new(date, 9 * 60),
            end: Stamp::new(date, 10 * 60),
            all_day: false,
            summary: "ひみつの打ち合わせ".to_owned(),
            location: "ひみつの会議室".to_owned(),
            calendar: 0,
        }]);
        let days = agenda.days_from(Stamp::new(date, 0));
        for text in [format!("{agenda:?}"), format!("{days:?}")] {
            assert!(!text.contains("ひみつの打ち合わせ"), "{text}");
            assert!(!text.contains("ひみつの会議室"), "{text}");
        }
    }

    #[test]
    fn an_all_day_event_stays_all_day_long() {
        let agenda = Agenda::new(vec![all_day(
            day(2026, 12, 22),
            day(2026, 12, 23),
            0,
            "終日",
        )]);
        // 23:59 でも残る。
        let days = agenda.days_from(Stamp::new(day(2026, 12, 22), 1439));
        assert_eq!(names(&days), [("2026-12-22".to_owned(), vec!["終日"])]);
        // 次の日には出ない。
        assert!(
            agenda
                .days_from(Stamp::new(day(2026, 12, 23), 0))
                .is_empty()
        );
    }
}
