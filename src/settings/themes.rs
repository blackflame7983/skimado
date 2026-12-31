//! 「見た目」のページの、テーマを選ぶ所と、取っておく所。

use std::path::{Path, PathBuf};

use gpui::{
    AppContext as _, ClickEvent, Context, Div, Entity, FontWeight, InteractiveElement as _,
    ParentElement as _, Pixels, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, div, prelude::FluentBuilder as _, px,
};
use gpui_kit::{
    base::Button,
    component::input::{InputEvent, InputState},
};

use super::{
    entry::Entry,
    parts::{self, card, pressable, row},
    style,
    view::{Field, Settings},
};
use crate::{
    config::{Change, Colors, ConfigError, Look, SavedTheme, ThemeFolder},
    date::Date,
    text,
    theme::Theme,
    ui::{material, tile::glyph},
};

/// テーマの札の、最小の幅。
const CARD: Pixels = px(190.);
const CARD_GAP: Pixels = px(12.);
/// 札の右下の、星を押せる所の一辺。
const STAR: Pixels = style::TOUCHABLE;
/// 札の中の、見本の高さ。
const SAMPLE: Pixels = px(58.);

/// お気に入りの星。線だけのものと、塗ったもの。
const STARS: [char; 2] = ['\u{E734}', '\u{E735}'];

/// テーマの札の順番。押そうとした札が動かないように、星を付けても、すぐには並べ替えない。
#[derive(Debug, Default, PartialEq, Eq)]
struct Order {
    /// テーマの `key`。お気に入り、取っておいたもの、初めから選べるものの順。
    keys: Vec<String>,
    /// 並べたときの、お気に入りの数。
    favored: usize,
    /// 並べたときに使っていたテーマ。
    used: Option<String>,
}

impl Order {
    /// `saved` は、取っておいたテーマの `key`。もうないものは、お気に入りにあっても入れない。
    fn new(saved: &[String], favorites: &[String], used: Option<String>) -> Self {
        let presets = Colors::ALL.iter().map(|colors| colors.key().to_owned());
        let all: Vec<_> = saved.iter().cloned().chain(presets).collect();
        let favorites = favorites.iter().filter(|key| all.contains(key));
        let mut keys: Vec<_> = favorites.cloned().collect();
        let favored = keys.len();
        for key in all {
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
        Self {
            keys,
            favored,
            used,
        }
    }

    /// テーマのファイルが増えたか減った。残っているものの順番は、変えない。
    fn follow(&mut self, saved: &[String]) {
        let is_preset = |key: &String| Colors::ALL.iter().any(|colors| colors.key() == key);
        let is_left = |key: &String| is_preset(key) || saved.contains(key);
        self.favored = self.keys[..self.favored]
            .iter()
            .filter(|key| is_left(key))
            .count();
        self.keys.retain(is_left);
        let new: Vec<_> = saved
            .iter()
            .filter(|key| !self.keys.contains(key))
            .cloned()
            .collect();
        self.keys.splice(self.favored..self.favored, new);
    }

    /// `old` の名前が `new` に変わった。
    fn rename(&mut self, old: &str, new: &str) {
        for key in self.keys.iter_mut().chain(&mut self.used) {
            if key == old {
                new.clone_into(key);
            }
        }
    }

    /// 畳んだときに出すもの。お気に入りの全部か、`columns` 枚の1段。
    ///
    /// 使っているテーマ `now` は、その中になければ、お気に入りでないものと入れ替えて、必ず出す。
    fn folded<'a>(&'a self, columns: usize, now: Option<&'a str>) -> Vec<&'a str> {
        let count = self.favored.max(columns).min(self.keys.len());
        let mut shown: Vec<_> = self.keys[..count].iter().map(String::as_str).collect();
        // 出ているほかのものを選んだときは、並べたときに使っていたものを残す。消すと、札が動く。
        let used = now
            .filter(|now| !shown.contains(now))
            .or(self.used.as_deref())
            .filter(|used| self.keys.iter().any(|key| key == used) && !shown.contains(used));
        if let Some(used) = used {
            if count > self.favored {
                shown.pop();
            }
            shown.push(used);
        }
        shown
    }
}

/// 1枚の札。
struct Card {
    key: String,
    name: SharedString,
    look: Look,
    /// 初めから選べるものなら `None`。
    file: Option<PathBuf>,
}

/// 取っておいたテーマと、名前を書く欄。
pub struct Themes {
    saved: Vec<SavedTheme>,
    broken: Vec<ConfigError>,
    /// お気に入りの、テーマの `key`。
    favorites: Vec<String>,
    order: Order,
    /// 全部の札を出しているか。
    is_open: bool,
    /// 新しく取っておくテーマの名前。
    name: Entity<InputState>,
    /// 使っているテーマの名前。書き換えると、名前が変わる。
    renamed: Entry<PathBuf>,
    /// 最後に選んだテーマのファイル。見た目が同じものが、ほかにもあるときに使う。
    picked: Option<PathBuf>,
    /// 「削除」を1回押したテーマ。もう1回で消す。
    removing: Option<PathBuf>,
    _subscription: Subscription,
}

impl Themes {
    pub fn new(window: &mut Window, cx: &mut Context<Settings>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder(text::themes::name_hint()));
        let subscription = cx.subscribe_in(&name, window, |settings, _, event, window, cx| {
            match event {
                InputEvent::PressEnter { .. } => {
                    // 前のものは戻せないので、うっかり置き換えない。
                    if settings.themes.has(&settings.themes.name.read(cx).value()) {
                        let problem = text::themes::overwrite_hint();
                        settings.report(Field::ThemeName, problem, cx);
                    } else {
                        settings.save_theme(window, cx);
                    }
                }
                // ボタンの文字が、「上書き」に変わることがある。
                InputEvent::Change => cx.notify(),
                _ => {}
            }
        });
        Self {
            saved: Vec::new(),
            broken: Vec::new(),
            favorites: Vec::new(),
            order: Order::default(),
            is_open: false,
            name,
            renamed: Entry::new("", window, cx),
            picked: None,
            removing: None,
            _subscription: subscription,
        }
    }

