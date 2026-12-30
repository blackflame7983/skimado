//! 予定を取ってきて、出せる形にして持つ。
//!
//! 取ってくる所（`platform::http`）と、見せる所（`widgets::events`）を分ける。本文も予定も、
//! ディスクに書かない。ログに残すのは、カレンダーの番号、件数、かかった時間、失敗の種類まで。

use std::{
    fmt,
    sync::{Arc, Mutex, TryLockError},
    time::{Duration, Instant},
};

use crate::{
    config::{Calendar, ProtectedUrl, Rgb, calendar_color},
    date::Date,
    events::{Agenda, Feed, Stamp, Zone},
    platform::{
        clock::LocalTime,
        http::{self, FetchError},
        protect::{self, ProtectError},
    },
};

/// 読み直す間。
const EVERY: Duration = Duration::from_secs(15 * 60);
/// 失敗したあと、やり直すまでの間。続けて失敗すると、後ろのものになる。
const RETRY: [Duration; 3] = [
    Duration::from_secs(60),
    Duration::from_secs(5 * 60),
    Duration::from_secs(15 * 60),
];
/// 今日から何日先までを展開するか。カレンダーの月と、予定の一覧の両方が収まる。
const AHEAD: u16 = 31;
/// 読めなくなってから、最後に読めた時刻を添えるまでの時間。分。
const STALE: u32 = 60;
/// 捨てた読み込みがまだ終わっていないときに、やり直すまでの間。
const BUSY: Duration = Duration::from_secs(3);

/// 予定の今の様子。見せる側は、これだけを読む。
#[derive(Clone, Default)]
pub struct Schedule {
    agenda: Arc<Agenda>,
    /// カレンダーごとの色。設定の順。
    colors: Arc<Vec<Rgb>>,
    state: State,
    /// 最後に全部のカレンダーを読めた時刻。
    read_at: Option<Stamp>,
}

/// 予定を出せるか、出せないか。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum State {
    /// `[[calendars]]` がない。
    #[default]
    Missing,
    /// まだ一度も読めていない。
    Loading,
    /// 全部読めた。
    Ready,
    /// 読めないカレンダーがある。前に読めたものは `agenda` に残る。
    Failed,
}

impl Schedule {
    pub fn agenda(&self) -> &Agenda {
        &self.agenda
    }

    pub fn state(&self) -> State {
        self.state
    }

    /// カレンダーの数。0 なら、点も予定も出さない。
    pub fn calendars(&self) -> usize {
        self.colors.len()
    }

    /// `index` 番目のカレンダーの色。
    pub fn color(&self, index: usize) -> Rgb {
        self.colors
            .get(index)
            .copied()
            .unwrap_or_else(|| calendar_color(index))
    }

    /// 読めなくなって `STALE` 分を超えたときの、最後に読めた時刻。
    pub fn stale_since(&self, now: Stamp) -> Option<Stamp> {
        let read_at = self.read_at?;
        let is_old = read_at.minutes_until(now) > STALE;
        (self.state == State::Failed && is_old).then_some(read_at)
    }

    /// 単体テストのために、予定をそのまま持つ `Schedule` を作る。
    #[cfg(test)]
    pub fn of(agenda: Agenda, colors: Vec<Rgb>, state: State) -> Self {
        Self {
            agenda: Arc::new(agenda),
            colors: Arc::new(colors),
            state,
            read_at: None,
        }
    }

    #[cfg(test)]
    pub fn set_read_at(&mut self, read_at: Option<Stamp>) {
        self.read_at = read_at;
    }
}

/// 件数、時刻、様子だけを出す。予定の題名と場所は出さない。
impl fmt::Debug for Schedule {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Schedule")
            .field("events", &self.agenda.len())
            .field("calendars", &self.colors.len())
            .field("state", &self.state)
            .field("read_at", &self.read_at)
            .finish()
    }
}

/// 取ってこられなかった理由。URL も予定の中身も含まない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    /// 設定ファイルの URL を戻せない。
    Sealed(ProtectError),
    Fetch(FetchError),
}

impl Trouble {
    /// ログに残す言葉。URL も予定の中身も含まない。
    fn reason(self) -> String {
        match self {
            Self::Sealed(error) => error.reason().to_owned(),
            Self::Fetch(error) => error.reason(),
        }
    }
}

/// 次にすること。
pub enum Step {
    /// このカレンダーを、今すぐ読む。最後の日付は、展開する範囲の始まり。
    ///
    /// 読む側は、この日より前に終わる繰り返しでない予定を、上限に数えずに捨てる。
    /// Google の非公開 URL には何年も前の予定が並ぶので、そうしないと上限が
    /// 過去で埋まり、これからの予定が落ちる。
    Read(usize, ProtectedUrl, Date),
    /// 読めた本文を、背景で展開し直す。描画のスレッドでは行わない。
    ///
    /// 最後の数は、`store_agenda` に返す番号。捨てられた展開と、古くなった結果を見分ける。
    Build(Vec<(usize, Arc<Feed>)>, Date, Date, u64),
    /// これだけ待ってから、もう一度聞く。
    Wait(Duration),
}

