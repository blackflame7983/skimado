//! iCal の本文を、繰り返しを展開する前の形に読む。

use super::{Date, MINUTES_PER_DAY, Masked, day_key, from_naive, minus_days, plus_days};
use chrono::NaiveDateTime;
use std::{borrow::Cow, fmt, iter, str::FromStr};

/// 範囲に関わりうる VEVENT を、いくつまで読むか。
const MAX_EVENTS: usize = 20_000;

/// 題名、場所、カレンダーの名前の、文字の数の上限。タイルには、これより長く出せない。
///
/// 繰り返しの回ごとに写すので、上限がないと、1件の長い題名でメモリを使い切る。
const MAX_TEXT: usize = 200;
/// 1件の予定に書ける規則の数の上限。RFC 5545 は、1つだけにするように勧めている。
const MAX_RULES: usize = 8;

/// 範囲の始まりから、これだけ手前に終わる予定までは捨てない。
///
/// 書かれた日付と、読む側の時刻帯での日付は、最大で 26 時間ほどずれる。
/// `expand` の `SLACK_DAYS` と同じ考え。
const PAST_SLACK_DAYS: u32 = 2;

/// iCal に書かれたままの日時。時刻帯の決め方が、この4通りしかない。
///
/// どれになるかは本文だけで決まる。どの瞬間を指すかは、あとで `zone` と合わせて決める。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum When {
    /// `VALUE=DATE`。終日。時刻帯を持たない。
    Day(Date),
    /// `TZID=` が IANA の名前だった壁時計。
    Zoned(NaiveDateTime, chrono_tz::Tz),
    /// 時刻帯のない壁時計。読む側の `zone` とみなす。
    Floating(NaiveDateTime),
    /// `Z` で終わる、ひとつの瞬間。
    Utc(NaiveDateTime),
}

impl When {
    pub(crate) fn is_day(self) -> bool {
        matches!(self, Self::Day(_))
    }

    /// 書かれた日付。時刻帯は見ない。
    fn day(self) -> Date {
        match self {
            Self::Day(date) => date,
            Self::Zoned(naive, _) | Self::Floating(naive) | Self::Utc(naive) => {
                from_naive(naive.date())
            }
        }
    }
}

/// 繰り返しの1回ぶんの長さ。足し方が3通りに分かれるので、型で表す。
///
/// `u32` 1つで表すと「日なのか分なのか」「壁時計に足すのか瞬間に足すのか」が
/// 呼ぶ側の覚えごとになる。足し方の違いは、夏時間をまたぐ回で目に見える。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Span {
    /// 終日。日の数を日付に足す。
    Days(u32),
    /// 壁時計の差。その回の壁時計に足す。RFC 5545 の 3.3.6 でいう nominal。
    Nominal(u32),
    /// 瞬間の差。その回の瞬間に足す。同じく exact。
    Exact(u32),
}

impl Span {
    /// 終わりが始まりから何日あとか。捨ててよいかを決めるだけなので、荒くてよい。
    fn days(self) -> u32 {
        match self {
            Self::Days(days) => days,
            Self::Nominal(minutes) | Self::Exact(minutes) => minutes.div_ceil(MINUTES_PER_DAY),
        }
    }
}

/// 終わりの書かれ方。`DTEND` と `DURATION` では、繰り返しの各回への足し方が違う。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ends {
    /// `DTEND` に書かれた終わり。始まりより前のこともある。展開のときにそろえる。
    At(When),
    /// `DURATION` に書かれた長さ。どちらも書かれていなければ、種類ごとの既定。
    After(Span),
}

/// 繰り返しを展開する前の、予定1件。
#[derive(Clone)]
pub(crate) struct RawEvent {
    pub(crate) uid: String,
    pub(crate) start: When,
    pub(crate) ends: Ends,
    pub(crate) summary: String,
    pub(crate) location: String,
    /// 出さない予定。`STATUS:CANCELLED` と、自分が断ったものをまとめる。
    pub(crate) hidden: bool,
    pub(crate) rules: Vec<String>,
    pub(crate) rdate: Vec<When>,
    pub(crate) exdate: Vec<When>,
    pub(crate) recurrence_id: Option<When>,
    /// 断った人のアドレス。小文字にそろえ、`mailto:` を外してある。
    pub(crate) declined: Vec<String>,
}

impl RawEvent {
    pub(crate) fn all_day(&self) -> bool {
        self.start.is_day()
    }

    /// 書かれた終わりの日付。始まりより前には戻らない。
    fn last_day(&self) -> Date {
        let start = self.start.day();
        let end = match self.ends {
            Ends::At(when) => when.day(),
            Ends::After(span) => plus_days(start, span.days()),
        };
        if day_key(end) < day_key(start) {
            start
        } else {
            end
        }
    }

    /// `oldest` から先を展開するとき、1回でも出しうるか。
    ///
    /// 繰り返すもの（`RRULE`、`RDATE`）と、繰り返しを差し替えるもの（`RECURRENCE-ID`）は、
    /// いつ書かれた予定でも、これからの回に関わる。
    fn reaches(&self, oldest: Date) -> bool {
        !self.rules.is_empty()
            || !self.rdate.is_empty()
            || self.recurrence_id.is_some()
            || day_key(self.last_day()) >= day_key(oldest)
    }
}

/// 題名、場所、`UID`、アドレスは伏せる。日時と件数は出してよい。
impl fmt::Debug for RawEvent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RawEvent")
            .field("uid", &Masked(&self.uid))
            .field("start", &self.start)
            .field("ends", &self.ends)
            .field("summary", &Masked(&self.summary))
            .field("location", &Masked(&self.location))
            .field("hidden", &self.hidden)
            .field("rules", &self.rules.len())
            .field("rdate", &self.rdate.len())
            .field("exdate", &self.exdate.len())
            .field("recurrence_id", &self.recurrence_id)
            .field("declined", &self.declined.len())
            .finish()
    }
}

