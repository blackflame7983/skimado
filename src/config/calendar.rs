//! `[[calendars]]` の設定。
//!
//! URL は暗号のまま持つ。戻すのは `platform::protect` で、ここは Win32 に依存しない。

use crate::text;

use std::fmt;

use toml::Spanned;
use toml_edit::{ArrayOfTables, Item, Table, Value};

use super::{
    ConfigError, Rgb,
    arrange::remove_table,
    document::{Step, edit, missing, remove, set},
    look,
    parse::Source,
    schema,
};

/// 暗号化した URL の目印。
pub const MARK: &str = "protected:";

/// 並び順で決まる色。7つ目からは繰り返す。
const COLORS: [u32; 6] = [0x5b9dff, 0x2dd4bf, 0xf472b6, 0xf5a524, 0xa78bfa, 0x4ade80];

/// `index` 番目のカレンダーの、`color` を省いたときの色。
pub fn color(index: usize) -> Rgb {
    Rgb(COLORS[index % COLORS.len()])
}

/// DPAPI で暗号化した URL。`protected:` の後ろの base64。
///
/// `Debug` にも `Display` にも中身を出さない。ログと誤りの文に URL を残さないため。
#[derive(Clone, PartialEq, Eq)]
pub struct ProtectedUrl(String);

impl ProtectedUrl {
    pub fn new(base64: impl Into<String>) -> Self {
        Self(base64.into())
    }

    /// 暗号のままの base64。戻すのは `platform::protect::unprotect`。
    pub fn base64(&self) -> &str {
        &self.0
    }

    /// 設定ファイルに書く形。
    pub fn to_setting(&self) -> String {
        format!("{MARK}{}", self.0)
    }
}

impl fmt::Debug for ProtectedUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ProtectedUrl(..)")
    }
}

/// 予定を取ってくるカレンダー1本。
#[derive(PartialEq)]
pub struct Calendar {
    /// 省けば、取ってきたカレンダーの名前（`X-WR-CALNAME`）。
    pub name: Option<String>,
    /// 省けば、並び順で決まる色。
    pub color: Option<Rgb>,
    pub url: ProtectedUrl,
}

/// 名前は伏せる。`Config` ごと1行に書き出すところがあり（`app.rs` の `log::debug!`）、
/// 導出した `Debug` だと、利用者が付けたカレンダーの名前がログに出る。
impl fmt::Debug for Calendar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Calendar")
            .field("name", &self.name.as_ref().map(|_| ".."))
            .field("color", &self.color)
            .field("url", &self.url)
            .finish()
    }
}

/// 表を書き足すときに、`[[calendars]]` より前に置く表。`change.rs` の `SECTIONS` と同じ。
const BEFORE: [&str; 6] = ["monitor", "dock", "hotkeys", "swipe", "look", "plugins"];

/// `[[calendars]]` の1か所の書き換え。番号は、設定ファイルでの並び。
#[derive(Clone, PartialEq)]
pub enum CalendarEdit {
    /// 後ろに足す。`name` を省けば、名前の行を書かない。
    Add {
        name: Option<String>,
        color: Rgb,
        url: ProtectedUrl,
    },
    /// `None` なら、名前の行を消す。
    Name(usize, Option<String>),
    Color(usize, Rgb),
    Url(usize, ProtectedUrl),
    Remove(usize),
}

/// 名前と URL は伏せる。`Change` ごと書き出されても、ログに残らないように。
impl fmt::Debug for CalendarEdit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Add { color, .. } => write!(f, "Add({color})"),
            Self::Name(index, name) => write!(f, "Name({index}, {})", name.is_some()),
            Self::Color(index, color) => write!(f, "Color({index}, {color})"),
            Self::Url(index, _) => write!(f, "Url({index})"),
            Self::Remove(index) => write!(f, "Remove({index})"),
        }
    }
}

impl CalendarEdit {
    /// `body` は、BOM を除いた中身。
    pub(super) fn apply(&self, body: &str) -> Result<String, ConfigError> {
        let path = |index: usize| [Step::Key("calendars"), Step::Index(index)];
        let set_one = |index: usize, key: &'static str, value: Value| {
            edit(body, move |root| {
                let table = root
                    .get_mut("calendars")
                    .and_then(|calendars| calendars.get_mut(index))
                    .and_then(Item::as_table_like_mut)
                    .ok_or_else(missing)?;
                set(table, key, value);
                Ok(())
            })
        };
        match self {
            Self::Add { name, color, url } => {
                edit(body, |root| add(root, name.as_deref(), *color, url))
            }
            Self::Name(index, None) => {
                // 消すものがなければ、書かずに済ませる。
                remove(body, &path(*index), "name")
            }
            Self::Name(index, Some(name)) => set_one(*index, "name", name.as_str().into()),
            Self::Color(index, color) => set_one(*index, "color", color.to_string().into()),
            Self::Url(index, url) => set_one(*index, "url", url.to_setting().into()),
            Self::Remove(index) => remove_table(body, &path(*index)),
        }
    }
}