/// 件数と日付だけを出す。本文には予定の題名が入っている。
impl fmt::Debug for Step {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read(index, _, since) => write!(formatter, "Read({index}, {since:?}..)"),
            Self::Build(feeds, from, until, token) => {
                write!(
                    formatter,
                    "Build({} feeds, {from:?}..{until:?}, {token})",
                    feeds.len()
                )
            }
            Self::Wait(wait) => write!(formatter, "Wait({wait:?})"),
        }
    }
}

/// 1本のカレンダーを読んだ結果。
pub enum Got {
    /// 読めた。
    Feed(Feed),
    /// 読めなかった。やり直すまでの間を、続けて失敗した回数で決める。
    Trouble(Trouble),
    /// 捨てた前の読み込みが、まだ終わっていない。失敗には数えない。
    Busy,
}

/// 件数だけを出す。`Feed` には予定の題名が入っている。
impl fmt::Debug for Got {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Feed(feed) => write!(formatter, "Feed({} events)", feed.len()),
            Self::Trouble(trouble) => write!(formatter, "Trouble({trouble:?})"),
            Self::Busy => formatter.write_str("Busy"),
        }
    }
}

/// カレンダー1本の様子。
#[derive(Default)]
struct Slot {
    /// 読めた本文。読めなくなっても残す。展開は背景で行うので `Arc` で渡す。
    feed: Option<Arc<Feed>>,
    /// 次に読む時刻。なければ、すぐに読む。
    due: Option<Instant>,
    /// 続けて失敗した回数。
    failures: usize,
    /// 最後に読めた時刻。
    read_at: Option<Stamp>,
}

/// 件数、時刻、回数だけを出す。本文の中身は出さない。
impl fmt::Debug for Slot {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Slot")
            .field("events", &self.feed.as_ref().map(|feed| feed.len()))
            .field("due", &self.due)
            .field("failures", &self.failures)
            .field("read_at", &self.read_at)
            .finish()
    }
}

/// 設定のカレンダーを、順に読み続ける。`Live` が、使うタイルが見えている間だけ動かす。
#[derive(Default)]
pub struct Calendars {
    config: Arc<Vec<Calendar>>,
    /// `config` と同じ長さ。
    slots: Vec<Slot>,
    schedule: Schedule,
    /// 今の日付。変わったら、通信せずに展開し直す。
    today: Option<Date>,
    /// 展開を頼んだ回数。本文か日付が変わるたびに進む。`Step::Build` に載せて渡す。
    asked: u64,
    /// 入れた `Agenda` の番号。`asked` と違えば、展開し直すことが残っている。
    ///
    /// 頼んだときではなく、結果を入れたときに合わせる。背景の展開は捨てられることがあり、
    /// 頼んだ時点で落とすと、空の `Agenda` のまま「予定はありません」になってしまう。
    built: u64,
}

impl Calendars {
    pub fn schedule(&self) -> &Schedule {
        &self.schedule
    }

    /// 読むものがあるか。なければ、`Live` は読む処理を持たない。
    pub fn is_empty(&self) -> bool {
        self.config.is_empty()
    }

    /// 設定に合わせる。URL が変わったカレンダーだけを、すぐに読み直す。
    ///
    /// 名前と色だけの変更では読み直さない。変わったところがあれば `true`。
    pub fn follow(&mut self, config: Arc<Vec<Calendar>>, today: Date) -> bool {
        if self.config == config {
            return false;
        }
        let mut slots = Vec::with_capacity(config.len());
        for (index, calendar) in config.iter().enumerate() {
            // 同じ URL のカレンダーが前にもあれば、読んだものを引き継ぐ。
            let same = self
                .config
                .iter()
                .position(|last| last.url == calendar.url)
                .and_then(|at| self.slots.get_mut(at))
                .map(std::mem::take);
            slots.push(same.unwrap_or_default());
            let _ = index;
        }
        self.config = config;
        self.slots = slots;
        self.today = Some(today);
        self.asked += 1;
        self.restate();
        true
    }

    /// ほかのプロセスからの「今すぐ読んで」。全部を、すぐに読み直す。
    pub fn refresh_now(&mut self) {
        for slot in &mut self.slots {
            slot.due = None;
        }
    }

    /// 展開し直すことが残っていれば、その仕事。なければ `None`。
    ///
    /// 印は落とさない。落とすのは、`store_agenda` で結果を受け取ったとき。
    fn pending(&self) -> Option<Step> {
        let today = self.today?;
        if self.asked == self.built {
            return None;
        }
        let feeds = self
            .slots
            .iter()
            .enumerate()
            .filter_map(|(index, slot)| Some((index, slot.feed.clone()?)))
            .collect();
        let (from, until) = window(today);
        Some(Step::Build(feeds, from, until, self.asked))
    }

