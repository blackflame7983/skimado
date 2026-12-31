//! 「予定」のページ。Google カレンダーの「iCal 形式の非公開 URL」を、クリップボードから受け取る。
//!
//! URL を知っている人は予定を読めるので、画面にも、ログにも、誤りの文にも出さない。欄に打たせない
//! のも、画面に出さないため。設定ファイルには、暗号化して書く。

use std::collections::{HashMap, HashSet};

use gpui::{
    App, AppContext as _, Context, Div, InteractiveElement as _, ParentElement as _, SharedString,
    Styled as _, Window, div, prelude::FluentBuilder as _, px,
};

use super::{
    entry::Entry,
    look::dot,
    parts::{self, card, pressable, row, small, title},
    style,
    view::{Field, Page, Settings},
};
use crate::{
    config::{
        self, Board, Calendar, CalendarEdit, Change, Kind, ProtectedUrl, Rgb, calendar_color,
    },
    platform::{
        clock::{self, LocalTime},
        protect, tray,
    },
    text,
    widgets::{
        schedule::{self, Checked},
        source,
    },
};

/// 選べる色。並び順で決まる色と同じ6つ。
const COLORS: [(text::Label, u32); 6] = [
    (text::calendars::blue, 0x5b9dff),
    (text::calendars::green, 0x2dd4bf),
    (text::calendars::pink, 0xf472b6),
    (text::calendars::orange, 0xf5a524),
    (text::calendars::purple, 0xa78bfa),
    (text::calendars::lime, 0x4ade80),
];

/// 配信元が付けた名前の、文字の数の上限。
const NAME: usize = 40;

/// 伏せた URL の見せ方。長さは、本物の長さと関わりがない。
const MASKED: &str = "••••••••••••••••";

/// 名前の欄の持ち主。暗号のままの URL で、カレンダーを見分ける。並びが変わっても、別のカレンダーに
/// 名前を付けない。
#[derive(Clone, PartialEq, Eq)]
pub struct Sealed(String);

/// このページの状態。
#[derive(Default)]
pub struct Calendars {
    /// この画面で最後に読んだ結果。鍵は、暗号のままの URL。
    statuses: HashMap<String, Status>,
    /// 名前の欄。設定の並びと同じ数。
    names: Vec<Entry<Sealed>>,
    /// 貼られた URL を確かめている間だけある。`Some(None)` は足すとき、`Some(Some(番号))` は貼り直すとき。
    pasting: Option<Option<usize>>,
}

impl Calendars {
    /// 名前の欄にいれば、書きかけの文字を捨てる。
    pub fn restore(&mut self, window: &mut Window, cx: &mut Context<Settings>) {
        for entry in &mut self.names {
            entry.restore(window, cx);
        }
    }
}

/// 1本のカレンダーを、この画面で読んだ結果。
#[derive(Clone, PartialEq, Eq)]
enum Status {
    Checking,
    Read {
        /// 読めた時刻。時と分。
        at: (u8, u8),
        upcoming: usize,
    },
    /// 読めない理由。URL を含まない。
    Failed(SharedString),
}

impl Status {
    fn of(checked: &Result<Checked, String>, time: LocalTime) -> Self {
        match checked {
            Ok(checked) => Self::Read {
                at: (time.hour, time.minute),
                upcoming: checked.upcoming,
            },
            Err(reason) => Self::Failed(reason.clone().into()),
        }
    }

    /// 1行目と、その下の小さな文。
    fn lines(&self) -> (SharedString, Option<SharedString>) {
        match self {
            Self::Checking => (text::calendars::checking().into(), None),
            Self::Read {
                at: (hour, minute),
                upcoming,
            } => (
                text::calendars::read_at(hour, format_args!("{:02}", minute)).into(),
                Some(match upcoming {
                    0 => text::calendars::none().into(),
                    count => text::calendars::count(count).into(),
                }),
            ),
            Self::Failed(reason) => (text::calendars::read_failed().into(), Some(reason.clone())),
        }
    }
}