    /// 名前の欄にいれば、書きかけの文字を捨てる。
    pub fn restore(&mut self, window: &mut Window, cx: &mut Context<Settings>) {
        self.renamed.restore(window, cx);
    }

    /// 削除を確かめるのを、やめる。
    pub fn forget_removal(&mut self) {
        self.removing = None;
    }

    /// `name` のテーマが、もうあるか。
    fn has(&self, name: &str) -> bool {
        self.saved.iter().any(|theme| theme.name == name.trim())
    }
}

impl Settings {
    /// ページを開いた。テーマのフォルダーを読み直して、札を並べ直す。
    pub fn open_themes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.read_themes(window, cx);
        self.sort_themes();
    }

    fn sort_themes(&mut self) {
        let used = self.used_theme();
        let Themes {
            saved, favorites, ..
        } = &self.themes;
        let saved: Vec<_> = saved.iter().map(SavedTheme::key).collect();
        self.themes.order = Order::new(&saved, favorites, used);
    }

    /// 今の見た目と同じテーマの `key`。
    fn used_theme(&self) -> Option<String> {
        let look = self.config.look;
        let is_used = |colors: &&Colors| look.preset(**colors) == look;
        let preset = || Colors::ALL.iter().find(is_used);
        self.chosen_theme()
            .map(SavedTheme::key)
            .or_else(|| preset().map(|colors| colors.key().to_owned()))
    }

    /// 残りの札を、出すか畳む。押した人は、並びが変わるとわかっているので、並べ直す。
    fn fold_themes(&mut self, cx: &mut Context<Self>) {
        self.themes.is_open = !self.themes.is_open;
        self.sort_themes();
        cx.notify();
    }

    /// `key` のテーマを、お気に入りにするか、外す。
    fn star_theme(&mut self, key: &str, cx: &mut Context<Self>) {
        self.problem = None;
        match self.theme_folder().toggle_favorite(key) {
            Ok(favorites) => self.themes.favorites = favorites,
            Err(error) => self.report(Field::Theme, error.message().to_owned(), cx),
        }
        cx.notify();
    }

    /// テーマのフォルダーを読み直す。
    fn read_themes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (saved, broken) = self.theme_folder().list();
        for error in &broken {
            log::warn!("{error}");
        }
        match self.theme_folder().favorites() {
            Ok(favorites) => self.themes.favorites = favorites,
            Err(error) => log::warn!("{error}"),
        }
        let keys: Vec<_> = saved.iter().map(SavedTheme::key).collect();
        self.themes.order.follow(&keys);
        self.themes.saved = saved;
        self.themes.broken = broken;
        self.themes.removing = None;
        self.follow_theme(window, cx);
    }

    /// 名前の欄を、使っているテーマに合わせる。
    pub fn follow_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = self.chosen_theme();
        let chosen = chosen.map(|theme| (theme.path.clone(), theme.name.clone()));
        self.themes.renamed.follow(chosen, window, cx);
    }

    /// 書きかけの名前に、テーマの名前を変える。変えられなければ `false`。
    pub fn commit_theme_name(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((file, _, name)) = self.themes.renamed.written(window, cx) else {
            return true;
        };
        let mut saved = self.themes.saved.iter();
        let Some(theme) = saved.find(|theme| theme.path == file).cloned() else {
            return true;
        };
        let renamed = self.theme_folder().rename(&theme, &name);
        let is_renamed = renamed.is_ok();
        match renamed {
            Ok(path) => {
                self.problem = None;
                let new = path.file_name().unwrap_or_default().to_string_lossy();
                self.themes.order.rename(&theme.key(), &new);
                self.themes.picked = Some(path);
                self.read_themes(window, cx);
                self.themes.renamed.accept(window, cx);
            }
            Err(error) => {
                let reason = error.message().to_owned().into();
                self.themes.renamed.refuse(Some(reason), window, cx);
            }
        }
        cx.notify();
        is_renamed
    }

    fn theme_folder(&self) -> ThemeFolder {
        ThemeFolder::of(self.path())
    }

    /// 今の見た目にしている、取っておいたテーマ。
    fn chosen_theme(&self) -> Option<&SavedTheme> {
        let Themes { saved, picked, .. } = &self.themes;
        let gap = self.config.max_gap();
        SavedTheme::chosen(saved, &self.config.look, gap, picked.as_deref())
    }

    /// `theme` を選ぶ。`None` なら、初めから選べるもの。
    fn pick_theme(
        &mut self,
        theme: Option<PathBuf>,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.commit(window, cx) {
            return;
        }
        if self.change(Field::Theme, Change::Look(look), window, cx) {
            self.themes.picked = theme;
            self.follow_theme(window, cx);
        }
        cx.notify();
    }

    fn cards(&self) -> Vec<Card> {
        let look = self.config.look;
        let presets = Colors::ALL.iter().map(|&colors| Card {
            key: colors.key().to_owned(),
            name: colors.label().into(),
            look: look.preset(colors),
            file: None,
        });
        let saved = self.themes.saved.iter().map(|theme| Card {
            key: theme.key(),
            name: theme.name.clone().into(),
            look: theme.fitted(&look, self.config.max_gap()),
            file: Some(theme.path.clone()),
        });
        presets.chain(saved).collect()
    }

    /// 見出しと、テーマの札。取っておいたものを使っていれば、その設定も出す。幅は、全部で `width`。
    pub fn theme_cards(&self, width: Pixels, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let columns = ((width + CARD_GAP) / (CARD + CARD_GAP)).floor().max(1.);
        let side = ((width - CARD_GAP * (columns - 1.)) / columns).floor();
        let Themes {
            order,
            favorites,
            is_open,
            ..
        } = &self.themes;
        let used = self.used_theme();
        let folded = order.folded(columns as usize, used.as_deref());
        let has_more = folded.len() < order.keys.len();
        let shown = match is_open {
            true => order.keys.iter().map(String::as_str).collect(),
            false => folded,
        };
        let mut all = self.cards();
        let count = shown.len();
        let cards: Vec<_> = shown
            .into_iter()
            .filter_map(|key| {
                let index = all.iter().position(|card| card.key == key)?;
                Some(all.swap_remove(index))
            })
            .enumerate()
            .map(|(at, card)| {
                let Card {
                    key,
                    name,
                    look,
                    file,
                } = card;
                let is_favorite = favorites.contains(&key);
                let is_used = used.as_ref() == Some(&key);
                let star = star(format!("star-{key}"), &name, is_favorite, window, cx);
                let id = format!("theme-{key}");
                let card = theme_card(id, name, look, (at, is_used), side, window, cx);
                let card = card.on_click(cx.listener(move |settings, _, window, cx| {
                    settings.pick_theme(file.clone(), look, window, cx);
                }));
                let star = star.on_click(cx.listener(move |settings, _, _, cx| {
                    settings.star_theme(&key, cx);
                }));
                let star = div()
                    .absolute()
                    .right_0()
                    .bottom_0()
                    // 星を押したときに、下の札を選ばない。
                    .block_mouse_except_scroll()
                    .child(star);
                div().relative().child(card).child(star)
            })
            .collect();
        let fold = has_more.then(|| {
            let text = match is_open {
                true => text::themes::show_less().to_owned(),
                false => text::themes::show_all(order.keys.len()),
            };
            let face = parts::face("theme-fold", text.clone());

            let button = pressable("theme-fold", text::themes::theme(&text), face, window, cx);
            parts::unfold(
                button,
                *is_open,
                |settings, _, cx| settings.fold_themes(cx),
                cx,
            )
        });
        let head = div()
            .flex()
            .items_center()
            .justify_between()
            .min_h(style::TOUCHABLE)
            .mb(px(4.))
            .child(parts::heading(text::themes::title()).my(px(0.)))
            .children(fold);
        let reason = self.problem(Field::Theme);
        let chosen = self.chosen_theme();
        let chosen = chosen.map(|theme| card([self.chosen_row(theme, window, cx)]).mt(px(12.)));
        div()
            .child(head)
            .child(
                parts::one_of(div(), text::themes::title(), count)
                    .flex()
                    .flex_wrap()
                    .gap(CARD_GAP)
                    .children(cards),
            )
            .children(reason.map(|reason| parts::problem(reason).mt(px(6.))))
            .children(chosen)
    }

    /// 今の見た目を取っておく行と、もらったものを足す行。
    pub fn theme_rows(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let is_taken = self.themes.has(&self.themes.name.read(cx).value());
        let (label, title) = match is_taken {
            true => (text::themes::overwrite(), text::themes::overwrite_title()),
            false => (text::themes::save(), text::themes::save_title()),
        };
        let save = parts::face("theme-save", label);
        let save = pressable("theme-save", title, save, window, cx)
            .on_click(cx.listener(|settings, _, window, cx| settings.save_theme(window, cx)));
        let name =
            parts::text_field(&self.themes.name, text::themes::name(), window, cx).w(px(180.));
        let import = parts::face("theme-import", text::themes::import());
        let import = pressable(
            "theme-import",
            text::themes::import_title(),
            import,
            window,
            cx,
        )
        .on_click(cx.listener(|settings, _, window, cx| {
            settings.ask_file(Field::ThemeFile, Self::import_theme, window, cx);
        }));
        let broken = self.themes.broken.first();
        let broken = broken.map(|error| error.to_string().into());
        let unread = self.problem(Field::ThemeFile).or(broken);
        card([
            row(
                text::themes::save_current(),
                Some(text::themes::save_current_note().into()),
                self.problem(Field::ThemeName),
                buttons([name, div().child(save)]),
            ),
            row(text::themes::add(), None, unread, import),
        ])
    }

    /// 選んでいるテーマを、渡すか消す行。
    fn chosen_row(&self, theme: &SavedTheme, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let export = parts::face("theme-export", text::themes::export());
        let export = pressable(
            "theme-export",
            text::themes::export_title(),
            export,
            window,
            cx,
        )
        .on_click(cx.listener(|settings, _, window, cx| settings.export_theme(window, cx)));
        let is_sure = self.themes.removing.as_ref() == Some(&theme.path);
        let (label, title) = match is_sure {
            true => (
                text::themes::delete_confirm(),
                text::themes::delete_confirm_title(),
            ),
            false => (text::themes::delete(), text::themes::delete_title()),
        };
        let remove = parts::danger("theme-remove", label);
        let remove = pressable("theme-remove", title, remove, window, cx).on_click(cx.listener(
            |settings, event: &ClickEvent, window, cx| {
                // 続けて2回押しただけでは、確かめたことにならない。
                if event.click_count() == 1 {
                    settings.remove_theme(window, cx);
                }
            },
        ));
        let note = match is_sure {
            true => text::themes::delete_note(),
            false => text::themes::rename_note(),
        };
        let name = self
            .themes
            .renamed
            .draw(text::themes::used_name(), window, cx);
        row(
            text::themes::used(),
            Some(note.into()),
            self.themes
                .renamed
                .refusal(cx)
                .or_else(|| self.problem(Field::ChosenTheme)),
            buttons([name.w(px(180.)), div().child(export), div().child(remove)]),
        )
    }

    fn save_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.themes.name.read(cx).value();
        match self.theme_folder().save(&name, &self.config.look) {
            Ok(path) => {
                self.themes
                    .name
                    .update(cx, |name, cx| name.set_value("", window, cx));
                self.problem = None;
                self.themes.picked = Some(path);
                self.read_themes(window, cx);
                cx.notify();
            }
            Err(error) => self.report(Field::ThemeName, error.message().to_owned(), cx),
        }
    }

    fn import_theme(&mut self, file: String, window: &mut Window, cx: &mut Context<Self>) {
        match self.theme_folder().import(file.as_ref()) {
            Ok(theme) => {
                self.read_themes(window, cx);
                let look = theme.fitted(&self.config.look, self.config.max_gap());
                self.pick_theme(Some(theme.path), look, window, cx);
            }
            Err(error) => self.report(Field::ThemeFile, error.message().to_owned(), cx),
        }
    }

    fn export_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = self
            .commit(window, cx)
            .then(|| self.chosen_theme().cloned());
        let Some(theme) = chosen.flatten() else {
            return;
        };
        // 初めに開くフォルダーは、Windows に任せる。
        let asked = cx.prompt_for_new_path(Path::new(""), Some(&theme.file_name()));
        self.then(asked, window, cx, move |settings, picked, _, cx| {
            let written = match picked {
                Ok(Ok(Some(path))) => theme.export(&path).map_err(|e| e.message().to_owned()),
                // 選ばずに閉じた。
                Ok(Ok(None)) | Err(_) => Ok(()),
                Ok(Err(error)) => Err(text::themes::file_dialog_failed(format_args!(
                    "{:#}",
                    error
                ))),
            };
            if let Err(problem) = written {
                settings.report(Field::ChosenTheme, problem, cx);
            }
        });
    }

    /// 1回目は確かめるだけ。もう1回押すと消す。
    fn remove_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = self
            .commit(window, cx)
            .then(|| self.chosen_theme().cloned());
        let Some(theme) = chosen.flatten() else {
            return;
        };
        if self.themes.removing.as_ref() != Some(&theme.path) {
            self.themes.removing = Some(theme.path.clone());
            return cx.notify();
        }
        self.problem = None;
        if let Err(error) = self.theme_folder().remove(&theme) {
            self.report(Field::ChosenTheme, error.message().to_owned(), cx);
        }
        self.read_themes(window, cx);
        cx.notify();
    }
}