    /// 次にすること。展開が残っていれば、読むより先に返す。
    pub fn next(&mut self, now: Instant) -> Step {
        if let Some(step) = self.pending() {
            return step;
        }
        let due = |slot: &Slot| slot.due.unwrap_or(now);
        let earliest = self
            .slots
            .iter()
            .enumerate()
            .min_by_key(|(_, slot)| due(slot));
        let Some((index, slot)) = earliest else {
            // カレンダーがなければ、設定が変わるまで何もしない。
            return Step::Wait(EVERY);
        };
        let wait = due(slot).saturating_duration_since(now);
        if !wait.is_zero() {
            return Step::Wait(wait);
        }
        let Some(today) = self.today else {
            // 日付を知らないうちは読まない。カレンダーがあれば、`follow` が必ず入れている。
            return Step::Wait(EVERY);
        };
        // 次に読む時刻は、結果を入れるときに決める。ここで先へ進めると、捨てられた
        // 読み込みがやり直されないまま、最大 15 分「読み込んでいます」のままになる。
        // 読む処理は1本の逐次のループなので、読んでいる間に選び直されることはない。
        Step::Read(index, self.config[index].url.clone(), window(today).0)
    }

    /// 取ってきた結果を入れる。予定が変わったか、様子が変わったら `true`。
    pub fn store(&mut self, index: usize, got: Got, time: LocalTime) -> bool {
        let Some(slot) = self.slots.get_mut(index) else {
            // 入れる間に、設定からカレンダーが消えた。
            return false;
        };
        let now = Instant::now();
        match got {
            Got::Busy => {
                // 捨てた読み込みが終わるまで空ける。通信していないので、失敗には数えない。
                slot.due = Some(now + BUSY);
                return false;
            }
            Got::Feed(feed) => {
                log::info!(
                    "カレンダー {index}: {} 件を読みました（壊れ {}、上限超え {}、範囲外の過去 {}）",
                    feed.len(),
                    feed.dropped(),
                    feed.cut(),
                    feed.past()
                );
                slot.feed = Some(Arc::new(feed));
                slot.failures = 0;
                slot.read_at = Some(stamp(time));
                slot.due = Some(now + EVERY);
            }
            Got::Trouble(trouble) => {
                let wait = RETRY[slot.failures.min(RETRY.len() - 1)];
                log::warn!(
                    "カレンダー {index} を読めません（{}）。{} 秒後にやり直します",
                    trouble.reason(),
                    wait.as_secs()
                );
                slot.failures += 1;
                slot.due = Some(now + wait);
            }
        }
        self.today = Some(time.date);
        self.asked += 1;
        self.restate();
        true
    }

    /// 背景で展開した結果を入れる。`token` は `Step::Build` で渡した番号。
    ///
    /// 展開している間に新しい本文が届いたか日付が変わっていれば、入れはするが、展開し直す
    /// ことは残したままにする。どの理由で古くなった場合も、取りこぼさないため。
    pub fn store_agenda(&mut self, agenda: Agenda, token: u64) {
        self.schedule.agenda = Arc::new(agenda);
        self.built = self.built.max(token);
    }

    /// 単体テストのために、展開までその場で済ませる。
    #[cfg(test)]
    fn settle(&mut self) {
        while let Some(Step::Build(feeds, from, until, token)) = self.pending() {
            let agenda = build(&feeds, from, until);
            self.store_agenda(agenda, token);
        }
    }

    /// 日付が変わったら、取ってきた本文から展開し直す。変わらなければ `false`。
    pub fn retime(&mut self, today: Date) -> bool {
        if self.today == Some(today) {
            return false;
        }
        self.today = Some(today);
        self.asked += 1;
        self.restate();
        true
    }

    /// 色と様子を作り直す。展開はしないので、描画のスレッドで呼んでよい。
    fn restate(&mut self) {
        let read = self.slots.iter().filter(|slot| slot.feed.is_some()).count();
        let failing = self.slots.iter().any(|slot| slot.failures > 0);
        self.schedule = Schedule {
            agenda: Arc::clone(&self.schedule.agenda),
            colors: Arc::new(
                self.config
                    .iter()
                    .enumerate()
                    .map(|(index, one)| one.color.unwrap_or_else(|| calendar_color(index)))
                    .collect(),
            ),
            state: match (self.config.len(), read) {
                (0, _) => State::Missing,
                _ if failing => State::Failed,
                (all, read) if all == read => State::Ready,
                _ => State::Loading,
            },
            // 全部読めた中で、いちばん古い時刻。
            read_at: match read {
                0 => None,
                _ => self.slots.iter().filter_map(|slot| slot.read_at).min(),
            },
        };
    }
}

/// 読めた本文を展開して、日ごとの予定にまとめる。重いので、専用のスレッドで呼ぶ。
///
/// 断った予定は、取ってきたときに落としてあるので、ここでは誰のアドレスも要らない。
pub fn build(feeds: &[(usize, Arc<Feed>)], from: Date, until: Date) -> Agenda {
    let mut entries = Vec::new();
    for (index, feed) in feeds {
        entries.extend(feed.expand(*index, from, until, None, Zone::LOCAL));
    }
    Agenda::new(entries)
}

/// `today` を含む月の1日から、`AHEAD` 日先まで。
fn window(today: Date) -> (Date, Date) {
    let first = Date::new(today.year, today.month, 1);
    let mut until = today;
    for _ in 0..AHEAD {
        until = until.next();
    }
    (first, until)
}

fn stamp(time: LocalTime) -> Stamp {
    Stamp::new(
        time.date,
        u16::from(time.hour) * 60 + u16::from(time.minute),
    )
}