/// クリップボードの文字を、読みに行く URL にする。断るときは、利用者に見せる1行を返す。
///
/// `webcal://` は `https://` に読み替える。`http` は、試験に使う自分の PC のサーバーだけを許す。
pub fn pasted(text: Option<&str>) -> Result<String, &'static str> {
    let text = text.map(str::trim).unwrap_or_default();
    if text.is_empty() || text.contains(char::is_whitespace) {
        return Err(text::calendars::clipboard_empty());
    }
    let Some((scheme, rest)) = text.split_once("://") else {
        return Err(text::calendars::clipboard_empty());
    };
    if rest.is_empty() {
        return Err(text::calendars::clipboard_empty());
    }
    match scheme.to_ascii_lowercase().as_str() {
        "https" => Ok(text.to_owned()),
        "webcal" => Ok(format!("https://{rest}")),
        "http" if is_loopback(host_of(text).unwrap_or_default()) => Ok(text.to_owned()),
        "http" => Err(text::calendars::https_only()),
        _ => Err(text::calendars::clipboard_empty()),
    }
}

fn is_loopback(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "[::1]") || host.eq_ignore_ascii_case("localhost")
}

/// URL のホストの名前。利用者に、どこのカレンダーかを伝えるのに使う。ホストは秘密ではない。
pub fn host_of(url: &str) -> Option<&str> {
    let (_, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let host = match host.strip_prefix('[') {
        // IPv6 は角かっこの中に `:` がある。
        Some(_) => host.split_inclusive(']').next()?,
        None => host.split(':').next()?,
    };
    (!host.is_empty()).then_some(host)
}

/// 新しく足すカレンダーの色。まだどのカレンダーも使っていない最初の色。全部使っていれば、並び順の色。
pub fn next_color(calendars: &[Calendar]) -> Rgb {
    let used: HashSet<u32> = calendars
        .iter()
        .enumerate()
        .map(|(index, calendar)| calendar.color.unwrap_or(calendar_color(index)).0)
        .collect();
    COLORS
        .iter()
        .map(|&(_, color)| color)
        .find(|color| !used.contains(color))
        .map_or_else(|| calendar_color(calendars.len()), Rgb)
}

/// 取ってきた名前がなければ、番号で呼ぶ。
///
/// 名前を決めるのは配信元なので、そのままでは、設定ファイルに何でも書けてしまう。
fn name_or_number(name: Option<String>, count: usize) -> String {
    name.map(|name| config::plain_line(&name, NAME))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| text::calendars::untitled(&count + 1))
}

/// クリップボードの文字。試験用の版では、ここだけを差し替える。
fn clipboard_text(cx: &App) -> Option<String> {
    cx.read_from_clipboard().and_then(|item| item.text())
}

/// 貼られた URL を確かめて、暗号化したもの。
struct Accepted {
    url: ProtectedUrl,
    checked: Checked,
}

/// 同じ URL がすでにあるか。比べるのは、暗号を戻した URL どうし。戻せないものは、違うとみなす。
fn is_known(url: &str, known: &[ProtectedUrl]) -> bool {
    known.iter().any(|sealed| {
        protect::unprotect(sealed.base64()).is_ok_and(|secret| secret.expose() == url)
    })
}

/// 背景のスレッドで、重なりを調べ、読んで確かめ、暗号化する。
fn accept(url: String, known: Vec<ProtectedUrl>, time: LocalTime) -> Result<Accepted, String> {
    if is_known(&url, &known) {
        return Err(text::calendars::already_added().into());
    }
    let checked = schedule::check(&url, time)?;
    let sealed = protect::protect(&url).map_err(|error| error.reason().to_owned())?;
    Ok(Accepted {
        url: ProtectedUrl::new(sealed),
        checked,
    })
}