fn buttons(buttons: impl IntoIterator<Item = Div>) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(8.))
        .children(buttons)
}

/// 見本と名前の札。`at` は、何番目か。
fn theme_card(
    id: String,
    name: SharedString,
    look: Look,
    (at, is_chosen): (usize, bool),
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<Settings>,
) -> Button {
    let line = match is_chosen {
        true => style::ACCENT,
        false => style::LINE,
    };
    let face = div()
        .w(width)
        .p(px(4.))
        .rounded(px(10.))
        .border_2()
        .border_color(line)
        .child(sample(&Theme::shown(&look, cx)))
        .child(
            div()
                .pl(px(4.))
                // 星の下に、名前を敷かない。
                .pr(STAR)
                .pt(px(4.))
                .pb(px(2.))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .when(is_chosen, |name| name.font_weight(FontWeight::SEMIBOLD))
                .child(name.clone()),
        );
    parts::option(pressable(id, name, face, window, cx), at, is_chosen).h_auto()
}

/// 札の右下に重ねる、お気に入りの星。
fn star(
    id: String,
    name: &str,
    is_favorite: bool,
    window: &mut Window,
    cx: &mut Context<Settings>,
) -> Button {
    let [line, filled] = STARS;
    let (symbol, color) = match is_favorite {
        true => (filled, style::TEXT),
        false => (line, style::MUTED),
    };
    let face = div()
        .size(STAR)
        .flex()
        .items_end()
        .justify_end()
        .p(px(8.))
        .rounded(style::RADIUS)
        .text_color(color)
        .group_hover(SharedString::from(id.clone()), |face| {
            face.text_color(style::TEXT)
        })
        .child(glyph(symbol, px(14.)));
    pressable(id, text::themes::favorite(name), face, window, cx).aria_toggled(is_favorite.into())
}