/// 並びの最後に足す。初めての1本は、`[look]` などの表の後ろ、ページより前に書く。
fn add(
    root: &mut Item,
    name: Option<&str>,
    color: Rgb,
    url: &ProtectedUrl,
) -> Result<(), ConfigError> {
    let root = root.as_table_mut().ok_or_else(missing)?;
    let mut table = Table::new();
    if let Some(name) = name {
        table.insert("name", name.into());
    }
    table.insert("color", color.to_string().into());
    table.insert("url", url.to_setting().into());
    match root.get_mut("calendars") {
        Some(Item::ArrayOfTables(tables)) => {
            table.decor_mut().set_prefix("\n");
            // 位置がなければ、前の表に続く。
            tables.push(table);
        }
        Some(Item::Value(Value::Array(tables))) => tables.push(table.into_inline_table()),
        Some(_) => {
            return Err(ConfigError::new(text::config::calendars_not_table()));
        }
        None => {
            let position = BEFORE
                .iter()
                .filter_map(|section| root.get(section)?.as_table()?.position())
                .max();
            // 同じ位置なら、あとから足した表が後ろに並ぶ。0 は、最初の表より前。
            table.set_position(Some(position.unwrap_or(0)));
            table.decor_mut().set_prefix("\n");
            let mut tables = ArrayOfTables::new();
            tables.push(table);
            root.insert("calendars", tables.into());
        }
    }
    Ok(())
}

/// `[[calendars]]` を読む。数に上限は設けない。
pub fn calendars(source: Source, raw: Vec<schema::Calendar>) -> Result<Vec<Calendar>, ConfigError> {
    raw.into_iter()
        .map(|raw| {
            Ok(Calendar {
                name: raw
                    .name
                    .map(Spanned::into_inner)
                    .filter(|name| !name.is_empty()),
                color: look::color(source, "color", raw.color)?,
                url: url(source, raw.url)?,
            })
        })
        .collect()
}