/// 今1本だけ読んでいることを表す錠。設計書の「1本ずつ順に読みます」を守る。
///
/// WinHTTP の同期の呼び出しは、`Task` を捨てても止まらず、最大 40 秒ほどスレッドを塞ぐ。
/// その間に作り直したループが同じカレンダーを読むと、同じ URL に2本の要求が出る。
static READING: Mutex<()> = Mutex::new(());

/// 暗号を戻して、1本のカレンダーを取ってくる。重いので、専用のスレッドで呼ぶ。
///
/// 前の読み込みがまだ終わっていなければ、何もせずに `Busy` を返す。
pub fn read(url: &ProtectedUrl, since: Date) -> Got {
    read_alone(&READING, url, since)
}

/// `read` の中身。錠を選べるのは、試験のためだけ。
fn read_alone(lock: &Mutex<()>, url: &ProtectedUrl, since: Date) -> Got {
    let _reading = match lock.try_lock() {
        Ok(guard) => guard,
        // 中で panic しても、次の読み込みまで止めない。守るのは、重ねて読まないことだけ。
        Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
        // 暗号を戻す前に見るので、2本目は何もしないで返る。
        Err(TryLockError::WouldBlock) => return Got::Busy,
    };
    match fetched(url, since) {
        Ok(feed) => Got::Feed(feed),
        Err(trouble) => Got::Trouble(trouble),
    }
}

/// 設定画面で、カレンダーを確かめた結果。
#[derive(Clone, PartialEq, Eq)]
pub struct Checked {
    /// 取ってきたカレンダーの名前。見せるのは設定画面だけ。
    pub name: Option<String>,
    /// 今から 31 日先までの、終わっていない予定の数。
    pub upcoming: usize,
}

/// 名前は伏せる。
impl fmt::Debug for Checked {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Checked")
            .field("named", &self.name.is_some())
            .field("upcoming", &self.upcoming)
            .finish()
    }
}

/// 設定画面が、貼られた URL を確かめる。重いので、背景のスレッドで呼ぶ。
///
/// 返す誤りは、利用者に見せる1行。URL を含まない。
pub fn check(url: &str, time: LocalTime) -> Result<Checked, String> {
    let (from, until) = window(time.date);
    let body = http::fetch(url).map_err(FetchError::reason)?;
    let mut feed = Feed::parse_since(&body, from);
    if let Some(me) = crate::events::calendar_id(url) {
        feed.forget_declined(&me);
    }
    let agenda = Agenda::new(feed.expand(0, from, until, None, Zone::LOCAL));
    let upcoming = agenda
        .days_from(stamp(time))
        .iter()
        .map(|day| day.entries.len())
        .sum();
    Ok(Checked {
        name: feed.name().map(str::to_owned),
        upcoming,
    })
}

/// 設定ファイルにある、暗号化した URL を確かめる。
pub fn check_sealed(url: &ProtectedUrl, time: LocalTime) -> Result<Checked, String> {
    let secret = protect::unprotect(url.base64()).map_err(|error| error.reason().to_owned())?;
    check(secret.expose(), time)
}