/// 文字、棒、押した色が見える、小さなドック。
fn sample(theme: &Theme) -> Div {
    let tile = || {
        let tile = div().flex_1().h_full().rounded(theme.radius * 0.6);
        material::raised(material::tile(tile, theme), theme)
            .flex()
            .flex_col()
            .justify_center()
    };
    let bar = |share: f32| {
        div().h(px(5.)).rounded(px(3.)).bg(theme.track).child(
            div()
                .h_full()
                .w(gpui::relative(share))
                .rounded(px(3.))
                .bg(theme.accent),
        )
    };
    let button = |color| div().h(px(13.)).rounded(theme.inner_radius * 0.6).bg(color);
    let clock = tile()
        .items_center()
        .text_size(px(13.))
        .line_height(px(15.))
        .font_family(theme.face.name)
        .font_weight(theme.strong)
        .text_color(theme.text)
        .child("21:45")
        .child(
            div()
                .text_size(px(9.))
                .line_height(px(12.))
                .font_weight(FontWeight::NORMAL)
                .text_color(theme.muted)
                .child(Date::new(2026, 12, 20).short()),
        );
    div()
        .h(SAMPLE)
        .p(px(6.))
        .flex()
        .gap(px(4.))
        .rounded(px(6.))
        // 浮かせる影は、札の外に出さない。
        .overflow_hidden()
        .bg(theme.board())
        .child(clock)
        .child(
            tile()
                .px(px(6.))
                .gap(px(8.))
                .child(bar(0.35))
                .child(bar(0.7)),
        )
        .child(
            tile()
                .px(px(6.))
                .gap(px(4.))
                .child(material::raised(button(theme.button), theme))
                .child(button(theme.pressed)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(keys: &[&str]) -> Vec<String> {
        keys.iter().map(|&key| key.to_owned()).collect()
    }

    fn order(saved: &[&str], favorites: &[&str], used: Option<&str>) -> Order {
        Order::new(&keys(saved), &keys(favorites), used.map(Into::into))
    }

    #[test]
    fn favorites_come_first_and_then_the_saved_ones() {
        let order = order(
            &["a.toml", "b.toml"],
            &["night", "gone.toml", "b.toml"],
            None,
        );
        assert_eq!(order.keys[..4], ["night", "b.toml", "a.toml", "gray"]);
        assert_eq!(order.favored, 2);
        assert_eq!(order.keys.len(), Colors::ALL.len() + 2);
    }

    #[test]
    fn folded_themes_fill_one_line_or_show_every_favorite() {
        assert_eq!(
            order(&[], &[], Some("gray")).folded(4, Some("gray")),
            ["gray", "black", "navy", "forest"]
        );
        let many = ["night", "dawn", "slate", "clay", "sakura"];
        assert_eq!(order(&[], &many, None).folded(4, None), many);
    }

    #[test]
    fn theme_in_use_is_never_folded_away() {
        let mine = order(&[], &["night"], Some("sakura"));
        let shown = ["night", "gray", "black", "sakura"];
        assert_eq!(mine.folded(4, Some("sakura")), shown);
        // 出ているほかのものを選んでも、札は動かない。
        assert_eq!(mine.folded(4, Some("gray")), shown);
        // お気に入りは、押し出さない。
        let many = ["night", "dawn", "slate", "clay"];
        let full = order(&[], &many, None);
        assert_eq!(full.folded(4, Some("gray"))[..4], many);
        assert_eq!(full.folded(4, Some("gray"))[4], "gray");
    }

    #[test]
    fn cards_keep_their_places_when_a_theme_is_saved_renamed_or_removed() {
        let mut order = order(&["a.toml", "b.toml"], &["b.toml"], Some("b.toml"));
        order.rename("b.toml", "c.toml");
        order.follow(&keys(&["a.toml", "c.toml", "d.toml"]));
        assert_eq!(order.keys[..4], ["c.toml", "d.toml", "a.toml", "gray"]);
        assert_eq!(order.used.as_deref(), Some("c.toml"));
        order.follow(&keys(&["a.toml"]));
        assert_eq!((order.favored, &*order.keys[0]), (0, "a.toml"));
        assert_eq!(order.folded(4, None)[0], "a.toml", "消したものは出さない");
    }
}
