//! 選んだボタンの中身。名前、アイコン、押したとき。

use std::path::Path;

use gpui::{
    AppContext as _, Context, Div, ParentElement as _, PathPromptOptions, Pixels,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window, div,
    prelude::FluentBuilder as _, px,
};
use gpui_kit::component::select::{SelectEvent, SelectState};

use super::{
    board::Shown,
    chooser::Purpose,
    entry::{Entry, Owner},
    parts::{self, Choice, Choices, inner, opened, panel, pressable, row},
    style,
    view::{Field, Settings},
};
use crate::{
    config::{
        Action, Board, Button, Change, Fields, Icon, Key, KeyChord, Kind, PageChange, PageEdit,
        Pages, Setting, TileEdit, Widget,
    },
    platform::{apps, icon, launch},
    text,
    ui::icons::HasIcons as _,
    widgets::items::about,
};

/// 名前と、選ぶ欄の幅。
const FIELD: Pixels = px(200.);
/// 板に出す絵の大きさ。
const PICTURE: Pixels = px(24.);

/// ボタンを押したときにすることの種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Does {
    Nothing,
    Launch,
    Keys,
    Page,
    NextPage,
    Dashboard,
    Settings,
}

impl Does {
    const ALL: [(text::Label, Self); 7] = [
        (text::button::nothing, Self::Nothing),
        (text::button::launch, Self::Launch),
        (text::button::send_keys, Self::Keys),
        (text::button::next_page, Self::NextPage),
        (text::button::open_page, Self::Page),
        (text::button::toggle_dashboard, Self::Dashboard),
        (text::button::open_settings, Self::Settings),
    ];

    fn of(action: Option<&Action>) -> Self {
        match action {
            None => Self::Nothing,
            Some(Action::Launch { .. }) => Self::Launch,
            Some(Action::Keys(_)) => Self::Keys,
            Some(Action::Page(_)) => Self::Page,
            Some(Action::NextPage) => Self::NextPage,
            Some(Action::Dashboard) => Self::Dashboard,
            Some(Action::Settings) => Self::Settings,
        }
    }
}

/// キーボードにないことが多いキー。
const MEDIA_KEYS: [(text::Label, Key); 6] = [
    (text::button::play_pause, Key::PlayPause),
    (text::button::next_track, Key::NextTrack),
    (text::button::previous_track, Key::PreviousTrack),
    (text::button::volume_up, Key::VolumeUp),
    (text::button::volume_down, Key::VolumeDown),
    (text::button::mute, Key::Mute),
];