/// 暗号を戻して、取ってきて、読み解く。
///
/// URL とカレンダーの ID は、この関数の中だけにある。返す `Feed` には残らない。
fn fetched(url: &ProtectedUrl, since: Date) -> Result<Feed, Trouble> {
    let secret = protect::unprotect(url.base64()).map_err(Trouble::Sealed)?;
    let body = http::fetch(secret.expose()).map_err(Trouble::Fetch)?;
    // 範囲に関わらない過去は、上限に数えずに捨てる。
    let mut feed = Feed::parse_since(&body, since);
    if let Some(me) = crate::events::calendar_id(secret.expose()) {
        let declined = feed.forget_declined(&me);
        if declined > 0 {
            log::debug!("断った予定を {declined} 件に印を付けました");
        }
    }
    Ok(feed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::Rgb, events::Entry};

    fn calendars(urls: &[(&str, Option<u32>)]) -> Arc<Vec<Calendar>> {
        let one = |&(url, color): &(&str, Option<u32>)| Calendar {
            name: None,
            color: color.map(Rgb),
            url: ProtectedUrl::new(url),
        };
        Arc::new(urls.iter().map(one).collect())
    }

    fn at(year: u16, month: u8, day: u8) -> Date {
        Date::new(year, month, day)
    }

    fn feed(summary: &str, day: u8) -> Feed {
        let body = format!(
            "BEGIN:VCALENDAR\nX-WR-CALNAME:見本\nBEGIN:VEVENT\nUID:a\n\
             DTSTART;VALUE=DATE:202612{day:02}\nSUMMARY:{summary}\nEND:VEVENT\nEND:VCALENDAR\n"
        );
        Feed::parse(&body)
    }

    fn time(day: u8, hour: u8, minute: u8) -> LocalTime {
        use crate::platform::clock::HourStyle;
        LocalTime {
            date: at(2026, 12, day),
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

    #[test]
    fn the_window_covers_the_month_and_the_next_31_days() {
        assert_eq!(window(at(2026, 12, 22)), (at(2026, 12, 1), at(2027, 1, 22)));
        assert_eq!(window(at(2026, 1, 1)), (at(2026, 1, 1), at(2026, 2, 1)));
        assert_eq!(window(at(2024, 2, 29)), (at(2024, 2, 1), at(2024, 3, 31)));
    }

    #[test]
    fn colors_come_from_the_setting_or_the_order() {
        let mut live = Calendars::default();
        live.follow(
            calendars(&[("a", None), ("b", Some(0x112233))]),
            at(2026, 12, 22),
        );
        assert_eq!(live.schedule().color(0), calendar_color(0));
        assert_eq!(live.schedule().color(1), Rgb(0x112233));
        assert_eq!(live.schedule().calendars(), 2);
    }

    #[test]
    fn the_state_tells_what_to_write_in_one_line() {
        let mut live = Calendars::default();
        assert_eq!(live.schedule().state(), State::Missing);
        live.follow(calendars(&[("a", None), ("b", None)]), at(2026, 12, 22));
        assert_eq!(live.schedule().state(), State::Loading);
        live.store(0, Got::Feed(feed("ごみの日", 25)), time(22, 14, 20));
        live.settle();
        assert_eq!(
            live.schedule().state(),
            State::Loading,
            "1本はまだ読めていない"
        );
        assert_eq!(live.schedule().agenda().len(), 1, "読めた分は出す");
        live.store(
            1,
            Got::Trouble(Trouble::Sealed(ProtectError::Windows)),
            time(22, 14, 20),
        );
        assert_eq!(live.schedule().state(), State::Failed);
        live.store(1, Got::Feed(feed("会議", 26)), time(22, 14, 21));
        live.settle();
        assert_eq!(live.schedule().state(), State::Ready);
        assert_eq!(live.schedule().agenda().len(), 2);
    }

    #[test]
    fn a_calendar_that_was_read_stays_when_it_cannot_be_read_again() {
        let mut live = Calendars::default();
        live.follow(calendars(&[("a", None)]), at(2026, 12, 22));
        live.store(0, Got::Feed(feed("ごみの日", 25)), time(22, 14, 20));
        live.store(
            0,
            Got::Trouble(Trouble::Fetch(FetchError::Timeout)),
            time(22, 15, 30),
        );
        live.settle();
        assert_eq!(live.schedule().state(), State::Failed);
        assert_eq!(live.schedule().agenda().len(), 1, "前の予定が残る");
    }

    #[test]
    fn the_last_time_it_was_read_is_added_only_after_an_hour() {
        let mut live = Calendars::default();
        live.follow(calendars(&[("a", None)]), at(2026, 12, 22));
        live.store(0, Got::Feed(feed("ごみの日", 25)), time(22, 14, 20));
        let read_at = Stamp::new(at(2026, 12, 22), 14 * 60 + 20);
        // 読めている間は、添えない。
        assert_eq!(
            live.schedule()
                .stale_since(Stamp::new(at(2026, 12, 22), 20 * 60)),
            None
        );
        live.store(
            0,
            Got::Trouble(Trouble::Sealed(ProtectError::Windows)),
            time(22, 14, 30),
        );
        let since = |hour: u16, minute: u16| {
            live.schedule()
                .stale_since(Stamp::new(at(2026, 12, 22), hour * 60 + minute))
        };
        assert_eq!(since(15, 20), None, "ちょうど1時間");
        assert_eq!(since(15, 21), Some(read_at));
    }

    #[test]
    fn only_a_new_url_is_read_again() {
        let mut live = Calendars::default();
        live.follow(calendars(&[("a", None)]), at(2026, 12, 22));
        live.store(0, Got::Feed(feed("ごみの日", 25)), time(22, 14, 20));
        // 色だけを変えても、読んだものはそのまま。
        assert!(live.follow(calendars(&[("a", Some(0x112233))]), at(2026, 12, 22)));
        assert_eq!(live.schedule().state(), State::Ready);
        assert_eq!(live.schedule().color(0), Rgb(0x112233));
        live.settle();
        assert!(matches!(
            live.next(Instant::now()),
            Step::Wait(wait) if wait > Duration::from_secs(10 * 60)
        ));
        // URL を変えると、すぐに読み直す。
        live.follow(calendars(&[("b", None)]), at(2026, 12, 22));
        assert_eq!(live.schedule().state(), State::Loading);
        live.settle();
        assert!(matches!(live.next(Instant::now()), Step::Read(0, ..)));
    }

    #[test]
    fn a_failed_calendar_is_tried_again_after_one_five_and_fifteen_minutes() {
        let mut live = Calendars::default();
        live.follow(calendars(&[("a", None)]), at(2026, 12, 22));
        for expected in [60, 300, 900, 900] {
            live.settle();
            let now = Instant::now();
            let Step::Read(0, ..) = live.next(now) else {
                panic!("すぐに読む");
            };
            live.store(
                0,
                Got::Trouble(Trouble::Sealed(ProtectError::Windows)),
                time(22, 14, 20),
            );
            live.settle();
            let Step::Wait(wait) = live.next(Instant::now()) else {
                panic!("待つ");
            };
            let seconds = wait.as_secs();
            assert!((expected - 2..=expected).contains(&seconds), "{seconds}");
            // 待たずに、次の回へ進める。
            live.refresh_now();
        }
    }

    #[test]
    fn asking_now_reads_every_calendar_at_once() {
        let mut live = Calendars::default();
        live.follow(calendars(&[("a", None), ("b", None)]), at(2026, 12, 22));
        for index in [0, 1] {
            live.settle();
            let Step::Read(at, ..) = live.next(Instant::now()) else {
                panic!("すぐに読む");
            };
            assert_eq!(at, index);
            live.store(at, Got::Feed(feed("会議", 25)), time(22, 14, 20));
        }
        live.settle();
        assert!(matches!(live.next(Instant::now()), Step::Wait(_)));
        live.refresh_now();
        assert!(matches!(live.next(Instant::now()), Step::Read(0, ..)));
    }

    /// 展開は `Step::Build` で背景に出す。`store` と `retime` は展開しない。
    #[test]
    fn expanding_is_asked_for_as_its_own_step() {
        let mut live = Calendars::default();
        live.follow(calendars(&[("a", None)]), at(2026, 12, 22));
        live.store(0, Got::Feed(feed("ごみの日", 25)), time(22, 14, 20));
        assert_eq!(live.schedule().agenda().len(), 0, "まだ展開していない");
        let Step::Build(feeds, from, until, token) = live.next(Instant::now()) else {
            panic!("展開を頼む");
        };
        assert_eq!(feeds.len(), 1);
        assert_eq!((from, until), window(at(2026, 12, 22)));
        live.store_agenda(build(&feeds, from, until), token);
        assert_eq!(live.schedule().agenda().len(), 1);
        // 続けて聞いても、もう頼まない。
        assert!(matches!(live.next(Instant::now()), Step::Wait(_)));
        // 日付が変わると、また頼む。
        assert!(live.retime(at(2026, 12, 23)));
        assert!(matches!(live.next(Instant::now()), Step::Build(..)));
    }

    /// 捨てられた読み込みは、15 分待たずにやり直す。
    ///
    /// 見えなくなった、設定が変わった、「今すぐ読んで」が届いたときに、`Live` は読む処理を
    /// 捨てて作り直す。結果を受け取る前に捨てられると、ここが先へ進んでいた。
    #[test]
    fn a_dropped_read_is_asked_for_again_at_once() {
        let mut live = Calendars::default();
        live.follow(calendars(&[("a", None)]), at(2026, 12, 22));
        live.settle();
        assert!(matches!(live.next(Instant::now()), Step::Read(0, ..)));
        // 結果を入れないまま聞き直す。捨てられた読み込みの形。
        assert!(matches!(live.next(Instant::now()), Step::Read(0, ..)));
        assert_eq!(live.schedule().state(), State::Loading);
    }

    /// 捨てられた展開は、やり直す。空の `Agenda` のままにしない。
    #[test]
    fn a_dropped_build_is_asked_for_again_at_once() {
        let mut live = Calendars::default();
        live.follow(calendars(&[("a", None)]), at(2026, 12, 22));
        live.store(0, Got::Feed(feed("ごみの日", 25)), time(22, 14, 20));
        assert!(matches!(live.next(Instant::now()), Step::Build(..)));
        // 展開の結果を入れないまま聞き直す。捨てられた展開の形。
        let Step::Build(feeds, from, until, token) = live.next(Instant::now()) else {
            panic!("もう一度頼む");
        };
        assert_eq!(live.schedule().state(), State::Ready);
        assert_eq!(live.schedule().agenda().len(), 0, "まだ空");
        live.store_agenda(build(&feeds, from, until), token);
        assert_eq!(live.schedule().agenda().len(), 1, "入れれば出る");
        assert!(matches!(live.next(Instant::now()), Step::Wait(_)));
    }

    /// 展開している間に本文が届いたか日付が変わったら、古い結果で終わらせない。
    #[test]
    fn news_while_expanding_asks_for_another_expansion() {
        let mut live = Calendars::default();
        live.follow(calendars(&[("a", None)]), at(2026, 12, 22));
        live.store(0, Got::Feed(feed("ごみの日", 25)), time(22, 14, 20));
        let Step::Build(feeds, from, until, token) = live.next(Instant::now()) else {
            panic!("展開を頼む");
        };
        // 展開している間に、新しい本文が届いた。
        live.store(0, Got::Feed(feed("会議", 26)), time(22, 14, 30));
        live.store_agenda(build(&feeds, from, until), token);
        let Step::Build(feeds, from, until, token) = live.next(Instant::now()) else {
            panic!("新しい本文で、もう一度頼む");
        };
        // 展開している間に、日付が変わった。
        assert!(live.retime(at(2026, 12, 23)));
        live.store_agenda(build(&feeds, from, until), token);
        assert!(
            matches!(live.next(Instant::now()), Step::Build(..)),
            "新しい日付で、もう一度頼む"
        );
        live.settle();
        assert!(matches!(live.next(Instant::now()), Step::Wait(_)));
        assert_eq!(live.schedule().agenda().len(), 1);
    }

    /// 読むときに、展開する範囲の始まりを渡す。読む側は、それより前の過去を上限に数えない。
    #[test]
    fn a_read_carries_the_start_of_the_window() {
        let mut live = Calendars::default();
        live.follow(calendars(&[("a", None)]), at(2026, 12, 22));
        live.settle();
        let Step::Read(0, _, since) = live.next(Instant::now()) else {
            panic!("すぐに読む");
        };
        assert_eq!(since, window(at(2026, 12, 22)).0);
        // 日付が変わって月をまたぐと、渡す日も動く。
        live.retime(at(2027, 1, 5));
        live.settle();
        let Step::Read(0, _, since) = live.next(Instant::now()) else {
            panic!("すぐに読む");
        };
        assert_eq!(since, at(2027, 1, 1));
    }

    /// 前の読み込みが終わっていなければ、通信せずに `Busy` で返る。
    #[test]
    fn a_second_read_does_not_start_while_one_is_still_running() {
        let lock = Mutex::new(());
        // 戻せない URL。錠が取れていれば、通信の前に Sealed で返る。
        let url = ProtectedUrl::new("Zm9v!!!!");
        let since = at(2026, 12, 1);
        let held = lock.lock().unwrap();
        assert!(matches!(read_alone(&lock, &url, since), Got::Busy));
        drop(held);
        assert!(matches!(
            read_alone(&lock, &url, since),
            Got::Trouble(Trouble::Sealed(ProtectError::Encoding))
        ));
    }

    /// `Busy` は失敗に数えない。様子も、やり直すまでの間も変えない。
    #[test]
    fn a_busy_read_is_not_counted_as_a_failure() {
        let mut live = Calendars::default();
        live.follow(calendars(&[("a", None)]), at(2026, 12, 22));
        live.settle();
        assert!(matches!(live.next(Instant::now()), Step::Read(0, ..)));
        assert!(
            !live.store(0, Got::Busy, time(22, 14, 20)),
            "描き直すことは何もない"
        );
        assert_eq!(live.schedule().state(), State::Loading);
        let Step::Wait(wait) = live.next(Instant::now()) else {
            panic!("少し空ける");
        };
        assert!(wait <= BUSY && wait.as_secs() >= 1, "{wait:?}");
        // 失敗に数えていないので、本当に失敗したときは1分から始まる。
        live.refresh_now();
        assert!(matches!(live.next(Instant::now()), Step::Read(0, ..)));
        live.store(
            0,
            Got::Trouble(Trouble::Fetch(FetchError::Timeout)),
            time(22, 14, 21),
        );
        live.settle();
        let Step::Wait(wait) = live.next(Instant::now()) else {
            panic!("待つ");
        };
        assert!((58..=60).contains(&wait.as_secs()), "{wait:?}");
    }

    /// 予定の題名も、取ってきたカレンダーの名前も、`Debug` に出ない。
    #[test]
    fn debug_shows_counts_but_not_names() {
        let mut live = Calendars::default();
        live.follow(calendars(&[("a", None)]), at(2026, 12, 22));
        live.store(
            0,
            Got::Feed(feed("ひみつの打ち合わせ", 25)),
            time(22, 14, 20),
        );
        // 展開を頼む仕事は、本文をそのまま持っている。
        let step = live.next(Instant::now());
        live.settle();
        let shown = format!("{:?} {:?} {step:?}", live.schedule(), live.slots[0]);
        for secret in ["ひみつ", "見本"] {
            assert!(!shown.contains(secret), "{shown}");
        }
        // 件数と様子は出す。
        assert!(shown.contains("events: 1"), "{shown}");
        assert!(shown.contains("Ready"), "{shown}");
    }

    /// 描画のスレッドでする分（`store` と `restate`）の重さを測る。
    #[test]
    #[ignore = "速さを測るだけ"]
    fn storing_a_big_feed_is_quick_on_the_drawing_thread() {
        let mut body = String::from("BEGIN:VCALENDAR\r\nX-WR-CALNAME:ookii\r\n");
        for n in 0..10_000 {
            let day = 1 + n % 28;
            let month = 1 + (n / 28) % 12;
            let year = 2026 + n / 336;
            body.push_str("BEGIN:VEVENT\r\n");
            body.push_str(&format!("UID:{n}@example.test\r\n"));
            body.push_str(&format!(
                "DTSTART;TZID=Asia/Tokyo:{year}{month:02}{day:02}T090000\r\n"
            ));
            body.push_str(&format!("SUMMARY:yotei {n}\r\n"));
            if n < 500 {
                body.push_str("RRULE:FREQ=WEEKLY;BYDAY=MO,WE,FR\r\n");
            }
            body.push_str("END:VEVENT\r\n");
        }
        body.push_str("END:VCALENDAR\r\n");
        let mut live = Calendars::default();
        live.follow(calendars(&[("a", None)]), at(2026, 12, 22));
        for round in 0..3 {
            let feed = Feed::parse(&body);
            let started = Instant::now();
            live.store(0, Got::Feed(feed), time(22, 14, 20));
            let stored = started.elapsed();
            let Step::Build(feeds, from, until, token) = live.next(Instant::now()) else {
                panic!("展開を頼む");
            };
            let agenda = build(&feeds, from, until);
            let taken = agenda.len();
            let started = Instant::now();
            live.store_agenda(agenda, token);
            let swapped = started.elapsed();
            println!(
                "{round}: 描画のスレッドで store {stored:?}、store_agenda {swapped:?}、予定 {taken} 件"
            );
        }
    }

    #[test]
    fn the_day_changing_expands_again_without_fetching() {
        let mut live = Calendars::default();
        live.follow(calendars(&[("a", None)]), at(2026, 12, 22));
        live.store(0, Got::Feed(feed("ごみの日", 25)), time(22, 14, 20));
        live.settle();
        assert!(!live.retime(at(2026, 12, 22)));
        assert!(live.retime(at(2026, 12, 23)));
        // 展開は背景で行う。読む時刻は動かないので、通信は増えない。
        live.settle();
        assert!(matches!(
            live.next(Instant::now()),
            Step::Wait(wait) if wait > Duration::from_secs(10 * 60)
        ));
        assert_eq!(live.schedule().agenda().len(), 1);
        // 月が変わると、窓が動く。
        assert!(live.retime(at(2027, 1, 5)));
        live.settle();
        assert_eq!(live.schedule().agenda().len(), 0);
    }

    /// 暗号を戻す、取ってくる、読み解く、をひと続きで確かめる。
    ///
    /// 実行: `cargo test schedule -- --ignored`
    #[test]
    #[ignore = "127.0.0.1 に小さなサーバーを立てる"]
    fn a_protected_url_is_opened_fetched_and_parsed() {
        use std::{
            io::{Read as _, Write as _},
            net::TcpListener,
            thread,
        };

        const BODY: &str = "BEGIN:VCALENDAR\r\nX-WR-CALNAME:試験\r\n\
             BEGIN:VEVENT\r\nUID:a\r\nDTSTART;TZID=Asia/Tokyo:20261222T140000\r\n\
             DTEND;TZID=Asia/Tokyo:20261222T150000\r\nSUMMARY:打ち合わせ\r\n\
             ATTENDEE;PARTSTAT=DECLINED:mailto:me@example.com\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:b\r\nDTSTART;VALUE=DATE:20261225\r\n\
             SUMMARY:ごみの日\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.read(&mut [0; 2048]).unwrap();
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/calendar\r\n\
                 Content-Length: {}\r\nConnection: close\r\n\r\n",
                BODY.len()
            );
            stream.write_all(head.as_bytes()).unwrap();
            stream.write_all(BODY.as_bytes()).unwrap();
        });

        // 自分のカレンダーの ID が URL に入っているので、断った予定は出ない。
        let url =
            format!("http://127.0.0.1:{port}/calendar/ical/me%40example.com/private-1/basic.ics");
        let sealed = ProtectedUrl::new(protect::protect(&url).unwrap());
        let Got::Feed(feed) = read(&sealed, at(2026, 12, 1)) else {
            panic!("読めた");
        };
        server.join().unwrap();
        assert_eq!(feed.name(), Some("試験"));
        let entries = feed.expand(0, at(2026, 12, 1), at(2027, 1, 22), None, Zone::LOCAL);
        assert_eq!(entries.len(), 1, "断った予定は出ない");
        assert_eq!(entries[0].summary, "ごみの日");
        assert!(entries[0].all_day);
    }

    /// 本物の通信を1回ずつ。公開の祝日カレンダーと、存在しない非公開 URL。
    ///
    /// 実行: `cargo test schedule -- --ignored`
    #[test]
    #[ignore = "外部のサーバーに2回つなぐ"]
    fn the_public_holiday_calendar_is_read_and_a_missing_one_says_404() {
        const HOLIDAYS: &str = "https://calendar.google.com/calendar/ical/\
             ja.japanese%23holiday%40group.v.calendar.google.com/public/basic.ics";
        const MISSING: &str = "https://calendar.google.com/calendar/ical/example%40example.com/private-0000/basic.ics";

        let sealed = |url: &str| ProtectedUrl::new(protect::protect(url).unwrap());
        let Got::Feed(feed) = read(&sealed(HOLIDAYS), at(2026, 12, 1)) else {
            panic!("読めた");
        };
        println!(
            "祝日カレンダー: {} 件、捨て {}、範囲外の過去 {}",
            feed.len(),
            feed.dropped(),
            feed.past()
        );
        // 祝日カレンダーは何年ぶんも入っている。範囲外の過去を外しても、全部読めている。
        assert!(feed.len() + feed.past() > 200, "{}", feed.len());
        assert!(feed.past() > 0, "過去の祝日が外れる");
        assert_eq!(feed.dropped(), 0);
        assert_eq!(feed.cut(), 0);
        let entries = feed.expand(0, at(2026, 12, 1), at(2027, 1, 22), None, Zone::LOCAL);
        assert!(!entries.is_empty());
        assert!(entries.iter().all(|entry| entry.all_day));

        let Got::Trouble(trouble) = read(&sealed(MISSING), at(2026, 12, 1)) else {
            panic!("読めない");
        };
        assert_eq!(trouble, Trouble::Fetch(FetchError::Status(404)));
        assert!(trouble.reason().contains("URL"), "{}", trouble.reason());
    }

    #[test]
    fn nothing_is_read_without_a_calendar() {
        let mut live = Calendars::default();
        assert!(live.is_empty());
        assert!(matches!(live.next(Instant::now()), Step::Wait(_)));
        assert_eq!(live.schedule().agenda().len(), 0);
        let _: Vec<&Entry> = Vec::new();
    }
}