impl Settings {
    pub fn calendars_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let calendars = self.config.calendars.clone();
        let mut page = div().child(title(text::calendars::title()));
        if calendars.is_empty() {
            page = page.child(how_to());
        }
        for (index, calendar) in calendars.iter().enumerate() {
            page = page.child(
                div()
                    .id(("calendar", index))
                    .mb(px(12.))
                    .child(self.calendar_card(index, calendar, window, cx)),
            );
        }
        if !calendars.is_empty() && !source::is_placed(&[Kind::Events], &self.config) {
            let guide = self.guide(
                text::calendars::tile_missing(),
                text::calendars::tile_missing_note(),
                Page::Board(Board::Dock),
                window,
                cx,
            );
            page = page.child(card([guide]).mb(px(12.)));
        }
        let is_pasting = self.calendars.pasting.is_some();
        let label = match (is_pasting, calendars.is_empty()) {
            (true, _) => text::calendars::checking(),
            (false, true) => text::calendars::paste(),
            (false, false) => text::calendars::add(),
        };
        let add = parts::face("calendar-add", label)
            .when(!is_pasting, |face| parts::chosen("calendar-add", face));
        let add = pressable("calendar-add", label, add, window, cx)
            .disabled(is_pasting)
            .on_click(
                cx.listener(|settings, _, window, cx| settings.paste_calendar(None, window, cx)),
            );
        page.child(
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .child(add)
                .children(self.problem(Field::Calendars).map(parts::problem)),
        )
        .when(!calendars.is_empty(), |page| {
            page.child(small(text::calendars::url_note()).mt(px(12.)))
        })
    }

    fn calendar_card(
        &mut self,
        index: usize,
        calendar: &Calendar,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let key = calendar.url.base64().to_owned();
        let status = self.calendars.statuses.get(&key).cloned();
        let color = calendar.color.unwrap_or(calendar_color(index));
        let is_pasting = self.calendars.pasting.is_some();

        let title = match &calendar.name {
            Some(name) => name.clone(),
            None => text::calendars::untitled(&index + 1),
        };
        let entry = self.calendars.names.get(index);
        let refusal = entry.and_then(|entry| entry.refusal(cx));
        let name = match entry {
            Some(entry) => entry.draw(text::calendars::name(), window, cx).w(px(240.)),
            None => div(),
        };
        let masked = div()
            .h(px(34.))
            .px(px(12.))
            .flex()
            .items_center()
            .rounded(style::RADIUS)
            .bg(style::FIELD)
            .text_color(style::MUTED)
            .child(MASKED);
        let again = parts::face(
            format!("calendar-again-{index}"),
            text::calendars::paste_again(),
        );
        let again = pressable(
            format!("calendar-again-{index}"),
            text::calendars::paste_again_title(&title),
            again,
            window,
            cx,
        )
        .disabled(is_pasting)
        .on_click(cx.listener(move |settings, _, window, cx| {
            settings.paste_calendar(Some(index), window, cx);
        }));
        let dots = parts::one_of(div(), text::calendars::color(), COLORS.len())
            .flex()
            .items_center()
            .children(COLORS.iter().enumerate().map(|(at, &(label, value))| {
                let (label, value) = (label(), Rgb(value));
                dot(
                    format!("calendar-color-{index}-{label}"),
                    label,
                    value,
                    at,
                    color == value,
                    window,
                    cx,
                )
                .on_click(cx.listener(move |settings, _, window, cx| {
                    let change = Change::Calendar(CalendarEdit::Color(index, value));
                    settings.change(Field::Calendar(index), change, window, cx);
                }))
            }));
        let (state, note) = match status {
            Some(status) => status.lines(),
            None => (text::calendars::not_read_yet().into(), None),
        };
        let is_checking = status_is_checking(self.calendars.statuses.get(&key));
        let read = parts::face(
            format!("calendar-read-{index}"),
            text::calendars::read_now(),
        );
        let read = pressable(
            format!("calendar-read-{index}"),
            text::calendars::read_now_title(&title),
            read,
            window,
            cx,
        )
        .disabled(is_checking)
        .on_click(cx.listener(move |settings, _, _, cx| settings.read_now(index, cx)));
        let remove = parts::danger(
            format!("calendar-remove-{index}"),
            text::calendars::delete(),
        );
        let remove = pressable(
            format!("calendar-remove-{index}"),
            text::calendars::delete_title(&title),
            remove,
            window,
            cx,
        )
        .on_click(cx.listener(move |settings, _, window, cx| {
            if settings.commit(window, cx) {
                let change = Change::Calendar(CalendarEdit::Remove(index));
                settings.change(Field::Calendar(index), change, window, cx);
            }
        }));
        card([
            row(text::calendars::name_short(), None, refusal, name),
            row(
                self.url_title(calendar),
                Some(text::calendars::url_note_stored().into()),
                None,
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(masked)
                    .child(again),
            ),
            row(text::calendars::color(), None, None, dots),
            row(state, note, None, read),
            row("", None, self.problem(Field::Calendar(index)), remove),
        ])
    }

    /// どのサイトの URL か。戻せなければ、サイトの名前を省く。
    fn url_title(&self, calendar: &Calendar) -> String {
        let secret = protect::unprotect(calendar.url.base64()).ok();
        let host = secret.and_then(|secret| host_of(secret.expose()).map(text::calendars::url_of));
        host.unwrap_or_else(|| text::calendars::url().into())
    }

    /// クリップボードの URL を、`replace` の番号のカレンダーの URL にする。`None` なら足す。
    pub fn paste_calendar(
        &mut self,
        replace: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.calendars.pasting.is_some() || !self.commit(window, cx) {
            return;
        }
        let field = replace.map_or(Field::Calendars, Field::Calendar);
        self.problem = None;
        let url = match pasted(clipboard_text(cx).as_deref()) {
            Ok(url) => url,
            Err(problem) => return self.report(field, problem, cx),
        };
        let known: Vec<_> = self
            .config
            .calendars
            .iter()
            .map(|calendar| calendar.url.clone())
            .collect();
        // 貼り直す相手は、暗号のままの URL で覚える。確かめる間に並びが変わっても、別のものを替えない。
        let target = replace.and_then(|index| known.get(index).cloned());
        let time = clock::now().0;
        self.calendars.pasting = Some(replace);
        cx.notify();
        let accepting = cx.background_spawn(async move { accept(url, known, time) });
        cx.spawn_in(window, async move |settings, cx| {
            let accepted = accepting.await;
            // 失敗するのは、画面を閉じたときだけ。
            let _ = settings.update_in(cx, |settings, window, cx| {
                settings.calendars.pasting = None;
                cx.notify();
                let Accepted { url, checked } = match accepted {
                    Ok(accepted) => accepted,
                    Err(problem) => return settings.report(field, problem, cx),
                };
                let status = Status::of(&Ok(checked.clone()), time);
                let calendars = &settings.config.calendars;
                let edit = match &target {
                    None => CalendarEdit::Add {
                        name: Some(name_or_number(checked.name, calendars.len())),
                        color: next_color(calendars),
                        url: url.clone(),
                    },
                    Some(target) => match calendars
                        .iter()
                        .position(|calendar| calendar.url == *target)
                    {
                        Some(index) => CalendarEdit::Url(index, url.clone()),
                        None => {
                            return settings.report(
                                field,
                                text::calendars::deleted_meanwhile(),
                                cx,
                            );
                        }
                    },
                };
                settings
                    .calendars
                    .statuses
                    .insert(url.base64().to_owned(), status);
                settings.change(field, Change::Calendar(edit), window, cx);
            });
        })
        .detach();
    }

    /// 読み直して、ドックにも読み直させる。
    fn read_now(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(calendar) = self.config.calendars.get(index) else {
            return;
        };
        let url = calendar.url.clone();
        self.check_calendars(vec![url], cx);
        if let Err(error) = tray::post_refresh() {
            log::warn!("ドックに、予定を読み直すよう伝えられません: {error}");
        }
    }

    /// まだこの画面で読んでいないカレンダーを読む。このページを見ているときだけ。
    pub fn check_unread_calendars(&mut self, cx: &mut Context<Self>) {
        let unread: Vec<_> = self
            .config
            .calendars
            .iter()
            .filter(|calendar| !self.calendars.statuses.contains_key(calendar.url.base64()))
            .map(|calendar| calendar.url.clone())
            .collect();
        if !unread.is_empty() {
            self.check_calendars(unread, cx);
        }
    }

    /// `urls` を、1本ずつ順に読む。結果は、読み終わるたびに出す。
    fn check_calendars(&mut self, urls: Vec<ProtectedUrl>, cx: &mut Context<Self>) {
        for url in &urls {
            self.calendars
                .statuses
                .insert(url.base64().to_owned(), Status::Checking);
        }
        cx.notify();
        cx.spawn(async move |settings, cx| {
            for url in urls {
                let time = clock::now().0;
                let sealed = url.clone();
                let checked = cx
                    .background_spawn(async move { schedule::check_sealed(&sealed, time) })
                    .await;
                let updated = settings.update(cx, |settings, cx| {
                    let status = Status::of(&checked, time);
                    settings
                        .calendars
                        .statuses
                        .insert(url.base64().to_owned(), status);
                    cx.notify();
                });
                if updated.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    /// 名前の欄を、設定の並びに合わせる。
    pub fn follow_calendars(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let calendars = self.config.calendars.clone();
        self.calendars.names.truncate(calendars.len());
        while self.calendars.names.len() < calendars.len() {
            let entry = Entry::new(text::calendars::unnamed(), window, cx);
            self.calendars.names.push(entry);
        }
        for (entry, calendar) in self.calendars.names.iter_mut().zip(calendars.iter()) {
            let owner = Sealed(calendar.url.base64().to_owned());
            entry.follow(
                Some((owner, calendar.name.clone().unwrap_or_default())),
                window,
                cx,
            );
        }
    }

    /// 書きかけの名前を、設定に書く。書けなければ `false`。
    pub fn commit_calendar_names(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let written: Vec<_> = self
            .calendars
            .names
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| Some((index, entry.written(window, cx)?)))
            .collect();
        for (at, (Sealed(owner), old, written)) in written {
            let calendars = &self.config.calendars;
            let found = calendars
                .iter()
                .position(|calendar| calendar.url.base64() == owner);
            let Some(index) =
                found.filter(|&index| calendars[index].name.as_deref().unwrap_or_default() == old)
            else {
                continue;
            };
            let name = (!written.is_empty()).then_some(written);
            let change = Change::Calendar(CalendarEdit::Name(index, name));
            let is_written = self.change(Field::Calendar(index), change, window, cx);
            let reason = self.take_problem(Field::Calendar(index));
            if let Some(entry) = self.calendars.names.get_mut(at) {
                match is_written {
                    true => entry.accept(window, cx),
                    false => entry.refuse(reason, window, cx),
                }
            }
            if !is_written {
                return false;
            }
        }
        true
    }
}

fn status_is_checking(status: Option<&Status>) -> bool {
    status == Some(&Status::Checking)
}

/// カレンダーがないときの説明。
fn how_to() -> Div {
    let step = |number: &'static str, text: &'static str| {
        div()
            .flex()
            .gap(px(8.))
            .child(div().w(px(16.)).text_color(style::MUTED).child(number))
            .child(div().flex_1().min_w_0().child(parts::spoken(text)))
    };
    card([div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .px(style::INSET)
        .py(style::INSET)
        .child(parts::spoken(text::calendars::intro()))
        .child(step("1", text::calendars::step_settings()))
        .child(step("2", text::calendars::step_calendar()))
        .child(step("3", text::calendars::step_copy()))
        .child(small(text::calendars::secret_note()))])
    .mb(px(12.))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::config;

    #[test]
    fn a_pasted_url_is_read_as_https() {
        for (text, expected) in [
            (
                "  https://calendar.google.com/calendar/ical/a%40b/private-x/basic.ics\n",
                "https://calendar.google.com/calendar/ical/a%40b/private-x/basic.ics",
            ),
            (
                "webcal://example.com/basic.ics",
                "https://example.com/basic.ics",
            ),
            (
                "WEBCAL://example.com/basic.ics",
                "https://example.com/basic.ics",
            ),
            ("HTTPS://example.com/a.ics", "HTTPS://example.com/a.ics"),
            (
                "http://127.0.0.1:8000/basic.ics",
                "http://127.0.0.1:8000/basic.ics",
            ),
            ("http://localhost/basic.ics", "http://localhost/basic.ics"),
        ] {
            assert_eq!(pasted(Some(text)), Ok(expected.to_owned()), "{text}");
        }
    }

    #[test]
    fn what_is_not_a_url_is_refused_without_repeating_it() {
        for text in [
            None,
            Some(""),
            Some("   "),
            Some("予定"),
            Some("https://"),
            Some("a b://c"),
            Some("ftp://x/y"),
        ] {
            assert_eq!(
                pasted(text),
                Err(text::calendars::clipboard_empty()),
                "{text:?}"
            );
        }
        assert_eq!(
            pasted(Some("http://calendar.google.com/basic.ics")),
            Err("https で始まる URL を貼ってください")
        );
        // 自分の PC のように見える、ほかのホスト。
        assert!(pasted(Some("http://localhost.example.com/basic.ics")).is_err());
        assert!(pasted(Some("http://127.0.0.1@example.com/basic.ics")).is_err());
    }

    #[test]
    fn the_host_is_the_only_part_that_is_shown() {
        for (url, host) in [
            (
                "https://calendar.google.com/calendar/ical/x/private-y/basic.ics",
                "calendar.google.com",
            ),
            ("https://example.com:8443/a?b#c", "example.com"),
            ("https://user:pass@example.com/a", "example.com"),
            ("http://[::1]:9000/a", "[::1]"),
        ] {
            assert_eq!(host_of(url), Some(host), "{url}");
        }
        assert_eq!(host_of("no-scheme"), None);
    }

    fn calendars(lines: &str) -> Vec<Calendar> {
        let text = format!("version = 1\n[[pages]]\nid = \"main\"\n{lines}");
        let config = config::parse(&text, Path::new("")).unwrap();
        config
            .calendars
            .iter()
            .map(|calendar| Calendar {
                name: calendar.name.clone(),
                color: calendar.color,
                url: calendar.url.clone(),
            })
            .collect()
    }

    #[test]
    fn a_new_calendar_takes_the_first_color_nobody_uses() {
        assert_eq!(next_color(&[]), Rgb(0x5b9dff));
        let one = "[[calendars]]\nurl = \"protected:A\"\n";
        // 色を省いた1本目は、青を使っている。
        assert_eq!(next_color(&calendars(one)), Rgb(0x2dd4bf));
        let chosen = "[[calendars]]\ncolor = \"#2DD4BF\"\nurl = \"protected:A\"\n";
        assert_eq!(next_color(&calendars(chosen)), Rgb(0x5b9dff));
        let all: String = COLORS
            .iter()
            .map(|(_, color)| {
                format!("[[calendars]]\ncolor = \"#{color:06X}\"\nurl = \"protected:A\"\n")
            })
            .collect();
        assert_eq!(next_color(&calendars(&all)), calendar_color(6));
    }

    #[test]
    fn a_calendar_without_a_name_is_numbered() {
        assert_eq!(name_or_number(Some(" 仕事 ".into()), 0), "仕事");
        assert_eq!(name_or_number(Some(" ".into()), 1), "カレンダー 2");
        assert_eq!(
            name_or_number(Some("仕事\n\u{202e}用".into()), 0),
            "仕事  用"
        );
        let long = name_or_number(Some("長".repeat(1_000)), 0);
        assert_eq!(long.chars().count(), NAME);
        assert_eq!(name_or_number(None, 2), "カレンダー 3");
    }

    #[test]
    fn a_status_tells_when_it_was_read_and_how_many_are_coming() {
        let read = Status::Read {
            at: (9, 5),
            upcoming: 12,
        };
        assert_eq!(
            read.lines(),
            (
                "9:05 に読めました".into(),
                Some("この先 1 か月の予定 12 件".into())
            )
        );
        let none = Status::Read {
            at: (23, 59),
            upcoming: 0,
        };
        assert_eq!(
            none.lines().1,
            Some("この先 1 か月の予定はありません".into())
        );
    }

    #[test]
    fn the_colors_are_the_same_as_the_ones_given_in_order() {
        for (index, &(_, color)) in COLORS.iter().enumerate() {
            assert_eq!(calendar_color(index), Rgb(color));
        }
    }
}