/// 付けたり外したりできる修飾キー。
type Modifier = (&'static str, fn(&mut KeyChord) -> &mut bool);

const MODIFIERS: [Modifier; 4] = [
    ("Ctrl", |chord| &mut chord.ctrl),
    ("Shift", |chord| &mut chord.shift),
    ("Alt", |chord| &mut chord.alt),
    ("Win", |chord| &mut chord.win),
];

/// 修飾キーのない、`key` だけの組み合わせ。
pub fn plain(key: Key) -> KeyChord {
    KeyChord {
        ctrl: false,
        shift: false,
        alt: false,
        win: false,
        key,
    }
}

/// 画面に出す、`chord` の書き方。
fn chord_text(chord: KeyChord) -> String {
    let text = chord.to_string().replace('+', " + ");
    match MEDIA_KEYS.iter().find(|(_, key)| *key == chord.key) {
        Some((label, key)) => text.replace(&plain(*key).to_string(), label()),
        None => text,
    }
}

/// 種類だけを選んで、中身がまだ決まっていない動作。決まるまで、設定には書かない。
struct Draft {
    owner: Owner,
    /// 選ぶ前の動作。設定の動作がこれと違うものになったら、下書きをやめる。
    action: Option<Action>,
    does: Does,
}

/// エクスプローラーに出る、開くものの名前。
struct Named {
    path: String,
    /// 読み終えるまでと、読めなかったときは `None`。
    name: Option<String>,
    _reading: Option<Task<()>>,
}

/// 「ボタン」の板の状態。
pub struct ButtonPanel {
    label: Entry,
    target: Entry,
    args: Entry,
    does: Choices<Does>,
    /// 開くページの名前。
    page: Choices<String>,
    draft: Option<Draft>,
    /// アイコンの選び方を出しているボタン。
    choosing_icon: Option<Owner>,
    named: Option<Named>,
    /// 開くものを選び直して、引数を消したボタンと、そのあとの動作。
    dropped_args: Option<(Owner, Action)>,
    _subscriptions: [Subscription; 2],
}

impl ButtonPanel {
    pub fn new(window: &mut Window, cx: &mut Context<Settings>) -> Self {
        let kinds = Does::ALL.map(|(label, value)| Choice {
            label: label().into(),
            value,
        });
        let does = cx.new(|cx| SelectState::new(kinds.to_vec(), None, window, cx));
        let page = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let subscriptions = [
            cx.subscribe_in(&does, window, |settings, _, event, window, cx| {
                let SelectEvent::Confirm(does) = event;
                if let Some(does) = *does {
                    settings.choose_action(does, window, cx);
                }
            }),
            cx.subscribe_in(&page, window, |settings, _, event, window, cx| {
                let SelectEvent::<Vec<Choice<String>>>::Confirm(page) = event;
                if let Some(page) = page {
                    settings.choose_page(page, window, cx);
                }
            }),
        ];
        Self {
            label: Entry::new("", window, cx),
            target: Entry::new(text::button::place_hint(), window, cx),
            args: Entry::new("", window, cx),
            does,
            page,
            draft: None,
            choosing_icon: None,
            named: None,
            dropped_args: None,
            _subscriptions: subscriptions,
        }
    }

    /// 画面に出す種類。下書きがあれば、それを出す。
    fn shown_does(&self, button: &Button) -> Does {
        let draft = self.draft.as_ref().map(|draft| draft.does);
        draft.unwrap_or(Does::of(button.action.as_ref()))
    }

    /// 今いる欄の、書きかけの文字を捨てる。
    pub fn restore(&mut self, window: &mut Window, cx: &mut Context<Settings>) {
        for entry in [&mut self.label, &mut self.target, &mut self.args] {
            entry.restore(window, cx);
        }
    }

    /// `label` が、`path` を選ぶか書いたときに、ボタンに付けた名前か。
    fn is_target_name(&self, path: &str, label: &str) -> bool {
        let named = self.named.as_ref().filter(|named| named.path == path);
        let read = named.and_then(|named| named.name.as_deref());
        read == Some(label)
            || target_name(path).as_deref() == Some(label)
            || folder_name(path) == label
    }

    /// 動作を変えたボタンに付ける、`name` と `icon`。利用者が付けたものは残す。
    fn dress(&self, button: &Button, name: &str, icon: &Icon) -> Fields {
        let target = match &button.action {
            Some(Action::Launch { path, .. }) => {
                Some(&*button.label).filter(|label| self.is_target_name(path, label))
            }
            _ => None,
        };
        dress(button, target, name, icon)
    }
}

/// 開くものの場所から決める、ボタンの名前。URL なら、サイトの名前。決められなければ `None`。
fn target_name(path: &str) -> Option<String> {
    if let Some((_, rest)) = path.split_once("://") {
        let host = rest.split(['/', '?', '#']).next()?;
        let host = host.rsplit('@').next()?;
        let host = host.split(':').next()?;
        let host = host.strip_prefix("www.").unwrap_or(host);
        return (!host.is_empty()).then(|| host.to_owned());
    }
    if !Path::new(path).is_absolute() {
        return None;
    }
    match path.ends_with(['\\', '/']) {
        true => Some(folder_name(path)),
        // フォルダーかどうかは、読まないとわからない。つながらない場所だと、画面が止まる。
        false => Some(Path::new(path).file_stem()?.to_str()?.to_owned()),
    }
}

/// 開くものにするファイルかフォルダーの、ボタンの名前。
///
/// つながらない場所を指していると時間がかかるので、バックグラウンドのスレッドから呼ぶ。
pub fn place_name(path: &str) -> String {
    match Path::new(path).is_dir() {
        true => folder_name(path),
        false => target_name(path).unwrap_or_else(|| path.to_owned()),
    }
}

/// フォルダーの名前。「.」のあとも、名前のうち。ドライブなら、場所そのもの。
fn folder_name(path: &str) -> String {
    let name = Path::new(path).file_name().and_then(|name| name.to_str());
    name.unwrap_or(path).to_owned()
}

/// `target` は、今開くものの名前。
fn dress(button: &Button, target: Option<&str>, name: &str, icon: &Icon) -> Fields {
    let (old_name, old_icon) = dress_of(button.action.as_ref()).unzip();
    let label = renamed(&button.label, target.or(old_name), name);
    let label = label.map(|label| ("label", Some(Setting::Text(label))));
    let is_given = button.icon.setting().is_none() || old_icon.as_ref() == Some(&button.icon);
    let icon = is_given.then(|| ("icon", icon.setting()));
    label.into_iter().chain(icon).collect()
}

/// 選ぶだけで決まる動作の、名前と絵。
fn dress_of(action: Option<&Action>) -> Option<(&'static str, Icon)> {
    match action? {
        Action::NextPage => Some((text::button::label_next(), Icon::Glyph('\u{E72A}'))),
        Action::Dashboard => Some((text::button::label_dashboard(), Icon::Glyph('\u{F246}'))),
        Action::Settings => Some((text::button::open_settings(), Icon::Glyph('\u{E713}'))),
        Action::Launch { .. } | Action::Keys(_) | Action::Page(_) => None,
    }
}

/// 動作を変えたときの、新しいボタンの名前。利用者が付けた名前なら、変えずに `None`。
///
/// `given` は、前に動作を決めたときに付けた名前。
fn renamed(label: &str, given: Option<&str>, name: &str) -> Option<String> {
    let is_given = label.is_empty() || label == about(Kind::Button).name || Some(label) == given;
    is_given.then(|| name.to_owned())
}

/// `index` 番目のページの、次のページ。なければ、前のページ。
fn neighbor(pages: &Pages, index: usize) -> Option<usize> {
    match index < pages.last() {
        true => Some(index + 1),
        false => index.checked_sub(1),
    }
}

/// 書き換え。
impl Settings {
    fn button_of(&self, owner: &Owner) -> Option<(usize, usize, &Button)> {
        let pages = self.config.pages_of(owner.board)?;
        let page = pages.iter().position(|page| page.id == owner.page)?;
        let tile = owner.tile?;
        match &pages.get(pages.id(page)).tiles.get(tile)?.widget {
            Widget::Button(button) => Some((page, tile, button)),
            _ => None,
        }
    }

    /// 選んでいるボタンの `fields` を書き換える。書けなければ、`field` の行に理由を出して `false`。
    fn edit_button(
        &mut self,
        field: Field,
        fields: Fields,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(tile) = self.shown().and_then(|shown| shown.tile) else {
            return false;
        };
        let edit = PageEdit::Tile(tile, TileEdit::Set(fields));
        self.edit(field, edit, window, cx)
    }

    /// 書けなければ、`field` の行に理由を出して `false`。
    fn set_action(
        &mut self,
        field: Field,
        action: Option<&Action>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(shown) = self.shown() else {
            return false;
        };
        let dress = shown.button().zip(dress_of(action));
        let dress =
            dress.map(|(button, (name, icon))| self.boards.button.dress(button, name, &icon));
        let action = action.map(|action| action.setting(&shown.pages));
        let mut fields = dress.unwrap_or_default();
        fields.push(("action", action));
        self.edit_button(field, fields, window, cx)
    }

    /// 書いたボタンの名前を、設定に書く。書けなければ、理由を出して `false`。
    pub fn commit_label(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((owner, old, written)) = self.boards.button.label.written(window, cx) else {
            return true;
        };
        let button = self.button_of(&owner);
        let Some((page, tile, _)) = button.filter(|(.., button)| button.label == old) else {
            return true;
        };
        let edit = TileEdit::set("label", Some(Setting::Text(written)));
        let change = Change::Page(PageChange {
            board: owner.board,
            page,
            edit: PageEdit::Tile(tile, edit),
        });
        let is_written = self.change(Field::Label, change, window, cx);
        if is_written {
            self.boards.button.label.accept(window, cx);
        } else {
            let reason = self.take_problem(Field::Label);
            self.boards.button.label.refuse(reason, window, cx);
        }
        is_written
    }

    /// 書いた「開くもの」と引数を、設定に書く。書けなければ、理由を出して `false`。
    pub fn commit_target(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let ButtonPanel { target, args, .. } = &self.boards.button;
        let (target, args) = (target.written(window, cx), args.written(window, cx));
        let written = target.as_ref().or(args.as_ref());
        let Some((owner, ..)) = written.cloned() else {
            return true;
        };
        let Some((page, tile, button)) = self.button_of(&owner) else {
            return true;
        };
        let now = match &button.action {
            Some(Action::Launch { path, args }) => Some((path.clone(), args.clone())),
            _ => None,
        };
        let (path, last_args) = match (&target, now) {
            (Some((.., path)), now) => {
                (path.clone(), now.map(|(_, args)| args).unwrap_or_default())
            }
            (None, Some(now)) => now,
            // 引数だけでは、まだ書けない。
            (None, None) => return true,
        };
        if path.is_empty() {
            let reason = text::button::place_missing().into();
            self.boards.button.target.refuse(Some(reason), window, cx);
            cx.notify();
            return false;
        }
        let (has_target, has_args) = (target.is_some(), args.is_some());
        let args = args.map_or(last_args, |(.., line)| launch::arguments(&line));
        let name = target_name(&path).filter(|_| has_target);
        let dress = name.map(|name| self.boards.button.dress(button, &name, &Icon::Target));
        let mut fields = dress.unwrap_or_default();
        let pages = self.config.pages_of(owner.board);
        let action = pages.map(|pages| Action::Launch { path, args }.setting(pages));
        fields.push(("action", action));
        let change = Change::Page(PageChange {
            board: owner.board,
            page,
            edit: PageEdit::Tile(tile, TileEdit::Set(fields)),
        });
        let is_written = self.change(Field::Target, change, window, cx);
        let reason = self.take_problem(Field::Target);
        let ButtonPanel { target, args, .. } = &mut self.boards.button;
        for (entry, is_changed) in [(target, has_target), (args, has_args)] {
            match is_written {
                // 前に断った文字は、残しておく。
                _ if !is_changed => {}
                true => entry.accept(window, cx),
                false => entry.refuse(reason.clone(), window, cx),
            }
        }
        is_written
    }

    /// 押したときにすることの種類を選ぶ。中身を決めないと書けない種類なら、下に行だけを出す。
    fn choose_action(&mut self, does: Does, window: &mut Window, cx: &mut Context<Self>) {
        let is_ready = self.commit(window, cx);
        // 断ったときに、欄を元に戻す。
        self.boards.button.draft = None;
        self.follow_choice(window, cx);
        let Some(shown) = self.shown().filter(|_| is_ready) else {
            return;
        };
        let Some(button) = shown.button() else { return };
        if does == Does::of(button.action.as_ref()) {
            return;
        }
        let action = match does {
            Does::Nothing => None,
            Does::Launch | Does::Keys => {
                self.problem = None;
                self.boards.button.draft = Some(Draft {
                    owner: shown.owner(),
                    action: button.action.clone(),
                    does,
                });
                return self.follow_choice(window, cx);
            }
            Does::Page => {
                let Some(page) = neighbor(&shown.pages, shown.index) else {
                    return self.report(Field::Action, text::board::no_other_page(), cx);
                };
                Some(Action::Page(shown.pages.id(page)))
            }
            Does::NextPage if shown.pages.last() == 0 => {
                return self.report(Field::Action, text::board::no_other_page(), cx);
            }
            Does::NextPage => Some(Action::NextPage),
            Does::Dashboard if self.config.pages_of(Board::Dashboard).is_none() => {
                return self.report(Field::Action, text::button::no_dashboard_page(), cx);
            }
            Does::Dashboard => Some(Action::Dashboard),
            Does::Settings => Some(Action::Settings),
        };
        self.set_action(Field::Action, action.as_ref(), window, cx);
    }

    fn choose_page(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(shown) = self.shown() else { return };
        if let Some(page) = shown.pages.iter().position(|page| page.id == name) {
            let action = Action::Page(shown.pages.id(page));
            self.set_action(Field::Action, Some(&action), window, cx);
        }
    }

    /// 選んだアプリ、ファイル、フォルダーを、開くものにする。引数は消す。
    pub fn set_target(
        &mut self,
        path: String,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(shown) = self.shown() else { return };
        let Some(button) = shown.button() else { return };
        let mut fields = self.boards.button.dress(button, name, &Icon::Target);
        let has_args =
            matches!(&button.action, Some(Action::Launch { args, .. }) if !args.is_empty());
        let action = Action::Launch {
            path,
            args: Vec::new(),
        };
        let dropped = has_args.then(|| (shown.owner(), action.clone()));
        fields.push(("action", Some(action.setting(&shown.pages))));
        if self.edit_button(Field::Target, fields, window, cx) {
            let ButtonPanel { target, args, .. } = &mut self.boards.button;
            target.accept(window, cx);
            args.accept(window, cx);
            self.boards.button.dropped_args = dropped;
        }
    }

    fn set_target_file(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let name = target_name(&path).unwrap_or_else(|| path.clone());
        self.set_target(path, &name, window, cx);
    }

    fn set_target_folder(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let name = folder_name(&path);
        self.set_target(path, &name, window, cx);
    }

    /// `chords` を、順に送るキーにする。書けなければ、理由を出して `false`。
    pub fn set_keys(
        &mut self,
        chords: Vec<KeyChord>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.set_action(Field::Keys, Some(&Action::Keys(chords)), window, cx)
    }

    pub fn set_icon(&mut self, icon: &Icon, window: &mut Window, cx: &mut Context<Self>) {
        self.edit_button(Field::Icon, vec![("icon", icon.setting())], window, cx);
    }

    /// 画像として読めるかを確かめてから、アイコンにする。
    fn set_icon_file(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let reading = cx.background_spawn(async move {
            let is_readable = icon::is_readable_image(&path);
            (path, is_readable)
        });
        self.then(reading, window, cx, |settings, read, window, cx| {
            let (path, is_readable) = read;
            match is_readable {
                true => settings.set_icon(&Icon::File(path.into()), window, cx),
                false => settings.report(Field::Icon, text::button::not_icon(), cx),
            }
        });
    }

    /// Windows の画面でファイルを選ばせて、`set` に渡す。書けない理由は、`field` の行に出す。
    pub fn ask_file(
        &mut self,
        field: Field,
        set: fn(&mut Self, String, &mut Window, &mut Context<Self>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ask_place(field, false, set, window, cx);
    }

    /// `ask_file` と同じように、フォルダーを選ばせる。
    pub fn ask_folder(
        &mut self,
        field: Field,
        set: fn(&mut Self, String, &mut Window, &mut Context<Self>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ask_place(field, true, set, window, cx);
    }

    fn ask_place(
        &mut self,
        field: Field,
        is_folder: bool,
        set: fn(&mut Self, String, &mut Window, &mut Context<Self>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.commit(window, cx) {
            return;
        }
        let asked = cx.prompt_for_paths(PathPromptOptions {
            files: !is_folder,
            directories: is_folder,
            multiple: false,
            prompt: None,
        });
        self.then(asked, window, cx, move |settings, picked, window, cx| {
            let path = match picked {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                // 選ばずに閉じた。
                Ok(Ok(None)) | Err(_) => None,
                Ok(Err(error)) => {
                    let problem = text::button::file_dialog_failed(format_args!("{:#}", error));
                    return settings.report(field, problem, cx);
                }
            };
            let Some(path) = path else { return };
            match path.into_os_string().into_string() {
                Ok(path) => set(settings, path, window, cx),
                Err(_) => settings.report(field, text::button::label_unusable(), cx),
            }
        });
    }

    /// `task` が終わったら `act` を呼ぶ。それまでに、ほかのものを選んでいれば、何もしない。
    pub fn then<T: 'static>(
        &self,
        task: impl Future<Output = T> + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
        act: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let owner = self.shown().map(|shown| shown.owner());
        cx.spawn_in(window, async move |settings, cx| {
            let done = task.await;
            // 失敗するのは、画面を閉じたときだけ。
            let _ = settings.update_in(cx, |settings, window, cx| {
                if settings.shown().map(|shown| shown.owner()) == owner {
                    act(settings, done, window, cx);
                }
            });
        })
        .detach();
    }
}

/// 板の部品を、選んだボタンに合わせる。
impl Settings {
    pub fn follow_button(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let shown = self.shown();
        let selected = shown
            .as_ref()
            .and_then(|shown| Some((shown, shown.button()?)));
        let state = &mut self.boards.button;
        let Some((shown, button)) = selected else {
            state.draft = None;
            state.choosing_icon = None;
            state.dropped_args = None;
            for entry in [&mut state.label, &mut state.target, &mut state.args] {
                entry.follow(None, window, cx);
            }
            return;
        };
        let owner = shown.owner();
        state
            .draft
            .take_if(|draft| draft.owner != owner || draft.action != button.action);
        state.choosing_icon.take_if(|choosing| *choosing != owner);
        state.dropped_args.take_if(|(dropped, action)| {
            *dropped != owner || button.action.as_ref() != Some(action)
        });
        let (path, args) = match &button.action {
            Some(Action::Launch { path, args }) => (path.clone(), launch::command_line(args)),
            _ => Default::default(),
        };
        for (entry, text) in [
            (&mut state.label, button.label.clone()),
            (&mut state.target, path.clone()),
            (&mut state.args, args),
        ] {
            entry.follow(Some((owner.clone(), text)), window, cx);
        }
        let does = state.shown_does(button);
        state.does.update(cx, |select, cx| {
            select.set_selected_value(&does, window, cx)
        });

        let opened = match button.action {
            Some(Action::Page(page)) => Some(page.index()),
            _ => None,
        };
        let pages = shown.pages.iter().map(|page| &page.id).enumerate();
        let pages: Vec<_> = pages
            .filter(|&(index, _)| index != shown.index || opened == Some(index))
            .collect();
        let name = pages.iter().find(|(index, _)| opened == Some(*index));
        let name = name.map_or(String::new(), |(_, name)| String::clone(name));
        let choices = pages.into_iter().map(|(_, name)| Choice {
            label: name.clone(),
            value: name.clone(),
        });
        let choices = choices.collect();
        state.page.update(cx, |select, cx| {
            select.set_items(choices, window, cx);
            select.set_selected_value(&name, window, cx);
        });
        self.name_target(path, cx);
    }

    /// 開くものの名前を、バックグラウンドで読む。URL のように、名前のないものは読まない。
    fn name_target(&mut self, path: String, cx: &mut Context<Self>) {
        let named = &mut self.boards.button.named;
        if named.as_ref().is_some_and(|named| named.path == path) {
            return;
        }
        let has_name = path.starts_with("shell:") || Path::new(&path).is_absolute();
        let reading = has_name.then(|| {
            let reading = cx.background_spawn({
                let path = path.clone();
                async move { apps::name(&path).ok() }
            });
            cx.spawn(async move |settings, cx| {
                let name = reading.await;
                // 失敗するのは、画面を閉じたときだけ。
                let _ = settings.update(cx, |settings, cx| {
                    if let Some(named) = &mut settings.boards.button.named {
                        named.name = name;
                        cx.notify();
                    }
                });
            })
        });
        *named = Some(Named {
            path,
            name: None,
            _reading: reading,
        });
    }
}

/// 描画。
impl Settings {
    pub fn button_panel(
        &mut self,
        button: &Button,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let does = self.boards.button.shown_does(button);
        let label = self
            .boards
            .button
            .label
            .draw(text::button::name(), window, cx);
        let mut rows = vec![row(
            text::button::name_short(),
            None,
            self.boards.button.label.refusal(cx),
            label.w(FIELD),
        )];
        let icon = self.icon_row(button, window, cx);
        rows.push(match self.boards.button.choosing_icon {
            Some(_) => opened(inner(icon), [self.icon_choices(button, does, window, cx)]),
            None => icon,
        });
        let select = parts::select(&self.boards.button.does, text::button::action(), window, cx);
        let action = row(
            text::button::action(),
            None,
            self.problem(Field::Action),
            select.w(FIELD),
        );
        let rest = match does {
            Does::Nothing | Does::NextPage | Does::Dashboard | Does::Settings => Vec::new(),
            Does::Launch => self.launch_rows(button, window, cx),
            Does::Keys => self.key_rows(button, window, cx),
            Does::Page => {
                let select =
                    parts::select(&self.boards.button.page, text::button::page(), window, cx);
                vec![row(text::button::page(), None, None, select.w(FIELD))]
            }
        };
        rows.push(match rest.is_empty() {
            true => action,
            false => opened(inner(action), rest),
        });
        panel(about(Kind::Button).name, rows)
    }

    /// 今の絵と、選び方を出すボタン。
    fn icon_row(&mut self, button: &Button, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let scale = window.scale_factor();
        let picture = self.icons().picture(button, PICTURE, scale, cx);
        let is_open = self.boards.button.choosing_icon.is_some();

        let button = pressable(
            "icon",
            text::button::choose_icon(),
            parts::face("icon", text::button::choose()),
            window,
            cx,
        );
        let choose = parts::unfold(
            button,
            is_open,
            |settings, _, cx| {
                let owner = settings.shown().map(|shown| shown.owner());
                let choosing = &mut settings.boards.button.choosing_icon;
                *choosing = owner.filter(|_| choosing.is_none());
                cx.notify();
            },
            cx,
        );
        let control = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.))
            .children(picture)
            .child(choose);
        row(
            text::button::icon(),
            None,
            self.problem(Field::Icon),
            control,
        )
    }

    fn icon_choices(
        &self,
        button: &Button,
        does: Does,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut choice = |id: &'static str, label: &'static str, at, is_chosen| {
            let face = parts::face(id, label).when(is_chosen, |face| parts::chosen(id, face));
            let button = pressable(id, label, face, window, cx);
            parts::option(button, at, is_chosen)
        };
        let none = match does {
            Does::Launch => text::button::app_icon(),
            _ => text::button::no_icon(),
        };
        let icon = &button.icon;
        let none = choice("icon-none", none, 0, icon.setting().is_none());
        let symbol = choice(
            "icon-symbol",
            text::button::icon_list(),
            1,
            matches!(icon, Icon::Glyph(_)),
        );
        let file = choice(
            "icon-file",
            text::button::picture_file(),
            2,
            matches!(icon, Icon::File(_)),
        );
        let choices = parts::one_of(chips(), text::button::icon(), 3)
            .child(none.on_click(cx.listener(|settings, _, window, cx| {
                settings.set_icon(&Icon::None, window, cx);
            })))
            .child(symbol.on_click(cx.listener(|settings, _, window, cx| {
                settings.open_chooser(Purpose::Icon, window, cx);
            })))
            .child(file.on_click(cx.listener(|settings, _, window, cx| {
                settings.ask_file(Field::Icon, Self::set_icon_file, window, cx);
            })));
        div().child(choices)
    }

    fn launch_rows(
        &self,
        button: &Button,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let ButtonPanel {
            target,
            args,
            named,
            dropped_args,
            ..
        } = &self.boards.button;
        let name = match &button.action {
            Some(Action::Launch { path, .. }) => {
                let named = named.as_ref().filter(|named| named.path == *path);
                let name = named.and_then(|named| named.name.clone());
                Some(name.unwrap_or_else(|| path.clone()))
            }
            _ => None,
        };
        let unsaved = name.is_none().then(|| text::button::unsaved().into());
        let args_note = match dropped_args {
            Some(_) => text::button::arguments_cleared(),
            None => text::button::arguments_hint(),
        };
        let mut pick = |id: &'static str, label: &'static str| {
            let name = text::button::target_choice(label);
            pressable(id, name, parts::face(id, label), window, cx)
        };
        let app = pick("pick-app", text::button::app());
        let file = pick("pick-file", text::button::file());
        let folder = pick("pick-folder", text::button::folder());
        let picks = div()
            .flex()
            .flex_none()
            .gap(px(8.))
            .child(app.on_click(cx.listener(|settings, _, window, cx| {
                settings.open_chooser(Purpose::Target, window, cx);
            })))
            .child(file.on_click(cx.listener(|settings, _, window, cx| {
                settings.ask_file(Field::Target, Self::set_target_file, window, cx);
            })))
            .child(folder.on_click(cx.listener(|settings, _, window, cx| {
                settings.ask_folder(Field::Target, Self::set_target_folder, window, cx);
            })));
        let target_refusal = target.refusal(cx);
        // 一緒に書いて断られたときは、同じ理由を2つ出さない。
        let args_refusal = args.refusal(cx).filter(|_| target_refusal.is_none());
        let target = target.draw(text::button::place(), window, cx).w_full();
        let args = args.draw(text::button::arguments(), window, cx).w(FIELD);
        vec![
            row(
                text::button::target(),
                name.map(Into::into),
                target_refusal
                    .or_else(|| self.problem(Field::Target))
                    .or(unsaved),
                picks,
            ),
            div().px(style::INSET).child(target),
            row(
                text::button::arguments(),
                Some(args_note.into()),
                args_refusal,
                args,
            ),
        ]
    }

    fn key_rows(&self, button: &Button, window: &mut Window, cx: &mut Context<Self>) -> Vec<Div> {
        let typed = self.typed();
        let is_recording = typed.is_some();
        let chords = typed.unwrap_or(match &button.action {
            Some(Action::Keys(chords)) => chords,
            _ => &[],
        });
        let note = match chords {
            _ if is_recording => Some(text::button::keys_hint().to_owned()),
            [] => None,
            [chord] => Some(chord_text(*chord)),
            chords => Some(text::button::keys_count(chords.len())),
        };
        let unsaved = note.is_none().then(|| text::button::unsaved().into());
        // 押し始めたのと同じ部品でないと、押したことにならない。ID を変えて、終えたあとに始め直すのを防ぐ。
        let record = match is_recording {
            true => {
                let face = parts::chosen("finish", parts::face("finish", text::button::finish()));
                pressable("finish", text::button::finish_title(), face, window, cx).on_click(
                    cx.listener(|settings, _, window, cx| {
                        settings.finish_recording(window, cx);
                    }),
                )
            }
            false => self.record_button(Field::Keys, text::button::record(), window, cx),
        };
        let caps = chords.iter().map(|&chord| {
            div()
                .px(px(8.))
                .rounded(px(5.))
                .border_1()
                .border_color(style::FIELD_HOVER)
                .child(chord_text(chord))
        });
        let caps = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .py(px(4.))
            .children(caps);

        // 切り替えるのは、最後のキーの修飾キー。
        let last = chords.last().filter(|_| !is_recording).copied();
        let modifiers: Vec<_> = MODIFIERS
            .into_iter()
            .map(|(name, held)| {
                let is_held = last.is_some_and(|mut chord| *held(&mut chord));
                let face = parts::face(name, name)
                    .when(is_held, |face| parts::chosen(name, face))
                    .when(last.is_none(), |face| face.opacity(style::DISABLED));
                let mut chords = chords.to_vec();
                if let Some(last) = chords.last_mut() {
                    let held = held(last);
                    *held = !*held;
                }
                pressable(name, text::button::held_key(name), face, window, cx)
                    .aria_toggled(is_held.into())
                    .disabled(last.is_none())
                    .on_click(cx.listener(move |settings, _, window, cx| {
                        settings.set_keys(chords.clone(), window, cx);
                    }))
            })
            .collect();
        let media: Vec<_> = MEDIA_KEYS
            .into_iter()
            .enumerate()
            .map(|(at, (label, key))| {
                let label = label();
                let is_chosen = !is_recording && chords == [plain(key)];
                let face = parts::face(label, label)
                    .when(is_chosen, |face| parts::chosen(label, face))
                    .when(is_recording, |face| face.opacity(style::DISABLED));
                let button = pressable(label, label, face, window, cx);
                parts::option(button, at, is_chosen)
                    .disabled(is_recording)
                    .on_click(cx.listener(move |settings, _, window, cx| {
                        settings.set_keys(vec![plain(key)], window, cx);
                    }))
            })
            .collect();
        let mut rows = vec![row(
            text::button::keys(),
            note.map(Into::into),
            self.problem(Field::Keys).or(unsaved),
            record,
        )];
        if is_recording || chords.len() > 1 {
            rows.push(div().flex().items_center().px(style::INSET).child(caps));
        }
        rows.extend([
            row(
                text::button::held_keys(),
                (chords.len() > 1).then(|| text::button::held_keys_hint().into()),
                None,
                div().flex().flex_none().gap(px(4.)).children(modifiers),
            ),
            div().child(
                parts::one_of(chips(), text::button::keys(), media.len())
                    .py(px(4.))
                    .children(media),
            ),
        ]);
        rows
    }
}

/// 折り返して並べる、押して選ぶもの。
fn chips() -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_end()
        .gap_x(px(6.))
        .px(style::INSET)
}