/// 取ってきた本文を読んだもの。繰り返しは、まだ展開していない。
#[derive(Default)]
pub struct Feed {
    name: Option<String>,
    pub(crate) events: Vec<RawEvent>,
    dropped: usize,
    cut: usize,
    past: usize,
}

/// カレンダーの名前は伏せる。件数は出してよい。
impl fmt::Debug for Feed {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Feed")
            .field("name", &self.name.as_deref().map(Masked))
            .field("events", &self.events.len())
            .field("dropped", &self.dropped)
            .field("cut", &self.cut)
            .field("past", &self.past)
            .finish()
    }
}

impl Feed {
    /// 本文を読む。`since` より前に終わる、繰り返しでない予定は、上限に数えずに捨てる。
    ///
    /// Google の非公開 URL には何年も前の予定も並ぶ。日付の順に並ぶとはかぎらないので、
    /// 読んだ順で後ろを捨てると、これからの予定が落ちる。関わりのない過去を先に外し、
    /// 残ったものだけを上限に数える。
    pub fn parse_since(body: &str, since: Date) -> Self {
        let oldest = minus_days(since, PAST_SLACK_DAYS);
        let mut feed = Self::default();
        // VEVENT の中か、外か、読み飛ばす部品の中か。入れ子の深さで覚える。
        let mut draft: Option<Draft> = None;
        let mut nested = 0usize;
        let mut skipped = 0usize;

        for line in unfold(body) {
            let Some((name, params, value)) = split_line(&line) else {
                continue;
            };
            if name.eq_ignore_ascii_case("BEGIN") {
                if draft.is_some() {
                    // VEVENT の中の VALARM は、深さを数えるだけ。
                    nested += 1;
                } else if skipped > 0 {
                    skipped += 1;
                } else if value.eq_ignore_ascii_case("VEVENT") {
                    // 上限は、読み終えてから当てる。捨ててよいかは、中身を読まないと分からない。
                    draft = Some(Draft::default());
                } else if !value.eq_ignore_ascii_case("VCALENDAR") {
                    skipped += 1;
                }
                continue;
            }
            if name.eq_ignore_ascii_case("END") {
                if nested > 0 {
                    nested -= 1;
                } else if let Some(done) = draft.take() {
                    feed.store(done.finish(), oldest);
                } else {
                    skipped = skipped.saturating_sub(1);
                }
                continue;
            }
            if nested > 0 || skipped > 0 {
                continue;
            }
            match draft.as_mut() {
                Some(draft) => draft.read(name, params, value),
                None => {
                    if name.eq_ignore_ascii_case("X-WR-CALNAME") {
                        feed.name = Some(unescape(value));
                    }
                }
            }
        }
        // END:VEVENT が来ないまま本文が終わったら、その1件は壊れている。
        if draft.is_some() {
            feed.dropped += 1;
        }
        feed
    }

    /// 本文を全部読む。どの予定も、範囲に関わりうるものとして上限に数える。
    ///
    /// 本番は範囲が決まっているので、`parse_since` だけを使う。
    #[cfg_attr(not(test), expect(dead_code, reason = "単体テストで使う"))]
    pub fn parse(body: &str) -> Self {
        // 暦のいちばん手前。これより前に終わる予定はない。
        Self::parse_since(body, Date::new(0, 1, 1))
    }

    /// 読み終えた1件を入れる。
    fn store(&mut self, event: Option<RawEvent>, oldest: Date) {
        let Some(event) = event else {
            self.dropped += 1;
            return;
        };
        if !event.reaches(oldest) {
            // 関わりのない過去は、上限とは別に数える。混ぜると、ふつうの大きさの
            // カレンダーでも「上限超え」が何千件にもなり、本当の取りこぼしが隠れる。
            self.past += 1;
        } else if self.events.len() >= MAX_EVENTS {
            self.cut += 1;
        } else {
            self.events.push(event);
        }
    }

    /// X-WR-CALNAME。なければ `None`。
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// 持っている予定の数。壊れたもの、捨てた過去、上限を超えた分は入らない。
    pub fn len(&self) -> usize {
        self.events.len()
    }

    #[cfg_attr(not(test), expect(dead_code, reason = "単体テストで使う"))]
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// 壊れていて捨てた数。
    pub fn dropped(&self) -> usize {
        self.dropped
    }

    /// 上限を超えて捨てた数。
    pub fn cut(&self) -> usize {
        self.cut
    }

    /// 範囲に関わらないとして捨てた、過去の予定の数。
    pub fn past(&self) -> usize {
        self.past
    }

    /// `me` が断った予定に印を立て、覚えていたアドレスを全部忘れる。印を立てた数を返す。
    ///
    /// 暗号を戻した直後に、1回だけ呼ぶ。そのあとの `Feed` は、誰のアドレスも持たない。
    pub fn forget_declined(&mut self, me: &str) -> usize {
        let me = address(me);
        let mut marked = 0;
        for event in &mut self.events {
            if event.declined.contains(&me) {
                // 捨てずに印を立てる。捨てると `RECURRENCE-ID` の子が差し替えの表から
                // 消えてしまい、親の `RRULE` が、断ったはずの回を出す。
                event.hidden = true;
                marked += 1;
            }
            // `clear` ではなく置き換える。使っていた領域ごと手放すため。
            event.declined = Vec::new();
        }
        marked
    }
}

/// 読んでいる途中の VEVENT。
#[derive(Default)]
struct Draft {
    uid: String,
    start: Option<When>,
    end: Option<When>,
    duration: Option<Length>,
    summary: String,
    location: String,
    cancelled: bool,
    rules: Vec<String>,
    rdate: Vec<When>,
    exdate: Vec<When>,
    recurrence_id: Option<When>,
    declined: Vec<String>,
    broken: bool,
}