/// 暗号化した URL だけを受け取る。平文は断る。
fn url(source: Source, raw: Spanned<String>) -> Result<ProtectedUrl, ConfigError> {
    let at = raw.span();
    match raw.get_ref().strip_prefix(MARK) {
        // 中身の正しさは、戻すときにわかる。ここでは、空でないことだけを見る。
        Some(base64) if !base64.is_empty() => Ok(ProtectedUrl::new(base64)),
        _ => Err(source.error(at, text::config::calendar_plain_url())),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{
        super::{Config, parse},
        *,
    };

    fn read(lines: &str) -> Result<Config, ConfigError> {
        let text = format!("version = 1\n[[pages]]\nid = \"main\"\n{lines}");
        parse(&text, Path::new(""))
    }

    /// 本物ではない、形だけの暗号文。
    const SEALED: &str = "protected:AQAAANCMnd8BFdERjHoAwE";

    /// 書き換えて、読み直した設定。
    fn after(text: &str, edit: CalendarEdit) -> (String, Config) {
        let edited = super::super::Change::Calendar(edit).apply(text).unwrap();
        let config =
            parse(&edited, Path::new("")).unwrap_or_else(|error| panic!("{error}\n{edited}"));
        (edited, config)
    }

    fn sealed(tag: &str) -> ProtectedUrl {
        ProtectedUrl::new(format!("AQAAAN{tag}"))
    }

    fn add(name: Option<&str>, color: u32, tag: &str) -> CalendarEdit {
        CalendarEdit::Add {
            name: name.map(str::to_owned),
            color: Rgb(color),
            url: sealed(tag),
        }
    }

    #[test]
    fn the_first_calendar_goes_after_the_look_and_before_the_pages() {
        use super::super::change::tests::BUSY;
        for (text, previous) in [
            (super::super::EXAMPLE, "[look]"),
            (BUSY, "gap = 8"),
            ("version = 1\n\n[[pages]]\nid = \"main\"\n", "version = 1"),
        ] {
            let (edited, config) = after(text, add(Some("仕事"), 0x5b9dff, "a"));
            let [calendar] = &config.calendars[..] else {
                panic!("1本だけ\n{edited}");
            };
            assert_eq!(calendar.name.as_deref(), Some("仕事"));
            assert_eq!(calendar.color, Some(Rgb(0x5b9dff)));
            assert_eq!(calendar.url, sealed("a"));
            let at = edited.find("\n[[calendars]]").unwrap();
            assert!(edited.find(previous).unwrap() < at, "{edited}");
            assert!(at < edited.find("\n[[pages]]").unwrap(), "{edited}");
            // 書き足しただけで、ほかの行は変わらない。
            let kept: String = edited
                .split_inclusive('\n')
                .filter(|line| {
                    !line.starts_with("[[calendars]]")
                        && !line.starts_with("name = \"仕事\"")
                        && !line.starts_with("color = ")
                        && !line.starts_with("url = ")
                })
                .collect();
            assert_eq!(
                kept.replace("\n\n\n", "\n\n"),
                text.replace("\n\n\n", "\n\n")
            );
        }
    }

    #[test]
    fn the_next_calendars_follow_the_last_one() {
        let text = super::super::EXAMPLE;
        let (text, _) = after(text, add(Some("一"), 0x5b9dff, "a"));
        let (text, _) = after(&text, add(None, 0x2dd4bf, "b"));
        let (edited, config) = after(&text, add(Some("三"), 0xf472b6, "c"));
        let urls: Vec<_> = config
            .calendars
            .iter()
            .map(|calendar| calendar.url.clone())
            .collect();
        assert_eq!(urls, [sealed("a"), sealed("b"), sealed("c")]);
        assert_eq!(config.calendars[1].name, None);
        let last = edited.rfind("\n[[calendars]]").unwrap();
        assert!(last < edited.find("\n[[pages]]").unwrap(), "{edited}");
        assert_eq!(edited.matches("\n[[calendars]]").count(), 3);
    }

    #[test]
    fn name_color_and_url_change_only_their_own_line() {
        let start = format!(
            "version = 1\n\n[[calendars]] # 仕事\nname = \"仕事\"   # 名前\ncolor = \"#5B9DFF\"\nurl = \"{SEALED}\"\n\n\
             [[calendars]]\nurl = \"{SEALED}\"\n\n[[pages]]\nid = \"main\"\n"
        );
        let (edited, config) = after(&start, CalendarEdit::Name(0, Some("家族".into())));
        assert_eq!(config.calendars[0].name.as_deref(), Some("家族"));
        assert!(edited.contains("name = \"家族\"   # 名前\n"), "{edited}");
        assert_eq!(edited.lines().count(), start.lines().count());

        let (edited, config) = after(&start, CalendarEdit::Color(1, Rgb(0xa78bfa)));
        assert_eq!(config.calendars[1].color, Some(Rgb(0xa78bfa)));
        assert_eq!(
            edited.lines().count(),
            start.lines().count() + 1,
            "{edited}"
        );

        let (edited, config) = after(&start, CalendarEdit::Url(0, sealed("new")));
        assert_eq!(config.calendars[0].url, sealed("new"));
        assert_eq!(
            config.calendars[1].url.base64(),
            &SEALED["protected:".len()..]
        );
        assert_eq!(edited.lines().count(), start.lines().count());

        // 名前を消すと、行ごと消える。
        let (edited, config) = after(&start, CalendarEdit::Name(0, None));
        assert_eq!(config.calendars[0].name, None);
        assert!(!edited.contains("仕事\""), "{edited}");
        assert!(edited.contains("[[calendars]] # 仕事"), "{edited}");
        // 消す名前がなくても、誤りにしない。
        let (edited, _) = after(&start, CalendarEdit::Name(1, None));
        assert_eq!(edited, start);
    }

    #[test]
    fn a_removed_calendar_takes_its_lines_with_it() {
        let start = format!(
            "version = 1\n\n[[calendars]]\nname = \"一\"\nurl = \"{SEALED}\"\n\n\
             [[calendars]]\nname = \"二\"\nurl = \"{SEALED}\"\n\n[[pages]]\nid = \"main\"\n"
        );
        let (edited, config) = after(&start, CalendarEdit::Remove(0));
        let [calendar] = &config.calendars[..] else {
            panic!("{edited}");
        };
        assert_eq!(calendar.name.as_deref(), Some("二"));
        assert!(!edited.contains("一"), "{edited}");
        let (edited, config) = after(&edited, CalendarEdit::Remove(0));
        assert!(config.calendars.is_empty());
        assert!(!edited.contains("calendars"), "{edited}");
        assert!(edited.contains("[[pages]]"), "{edited}");
    }

    #[test]
    fn edits_keep_crlf_and_the_inline_form() {
        let crlf = super::super::EXAMPLE.replace('\n', "\r\n");
        let (edited, config) = after(&crlf, add(Some("仕事"), 0x5b9dff, "a"));
        assert_eq!(config.calendars.len(), 1);
        assert_eq!(edited.matches('\n').count(), edited.matches("\r\n").count());

        let inline = format!(
            "version = 1\ncalendars = [{{ url = \"{SEALED}\" }}]\n\n[[pages]]\nid = \"main\"\n"
        );
        let (edited, config) = after(&inline, add(None, 0x2dd4bf, "b"));
        assert_eq!(config.calendars.len(), 2);
        assert!(!edited.contains("[[calendars]]"), "{edited}");
        let (_, config) = after(&edited, CalendarEdit::Remove(0));
        assert_eq!(config.calendars[0].url, sealed("b"));
    }

    #[test]
    fn a_missing_calendar_is_not_written() {
        let text = super::super::EXAMPLE;
        for edit in [
            CalendarEdit::Color(0, Rgb(0)),
            CalendarEdit::Url(0, sealed("a")),
            CalendarEdit::Remove(0),
        ] {
            assert!(super::super::Change::Calendar(edit).apply(text).is_err());
        }
    }

    #[test]
    fn debug_of_an_edit_hides_the_name_and_the_url() {
        let shown = format!("{:?}", add(Some("ひみつ"), 0x5b9dff, "secret"));
        assert!(
            !shown.contains("ひみつ") && !shown.contains("secret"),
            "{shown}"
        );
        let shown = format!("{:?}", CalendarEdit::Name(0, Some("ひみつ".into())));
        assert!(!shown.contains("ひみつ"), "{shown}");
    }

    #[test]
    fn url_is_kept_sealed_and_never_shown() {
        let config = read(&format!("[[calendars]]\nurl = \"{SEALED}\"")).unwrap();
        let [calendar] = &config.calendars[..] else {
            panic!("1本だけ");
        };
        assert_eq!(calendar.url.base64(), "AQAAANCMnd8BFdERjHoAwE");
        assert_eq!(calendar.url.to_setting(), SEALED);
        assert_eq!(format!("{:?}", calendar.url), "ProtectedUrl(..)");
        // 設定全体を書き出しても、暗号文は出ない。
        let shown = format!("{config:?}");
        assert!(!shown.contains("AQAAAN"), "{shown}");
    }

    #[test]
    fn a_plain_url_is_refused_without_showing_it() {
        let secret = "https://calendar.example.com/ical/abc/private-xyz/basic.ics";
        for written in [secret, "", "protected:"] {
            let error = read(&format!("[[calendars]]\nurl = \"{written}\"")).unwrap_err();
            assert_eq!(
                error.message(),
                text::config::calendar_plain_url(),
                "{written}"
            );
            let shown = error.to_string();
            assert!(
                !shown.contains("://") && !shown.contains("private"),
                "{shown}"
            );
        }
    }

    #[test]
    fn debug_never_says_what_a_calendar_is_called() {
        let config = read(&format!(
            "[[calendars]]\nname = \"ひみつの用事\"\ncolor = \"#2DD4BF\"\nurl = \"{SEALED}\""
        ))
        .unwrap();
        // 設定全体を1行に書き出しても、名前も暗号文も出ない。
        let shown = format!("{config:?}");
        assert!(!shown.contains("ひみつ"), "{shown}");
        assert!(!shown.contains("AQAAAN"), "{shown}");
        // 色と、名前があることは出る。
        assert!(shown.contains("2dd4bf") || shown.contains("Rgb"), "{shown}");
    }

    #[test]
    fn name_and_color_can_be_left_out() {
        let config = read(&format!(
            "[[calendars]]\nurl = \"{SEALED}\"\n\
             [[calendars]]\nname = \"仕事\"\ncolor = \"#2DD4BF\"\nurl = \"{SEALED}\""
        ))
        .unwrap();
        let read = |index: usize| {
            let calendar = &config.calendars[index];
            (calendar.name.clone(), calendar.color)
        };
        assert_eq!(read(0), (None, None));
        assert_eq!(read(1), (Some("仕事".into()), Some(Rgb(0x2dd4bf))));
    }

    #[test]
    fn colors_repeat_after_the_sixth_calendar() {
        assert_eq!(color(0), Rgb(0x5b9dff));
        assert_eq!(color(5), Rgb(0x4ade80));
        assert_eq!(color(6), color(0));
        assert_eq!(color(13), color(1));
        // 6色とも違う。
        for (index, one) in COLORS.iter().enumerate() {
            assert!(!COLORS[..index].contains(one), "{one:06x}");
        }
    }

    #[test]
    fn nothing_changes_without_any_calendar() {
        assert!(read("").unwrap().calendars.is_empty());
    }
}