impl Shown {
    /// 選んでいるタイルが、ボタンなら。
    fn button(&self) -> Option<&Button> {
        match &self.page().tiles.get(self.tile?)?.widget {
            Widget::Button(button) => Some(button),
            _ => None,
        }
    }

    pub fn owner(&self) -> Owner {
        Owner {
            board: self.board,
            page: self.page().id.clone(),
            tile: self.tile,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config;

    #[test]
    fn only_a_name_the_user_did_not_write_is_replaced() {
        let renamed = |label, given| renamed(label, given, "新しいアプリ");
        for (label, given) in [
            ("", None),
            ("ボタン", None),
            ("前のアプリ", Some("前のアプリ")),
        ] {
            assert_eq!(renamed(label, given).as_deref(), Some("新しいアプリ"));
        }
        assert_eq!(renamed("自分の名前", Some("前のアプリ")), None);
        assert_eq!(renamed("前のアプリ", None), None, "名前を読めなかった");
    }

    #[test]
    fn button_is_dressed_only_where_the_user_did_not() {
        let dressed = |label: &str, icon, action| {
            let button = Button {
                label: label.into(),
                icon,
                action,
            };
            let (name, gear) = dress_of(Some(&Action::Settings)).unwrap();
            let fields = dress(&button, None, name, &gear);
            let keys: Vec<_> = fields.into_iter().map(|(key, _)| key).collect();
            keys
        };
        let own = || Icon::Glyph('\u{E714}');
        assert_eq!(dressed("ボタン", Icon::None, None), ["label", "icon"]);
        assert_eq!(dressed("自分の名前", Icon::None, None), ["icon"]);
        assert_eq!(dressed("ボタン", own(), None), ["label"]);
        let (name, icon) = dress_of(Some(&Action::Dashboard)).unwrap();
        let dashboard = dressed(name, icon, Some(Action::Dashboard));
        assert_eq!(dashboard, ["label", "icon"], "前の動作で付いたもの");
    }

    #[test]
    fn target_gives_its_last_name_or_its_site() {
        for (path, name) in [
            (r"C:\Apps\メモ.exe", Some("メモ")),
            (r"C:\仕事", Some("仕事")),
            (r"C:\仕事\v1.2\", Some("v1.2")),
            (r"\\server\share\資料", Some("資料")),
            (r"C:\", Some(r"C:\")),
            ("https://www.youtube.com/watch?v=1", Some("youtube.com")),
            ("https://example.com", Some("example.com")),
            ("http://a:b@localhost:8080?x=1", Some("localhost")),
            ("https://", None),
            ("file:///C:/a.txt", None),
            ("ms-settings:sound", None),
            (r"shell:AppsFolder\Example!App", None),
            ("メモ.exe", None),
        ] {
            assert_eq!(target_name(path).as_deref(), name, "{path}");
        }
        assert_eq!(folder_name(r"C:\仕事\v1.2"), "v1.2");
        assert_eq!(folder_name(r"D:\"), r"D:\");
    }

    #[test]
    fn next_page_is_opened_first() {
        let pages = |count| {
            let pages = (0..count).map(|page| format!("[[pages]]\nid = \"{page}\"\n"));
            let text = format!("version = 1\n{}", pages.collect::<String>());
            config::parse(&text, Path::new("")).unwrap().pages
        };
        assert_eq!(neighbor(&pages(3), 0), Some(1));
        assert_eq!(neighbor(&pages(3), 2), Some(1));
        assert_eq!(neighbor(&pages(1), 0), None);
    }

    #[test]
    fn chords_are_shown_with_the_names_of_the_media_keys() {
        let text = |chord: &str| chord_text(chord.parse().unwrap());
        assert_eq!(text("win+shift+s"), "Shift + Win + S");
        assert_eq!(text("PlayPause"), "再生と一時停止");
        assert_eq!(text("Ctrl+Mute"), "Ctrl + 消音");
        assert_eq!(chord_text(plain(Key::Esc)), "Esc");
    }
}