/// 読んだままの `RawEvent` と同じく、文字の中身は伏せる。
impl fmt::Debug for Draft {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Draft")
            .field("uid", &Masked(&self.uid))
            .field("start", &self.start)
            .field("end", &self.end)
            .field("duration", &self.duration)
            .field("summary", &Masked(&self.summary))
            .field("location", &Masked(&self.location))
            .field("cancelled", &self.cancelled)
            .field("rules", &self.rules.len())
            .field("rdate", &self.rdate.len())
            .field("exdate", &self.exdate.len())
            .field("recurrence_id", &self.recurrence_id)
            .field("declined", &self.declined.len())
            .field("broken", &self.broken)
            .finish()
    }
}

impl Draft {
    fn read(&mut self, name: &str, params: &str, value: &str) {
        // 知らないものは読み飛ばす。
        if name.eq_ignore_ascii_case("UID") {
            self.uid = value.to_owned();
        } else if name.eq_ignore_ascii_case("DTSTART") {
            self.start = self.take_when(value, params);
        } else if name.eq_ignore_ascii_case("DTEND") {
            self.end = self.take_when(value, params);
        } else if name.eq_ignore_ascii_case("DURATION") {
            self.duration = read_duration(value);
        } else if name.eq_ignore_ascii_case("SUMMARY") {
            self.summary = unescape(value);
        } else if name.eq_ignore_ascii_case("LOCATION") {
            self.location = unescape(value);
        } else if name.eq_ignore_ascii_case("STATUS") {
            self.cancelled = value.eq_ignore_ascii_case("CANCELLED");
        } else if name.eq_ignore_ascii_case("RRULE") {
            if !value.trim().is_empty() && self.rules.len() < MAX_RULES {
                self.rules.push(value.to_owned());
            }
        } else if name.eq_ignore_ascii_case("RDATE") {
            read_when_list(value, params, &mut self.rdate);
        } else if name.eq_ignore_ascii_case("EXDATE") {
            read_when_list(value, params, &mut self.exdate);
        } else if name.eq_ignore_ascii_case("RECURRENCE-ID") {
            self.recurrence_id = self.take_when(value, params);
        } else if name.eq_ignore_ascii_case("ATTENDEE")
            && param(params, "PARTSTAT").is_some_and(|v| v.eq_ignore_ascii_case("DECLINED"))
        {
            self.declined.push(address(value));
        }
    }

    /// 日時を読む。読めなければ、この予定を壊れたものとして印をつける。
    fn take_when(&mut self, value: &str, params: &str) -> Option<When> {
        let when = read_when(value, params);
        if when.is_none() {
            self.broken = true;
        }
        when
    }

    fn finish(self) -> Option<RawEvent> {
        if self.broken {
            return None;
        }
        let start = self.start?;
        let ends = resolve_ends(start, self.end, self.duration)?;
        Some(RawEvent {
            uid: self.uid,
            start,
            ends,
            summary: self.summary,
            location: self.location,
            hidden: self.cancelled,
            rules: self.rules,
            rdate: self.rdate,
            exdate: self.exdate,
            recurrence_id: self.recurrence_id,
            declined: self.declined,
        })
    }
}

/// 終わりの決まり。`DTEND` があればそれ、なければ `DURATION`、それもなければ種類ごとの既定。
///
/// `DURATION` の単位で nominal と exact が分かれるのは、RFC 5545 の 3.3.6 にそう書いてある。
/// 日と週は暦の位置で長さが変わり、時と分と秒は変わらない。
fn resolve_ends(start: When, end: Option<When>, duration: Option<Length>) -> Option<Ends> {
    if let Some(end) = end {
        // 終日と時刻ありが混ざった予定は読めない（RFC 5545 の 3.8.2.2）。
        if start.is_day() != end.is_day() {
            return None;
        }
        return Some(Ends::At(end));
    }
    Some(Ends::After(match (start.is_day(), duration) {
        // 終日の DURATION は日と週だけ（3.8.2.5）。1日に満たなくても、まる1日とみなす。
        (true, Some(length)) => Span::Days(length.minutes.div_ceil(MINUTES_PER_DAY).max(1)),
        (true, None) => Span::Days(1),
        (false, Some(length)) if length.exact => Span::Exact(length.minutes),
        (false, Some(length)) => Span::Nominal(length.minutes),
        // DTEND も DURATION もない時刻ありは、同じ瞬間に終わる（3.6.1）。
        (false, None) => Span::Nominal(0),
    }))
}

/// `20261222T140000Z` のような値を読む。
pub(crate) fn read_when(value: &str, params: &str) -> Option<When> {
    // RDATE の PERIOD は、始まりだけを見る。
    let value = value.split('/').next()?.trim();
    let is_date = param(params, "VALUE").is_some_and(|v| v.eq_ignore_ascii_case("DATE"));
    let (year, month, day) = read_ymd(value)?;
    if is_date || value.len() == 8 {
        // 暦にない日付は読めない。
        super::to_naive(Date::new(year, month, day))?;
        return Some(When::Day(Date::new(year, month, day)));
    }

    let rest = value.get(8..)?;
    let zulu = rest.ends_with('Z') || rest.ends_with('z');
    let clock = if zulu {
        rest.get(..rest.len() - 1)?
    } else {
        rest
    };
    let clock = clock
        .strip_prefix('T')
        .or_else(|| clock.strip_prefix('t'))?;
    if clock.len() != 6 || !clock.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let hour: u32 = clock.get(..2)?.parse().ok()?;
    let minute: u32 = clock.get(2..4)?.parse().ok()?;
    let second: u32 = clock.get(4..6)?.parse().ok()?;
    let naive = super::to_naive(Date::new(year, month, day))?.and_hms_opt(hour, minute, second)?;

    if zulu {
        return Some(When::Utc(naive));
    }
    // IANA にない名前（Outlook の `Tokyo Standard Time` など）は、時刻帯なしとして扱う。
    match param(params, "TZID").and_then(|name| chrono_tz::Tz::from_str(name).ok()) {
        Some(tz) => Some(When::Zoned(naive, tz)),
        None => Some(When::Floating(naive)),
    }
}

fn read_ymd(value: &str) -> Option<(u16, u8, u8)> {
    let head = value.get(..8)?;
    if !head.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((
        head.get(..4)?.parse().ok()?,
        head.get(4..6)?.parse().ok()?,
        head.get(6..8)?.parse().ok()?,
    ))
}

/// RDATE と EXDATE は、`,` で区切って何個でも書ける。読めない分だけを飛ばす。
fn read_when_list(value: &str, params: &str, out: &mut Vec<When>) {
    for part in value.split(',') {
        if let Some(when) = read_when(part, params) {
            out.push(when);
        }
    }
}

/// `DURATION` に書かれた長さ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Length {
    minutes: u32,
    /// 時・分・秒が入っていた。RFC 5545 の 3.3.6 で exact とされる単位。
    ///
    /// `P1DT2H` のように日と時刻が混ざったものも、まとめて exact にする。本来は日を
    /// 壁時計に足してから時刻を瞬間に足すが、ずれるのは夏時間をまたぐ日の1時間だけで、
    /// Google は `DURATION` を書かない。
    exact: bool,
}

/// `P1DT2H30M` を読む。読めなければ `None`。負の長さは 0 とする。
fn read_duration(value: &str) -> Option<Length> {
    let value = value.trim();
    let (negative, value) = match value.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, value.strip_prefix('+').unwrap_or(value)),
    };
    let body = value
        .strip_prefix('P')
        .or_else(|| value.strip_prefix('p'))?;
    let mut seconds: u64 = 0;
    let mut number: u64 = 0;
    let mut digits = false;
    let mut in_time = false;
    let mut any = false;
    let mut exact = false;
    for ch in body.chars() {
        if ch.is_ascii_digit() {
            number = number
                .saturating_mul(10)
                .saturating_add(u64::from(ch as u8 - b'0'));
            digits = true;
            continue;
        }
        if ch == 'T' || ch == 't' {
            if digits {
                return None;
            }
            in_time = true;
            continue;
        }
        if !digits {
            return None;
        }
        let unit = match (ch.to_ascii_uppercase(), in_time) {
            ('W', false) => 7 * 24 * 3600,
            ('D', false) => 24 * 3600,
            ('H', true) => 3600,
            ('M', true) => 60,
            ('S', true) => 1,
            _ => return None,
        };
        seconds = seconds.saturating_add(number.saturating_mul(unit));
        exact |= in_time;
        number = 0;
        digits = false;
        any = true;
    }
    if digits || !any {
        return None;
    }
    if negative {
        return Some(Length {
            minutes: 0,
            exact: false,
        });
    }
    Some(Length {
        minutes: (seconds / 60).min(u64::from(u32::MAX)) as u32,
        exact,
    })
}

/// ATTENDEE の値からアドレスだけを取り、大文字小文字をそろえる。
pub(crate) fn address(value: &str) -> String {
    let value = value.trim();
    let bare = if value.len() >= 7
        && value
            .get(..7)
            .is_some_and(|p| p.eq_ignore_ascii_case("mailto:"))
    {
        value.get(7..).unwrap_or("")
    } else {
        value
    };
    bare.to_ascii_lowercase()
}

/// 行の折り返しを戻し、1行ずつ返す。
///
/// CRLF か LF の次が空白かタブなら、その行は前の行の続き。
///
/// 1行ずつ作る。全部を先に並べると、改行だけの本文で、本文の何十倍ものメモリを使う。
fn unfold(body: &str) -> impl Iterator<Item = Cow<'_, str>> {
    let lines = body.split('\n');
    let mut lines = lines
        .map(|raw| raw.strip_suffix('\r').unwrap_or(raw))
        .peekable();
    iter::from_fn(move || {
        let mut line = Cow::Borrowed(lines.next()?);
        while let Some(rest) = lines.next_if(|next| next.starts_with([' ', '\t'])) {
            line.to_mut().push_str(&rest[1..]);
        }
        Some(line)
    })
}

/// `NAME;PARAM=値:本文` を、名前、パラメータ、本文に分ける。
/// `:` と `;` は、引用符の外にあるものだけを区切りとみなす。
fn split_line(line: &str) -> Option<(&str, &str, &str)> {
    let mut quoted = false;
    let mut colon = None;
    let mut semicolon = None;
    for (at, ch) in line.char_indices() {
        match ch {
            '"' => quoted = !quoted,
            ':' if !quoted => {
                colon = Some(at);
                break;
            }
            ';' if !quoted && semicolon.is_none() => semicolon = Some(at),
            _ => {}
        }
    }
    let colon = colon?;
    let head = line.get(..colon)?;
    let value = line.get(colon + 1..)?;
    match semicolon {
        Some(at) => Some((head.get(..at)?, head.get(at + 1..)?, value)),
        None => Some((head, "", value)),
    }
}

/// パラメータを1つ引く。引用符は外す。
fn param<'a>(params: &'a str, name: &str) -> Option<&'a str> {
    let mut quoted = false;
    let parts = params.split(move |ch| {
        quoted ^= ch == '"';
        ch == ';' && !quoted
    });
    let mut values = parts.filter_map(|part| {
        let (key, value) = part.split_once('=')?;
        key.trim()
            .eq_ignore_ascii_case(name)
            .then_some(value.trim())
    });
    let value = values.next()?;
    let bare = value.strip_prefix('"').and_then(|v| v.strip_suffix('"'));
    Some(bare.unwrap_or(value))
}

/// TEXT の書き換えを戻す。知らない書き換えは、そのまま残す。`MAX_TEXT` から後ろは捨てる。
fn unescape(value: &str) -> String {
    let mut out = String::new();
    let mut chars = value.chars().take(MAX_TEXT);
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('n' | 'N') => out.push('\n'),
            Some(',') => out.push(','),
            Some(';') => out.push(';'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn naive(text: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S").expect("テストの日時")
    }

    fn one(body: &str) -> RawEvent {
        let feed = Feed::parse(body);
        assert_eq!(feed.len(), 1, "捨てた数 {}", feed.dropped());
        feed.events.into_iter().next().expect("1件")
    }

    #[test]
    fn long_text_and_many_rules_are_cut() {
        let long = "長".repeat(MAX_TEXT * 10);
        let rules = "RRULE:FREQ=DAILY\n".repeat(MAX_RULES * 10);
        let event = one(&format!(
            "BEGIN:VEVENT\nDTSTART:20261222T000000Z\nSUMMARY:{long}\nLOCATION:{long}\n{rules}END:VEVENT\n"
        ));
        assert_eq!(event.summary.chars().count(), MAX_TEXT);
        assert_eq!(event.location.chars().count(), MAX_TEXT);
        assert_eq!(event.rules.len(), MAX_RULES);
        let feed = Feed::parse(&format!("X-WR-CALNAME:{long}\n"));
        assert_eq!(feed.name().map(|name| name.chars().count()), Some(MAX_TEXT));
    }

    #[test]
    fn folded_lines_come_back_together() {
        // CRLF の折り返しも、LF の折り返しも、空白もタブも戻す。
        let body = "BEGIN:VEVENT\r\nUID:a\r\nDTSTART;VALUE=DATE:20261222\r\nSUMMARY:とても長\r\n い題\r\n\t名\r\nEND:VEVENT\r\n";
        assert_eq!(one(body).summary, "とても長い題名");
    }

    #[test]
    fn text_escapes_come_back() {
        let body = "BEGIN:VEVENT\nUID:a\nDTSTART;VALUE=DATE:20261222\n\
            SUMMARY:1行目\\n2行目\\N3行目\\, 読点\\; 半角\\\\ 逆斜線\\q\n\
            LOCATION:A\\, B\\; C\nEND:VEVENT\n";
        let event = one(body);
        assert_eq!(event.summary, "1行目\n2行目\n3行目, 読点; 半角\\ 逆斜線\\q");
        assert_eq!(event.location, "A, B; C");
    }

    #[test]
    fn a_broken_event_is_dropped_alone() {
        let body = "BEGIN:VCALENDAR\nX-WR-CALNAME:名前\n\
            BEGIN:VEVENT\nUID:good1\nDTSTART;VALUE=DATE:20261222\nSUMMARY:1\nEND:VEVENT\n\
            BEGIN:VEVENT\nUID:bad1\nSUMMARY:DTSTART がない\nEND:VEVENT\n\
            BEGIN:VEVENT\nUID:bad2\nDTSTART:20261301T100000\nSUMMARY:13月\nEND:VEVENT\n\
            BEGIN:VEVENT\nUID:bad3\nDTSTART:2026122\nSUMMARY:短すぎる\nEND:VEVENT\n\
            BEGIN:VEVENT\nUID:bad4\nDTSTART;VALUE=DATE:20261222\nDTEND:20261223T100000\nSUMMARY:終日と時刻が混ざる\nEND:VEVENT\n\
            BEGIN:VEVENT\nUID:good2\nDTSTART:20261222T100000Z\nSUMMARY:2\nEND:VEVENT\n\
            END:VCALENDAR\n";
        let feed = Feed::parse(body);
        assert_eq!(feed.len(), 2);
        assert_eq!(feed.dropped(), 4);
        assert_eq!(feed.cut(), 0);
        assert_eq!(feed.name(), Some("名前"));
        let uids: Vec<&str> = feed.events.iter().map(|e| e.uid.as_str()).collect();
        assert_eq!(uids, ["good1", "good2"]);
    }

    /// `S/p38/feed/jp.ics` と同じ形。必要な分だけ写した。
    #[test]
    fn a_holiday_feed_reads_as_all_day_events() {
        let body = "BEGIN:VCALENDAR\r\n\
            PRODID:-//Google Inc//Google Calendar 70.9054//EN\r\n\
            VERSION:2.0\r\n\
            CALSCALE:GREGORIAN\r\n\
            METHOD:PUBLISH\r\n\
            X-WR-CALNAME:日本の祝日\r\n\
            X-WR-TIMEZONE:UTC\r\n\
            X-WR-CALDESC:日本の祝日と行事\r\n\
            BEGIN:VEVENT\r\n\
            DTSTART;VALUE=DATE:20270101\r\n\
            DTEND;VALUE=DATE:20270102\r\n\
            DTSTAMP:20261221T150552Z\r\n\
            UID:20270101_6rr93f7rk0lsje9ti7kpvtrmsg@google.com\r\n\
            CLASS:PUBLIC\r\n\
            CREATED:20240826T130545Z\r\n\
            DESCRIPTION:祝日\\n祝日を非表示にするには\\, Google カレンダーの [設定] > [日本の祝\r\n \
            日] に移動してください\r\n\
            LAST-MODIFIED:20240826T130545Z\r\n\
            SEQUENCE:0\r\n\
            STATUS:CONFIRMED\r\n\
            SUMMARY:元日\r\n\
            TRANSP:TRANSPARENT\r\n\
            END:VEVENT\r\n\
            END:VCALENDAR\r\n";
        let feed = Feed::parse(body);
        assert_eq!(feed.name(), Some("日本の祝日"));
        assert_eq!(feed.len(), 1);
        assert_eq!(feed.dropped(), 0);
        let event = feed.events.first().expect("1件");
        assert_eq!(event.start, When::Day(Date::new(2027, 1, 1)));
        assert_eq!(event.ends, Ends::At(When::Day(Date::new(2027, 1, 2))));
        assert!(event.all_day());
        assert_eq!(event.summary, "元日");
        assert_eq!(event.location, "");
        assert!(!event.hidden);
    }

    #[test]
    fn the_end_follows_dtend_then_duration_then_the_kind() {
        let cases = [
            // DTEND があれば、書かれたまま持つ。足し方は expand が決める。
            (
                "DTSTART:20261222T140000Z\nDTEND:20261222T153000Z",
                Ends::At(When::Utc(naive("2026-12-22 15:30:00"))),
            ),
            (
                "DTSTART;VALUE=DATE:20261222\nDTEND;VALUE=DATE:20261225",
                Ends::At(When::Day(Date::new(2026, 12, 25))),
            ),
            // DURATION の時・分・秒は exact。
            (
                "DTSTART:20261222T140000Z\nDURATION:PT1H30M",
                Ends::After(Span::Exact(90)),
            ),
            (
                "DTSTART:20261222T140000Z\nDURATION:P1DT2H",
                Ends::After(Span::Exact(26 * 60)),
            ),
            (
                "DTSTART:20261222T140000Z\nDURATION:PT45S",
                Ends::After(Span::Exact(0)),
            ),
            // 日と週だけなら nominal。
            (
                "DTSTART;TZID=Asia/Tokyo:20261222T140000\nDURATION:P2D",
                Ends::After(Span::Nominal(2 * 24 * 60)),
            ),
            // どちらもない時刻ありは 0 分。
            ("DTSTART:20261222T140000Z", Ends::After(Span::Nominal(0))),
            (
                "DTSTART;TZID=Asia/Tokyo:20261222T140000",
                Ends::After(Span::Nominal(0)),
            ),
            // どちらもない終日は1日。
            ("DTSTART;VALUE=DATE:20261222", Ends::After(Span::Days(1))),
            // 終日の DURATION は日の単位。
            (
                "DTSTART;VALUE=DATE:20261222\nDURATION:P3D",
                Ends::After(Span::Days(3)),
            ),
            (
                "DTSTART;VALUE=DATE:20261222\nDURATION:P1W",
                Ends::After(Span::Days(7)),
            ),
            // 1日に満たない DURATION でも、終日はまる1日。
            (
                "DTSTART;VALUE=DATE:20261222\nDURATION:PT6H",
                Ends::After(Span::Days(1)),
            ),
            // 負の長さは 0。
            (
                "DTSTART:20261222T140000Z\nDURATION:-PT1H",
                Ends::After(Span::Nominal(0)),
            ),
        ];
        for (lines, ends) in cases {
            let body = format!("BEGIN:VEVENT\nUID:a\n{lines}\nEND:VEVENT\n");
            assert_eq!(one(&body).ends, ends, "{lines}");
        }
    }

    #[test]
    fn a_time_without_a_known_zone_floats() {
        let cases = [
            // Z で終われば UTC。TZID があっても Z が勝つ。
            (
                "DTSTART:20261222T140000Z",
                When::Utc(naive("2026-12-22 14:00:00")),
            ),
            (
                "DTSTART;TZID=Asia/Tokyo:20261222T140000Z",
                When::Utc(naive("2026-12-22 14:00:00")),
            ),
            // IANA の名前。引用符つきでもよい。
            (
                "DTSTART;TZID=Asia/Tokyo:20261222T140000",
                When::Zoned(naive("2026-12-22 14:00:00"), chrono_tz::Asia::Tokyo),
            ),
            (
                "DTSTART;TZID=\"Asia/Tokyo\":20261222T140000",
                When::Zoned(naive("2026-12-22 14:00:00"), chrono_tz::Asia::Tokyo),
            ),
            // IANA にない名前は、時刻帯なしとして扱う。
            (
                "DTSTART;TZID=Tokyo Standard Time:20261222T140000",
                When::Floating(naive("2026-12-22 14:00:00")),
            ),
            (
                "DTSTART;TZID=\"Tokyo Standard Time\":20261222T140000",
                When::Floating(naive("2026-12-22 14:00:00")),
            ),
            // 時刻帯なし。
            (
                "DTSTART:20261222T140000",
                When::Floating(naive("2026-12-22 14:00:00")),
            ),
        ];
        for (line, start) in cases {
            let body = format!("BEGIN:VEVENT\nUID:a\n{line}\nEND:VEVENT\n");
            assert_eq!(one(&body).start, start, "{line}");
        }
    }

    #[test]
    fn nested_parts_and_unknown_lines_are_skipped() {
        let body = "BEGIN:VCALENDAR\n\
            BEGIN:VTIMEZONE\nTZID:Asia/Tokyo\nX-WR-CALNAME:これは名前ではない\n\
            BEGIN:STANDARD\nDTSTART:19700101T000000\nTZOFFSETFROM:+0900\nEND:STANDARD\nEND:VTIMEZONE\n\
            X-WR-CALNAME:本当の名前\n\
            BEGIN:VEVENT\nUID:a\nDTSTART;VALUE=DATE:20261222\nSUMMARY:予定\n\
            BEGIN:VALARM\nACTION:DISPLAY\nSUMMARY:通知の題名\nTRIGGER:-PT10M\nEND:VALARM\n\
            KNOWN-NOTHING:なんだこれ\nEND:VEVENT\nEND:VCALENDAR\n";
        let feed = Feed::parse(body);
        assert_eq!(feed.name(), Some("本当の名前"));
        assert_eq!(feed.len(), 1);
        assert_eq!(feed.dropped(), 0);
        assert_eq!(
            feed.events.first().map(|e| e.summary.as_str()),
            Some("予定")
        );
    }

    #[test]
    fn declined_attendees_are_remembered_in_lower_case() {
        let body = "BEGIN:VEVENT\nUID:a\nDTSTART:20261222T140000Z\n\
            ATTENDEE;CN=Me;PARTSTAT=DECLINED;ROLE=REQ-PARTICIPANT:mailto:Me@Example.COM\n\
            ATTENDEE;CN=You;PARTSTAT=ACCEPTED:mailto:you@example.com\n\
            ATTENDEE;PARTSTAT=declined:MAILTO:other@example.com\nEND:VEVENT\n";
        assert_eq!(one(body).declined, ["me@example.com", "other@example.com"]);
    }

    #[test]
    fn rdate_and_exdate_take_a_list() {
        let body = "BEGIN:VEVENT\nUID:a\nDTSTART;TZID=Asia/Tokyo:20261222T100000\n\
            RRULE:FREQ=DAILY;COUNT=3\n\
            RDATE;TZID=Asia/Tokyo:20261228T100000,20261229T100000\n\
            EXDATE;TZID=Asia/Tokyo:20261223T100000\n\
            EXDATE:20261224T010000Z,こわれている\nEND:VEVENT\n";
        let event = one(body);
        assert_eq!(event.rules, ["FREQ=DAILY;COUNT=3"]);
        assert_eq!(event.rdate.len(), 2);
        // 読めない分だけを飛ばす。
        assert_eq!(event.exdate.len(), 2);
        assert_eq!(
            event.exdate.first(),
            Some(&When::Zoned(
                naive("2026-12-23 10:00:00"),
                chrono_tz::Asia::Tokyo
            ))
        );
        assert_eq!(
            event.exdate.get(1),
            Some(&When::Utc(naive("2026-12-24 01:00:00")))
        );
    }

    #[test]
    fn a_quoted_parameter_can_hold_a_colon() {
        let line = "ATTENDEE;MEMBER=\"mailto:a@b.c\";PARTSTAT=DECLINED:mailto:me@example.com";
        let (name, params, value) = split_line(line).expect("分けられる");
        assert_eq!(name, "ATTENDEE");
        assert_eq!(params, "MEMBER=\"mailto:a@b.c\";PARTSTAT=DECLINED");
        assert_eq!(value, "mailto:me@example.com");
        assert_eq!(param(params, "PARTSTAT"), Some("DECLINED"));
        assert_eq!(param(params, "MEMBER"), Some("mailto:a@b.c"));
        assert_eq!(param(params, "TZID"), None);
    }

    #[test]
    fn events_past_the_limit_are_cut_and_counted() {
        let mut body = String::from("BEGIN:VCALENDAR\nX-WR-CALNAME:多い\n");
        for i in 0..(MAX_EVENTS + 25) {
            body.push_str(&format!(
                "BEGIN:VEVENT\nUID:e{i}\nDTSTART;VALUE=DATE:20270101\nSUMMARY:{i}\nEND:VEVENT\n"
            ));
        }
        body.push_str("END:VCALENDAR\n");
        let feed = Feed::parse(&body);
        assert_eq!(feed.len(), MAX_EVENTS);
        assert_eq!(feed.cut(), 25);
        assert_eq!(feed.dropped(), 0);
        // 捨てたのは後ろ。先頭は残る。
        assert_eq!(feed.events.first().map(|e| e.uid.as_str()), Some("e0"));
        assert_eq!(
            feed.events.last().map(|e| e.uid.as_str()),
            Some(format!("e{}", MAX_EVENTS - 1).as_str())
        );
    }

    #[test]
    fn parse_since_keeps_the_future_when_the_past_comes_first() {
        let mut body = String::from("BEGIN:VCALENDAR\nX-WR-CALNAME:多い\n");
        // 日付の順には並ばない。Google の非公開 URL は、何年も前の予定から並ぶ。
        for i in 0..(MAX_EVENTS + 25) {
            body.push_str(&format!(
                "BEGIN:VEVENT\nUID:old{i}\nDTSTART;VALUE=DATE:20200101\n\
                 DTEND;VALUE=DATE:20200102\nSUMMARY:むかし\nEND:VEVENT\n"
            ));
        }
        for i in 0..10 {
            body.push_str(&format!(
                "BEGIN:VEVENT\nUID:new{i}\nDTSTART;VALUE=DATE:20270105\n\
                 DTEND;VALUE=DATE:20270106\nSUMMARY:これから\nEND:VEVENT\n"
            ));
        }
        body.push_str("END:VCALENDAR\n");

        let feed = Feed::parse_since(&body, Date::new(2026, 12, 1));
        let uids: Vec<&str> = feed.events.iter().map(|e| e.uid.as_str()).collect();
        assert_eq!(
            uids,
            [
                "new0", "new1", "new2", "new3", "new4", "new5", "new6", "new7", "new8", "new9"
            ]
        );
        assert_eq!(feed.past(), MAX_EVENTS + 25);
        assert_eq!(feed.cut(), 0);

        // 範囲を問わなければ、今までどおり読んだ順に上限まで。これからの分は落ちる。
        let all = Feed::parse(&body);
        assert_eq!(all.len(), MAX_EVENTS);
        assert_eq!(all.cut(), 35);
        assert_eq!(all.past(), 0);
    }

    #[test]
    fn parse_since_keeps_what_can_still_reach_the_window() {
        let since = Date::new(2026, 12, 1);
        let kept = [
            // 範囲の始まりをまたぐ。
            (
                "DTSTART;VALUE=DATE:20261120\nDTEND;VALUE=DATE:20261210",
                "またぐ",
            ),
            // 範囲の始まりちょうどに終わる。
            (
                "DTSTART;VALUE=DATE:20261130\nDTEND;VALUE=DATE:20261201",
                "きわ",
            ),
            // 時刻帯のずれを吸う余白の中。
            (
                "DTSTART;VALUE=DATE:20261129\nDTEND;VALUE=DATE:20261130",
                "余白",
            ),
            // 過去に始まる繰り返し。
            (
                "DTSTART;TZID=Asia/Tokyo:20200101T100000\nRRULE:FREQ=WEEKLY;BYDAY=MO",
                "RRULE",
            ),
            (
                "DTSTART;TZID=Asia/Tokyo:20200101T100000\nRDATE;TZID=Asia/Tokyo:20270105T100000",
                "RDATE",
            ),
            // 過去の回を差し替える。
            (
                "DTSTART;TZID=Asia/Tokyo:20200101T160000\n\
                 RECURRENCE-ID;TZID=Asia/Tokyo:20200101T100000",
                "RECURRENCE-ID",
            ),
        ];
        for (lines, what) in kept {
            let body = format!("BEGIN:VEVENT\nUID:a\n{lines}\nEND:VEVENT\n");
            let feed = Feed::parse_since(&body, since);
            assert_eq!(feed.len(), 1, "{what}");
            assert_eq!(feed.past(), 0, "{what}");
        }

        // 繰り返さず、範囲より前に終わるものだけを捨てる。
        let body = "BEGIN:VEVENT\nUID:a\nDTSTART;VALUE=DATE:20261001\n\
            DTEND;VALUE=DATE:20261002\nEND:VEVENT\n";
        let feed = Feed::parse_since(body, since);
        assert!(feed.is_empty());
        assert_eq!(feed.past(), 1);
        assert_eq!(feed.cut(), 0);
    }

    #[test]
    fn forget_declined_marks_and_forgets_every_address() {
        let body = "BEGIN:VCALENDAR\n\
            BEGIN:VEVENT\nUID:a\nDTSTART:20261222T140000Z\nSUMMARY:断った\n\
            ATTENDEE;PARTSTAT=DECLINED:mailto:me@example.com\n\
            ATTENDEE;PARTSTAT=DECLINED:mailto:you@example.com\nEND:VEVENT\n\
            BEGIN:VEVENT\nUID:b\nDTSTART:20261223T140000Z\nSUMMARY:出る\n\
            ATTENDEE;PARTSTAT=DECLINED:mailto:you@example.com\nEND:VEVENT\n\
            END:VCALENDAR\n";
        let mut feed = Feed::parse(body);
        assert_eq!(feed.forget_declined("Me@Example.COM"), 1);
        // 捨てずに残す。親の RRULE から、断った回を消すのに要る。
        assert_eq!(feed.len(), 2);
        let marks: Vec<bool> = feed.events.iter().map(|event| event.hidden).collect();
        assert_eq!(marks, [true, false]);
        // 3.12 の約束。誰のアドレスも残らない。
        assert!(feed.events.iter().all(|event| event.declined.is_empty()));
    }

    #[test]
    fn debug_never_says_what_the_events_say() {
        let body = "BEGIN:VCALENDAR\nX-WR-CALNAME:しごとの予定表\n\
            BEGIN:VEVENT\nUID:himitsuno-uid@example.com\nDTSTART:20261222T140000Z\n\
            SUMMARY:たいせつな打ち合わせ\nLOCATION:みなとみらいの会議室\n\
            ATTENDEE;PARTSTAT=DECLINED:mailto:watashi@example.com\nEND:VEVENT\nEND:VCALENDAR\n";
        let feed = Feed::parse(body);
        let mut draft = Draft::default();
        draft.read("SUMMARY", "", "たいせつな打ち合わせ");
        draft.read("LOCATION", "", "みなとみらいの会議室");

        for text in [
            format!("{feed:?}"),
            format!("{:?}", feed.events),
            format!("{draft:?}"),
        ] {
            for secret in [
                "しごとの予定表",
                "himitsuno-uid",
                "たいせつな打ち合わせ",
                "みなとみらいの会議室",
                "watashi@example.com",
            ] {
                assert!(!text.contains(secret), "{secret} が出た: {text}");
            }
        }
    }

    #[test]
    fn an_empty_body_reads_as_nothing() {
        let feed = Feed::parse("");
        assert!(feed.is_empty());
        assert_eq!(feed.len(), 0);
        assert_eq!(feed.dropped(), 0);
        assert_eq!(feed.name(), None);
    }

    #[test]
    fn an_unfinished_event_is_dropped() {
        let feed =
            Feed::parse("BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:a\nDTSTART;VALUE=DATE:20270101\n");
        assert_eq!(feed.len(), 0);
        assert_eq!(feed.dropped(), 1);
    }

    #[test]
    fn durations_read_each_unit() {
        let length = |minutes, exact| Some(Length { minutes, exact });
        assert_eq!(read_duration("PT30M"), length(30, true));
        assert_eq!(read_duration("PT0S"), length(0, true));
        // 日と週だけなら nominal。
        assert_eq!(read_duration("P1W"), length(7 * 24 * 60, false));
        assert_eq!(read_duration("P3D"), length(3 * 24 * 60, false));
        // 混ざったら exact に倒す。
        assert_eq!(read_duration("P1DT2H3M4S"), length(24 * 60 + 123, true));
        for bad in ["", "1H", "P", "PT", "P1X", "PT1D", "P1H", "PT1H2"] {
            assert_eq!(read_duration(bad), None, "{bad}");
        }
    }
}
