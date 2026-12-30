//! 「見た目」のページの、フォントを選ぶ欄。

use gpui::{
    App, AppContext as _, Bounds, Context, Div, Entity, FontId, IntoElement, ParentElement as _,
    Pixels, SharedString, Styled as _, Subscription, Task, TextSystem, Window, div, font, px,
};
use gpui_kit::component::select::{SearchableVec, SelectEvent, SelectItem, SelectState};

use super::{
    parts,
    style::{self, TOUCHABLE},
    view::{Field, Settings},
};
use crate::{
    config::{Change, FontName},
    face, text,
};

/// 一覧の1行。名前と、その書体で書いた見本。
#[derive(Clone)]
pub struct Choice {
    name: SharedString,
    /// `None` なら、ふつうの書体。
    value: Option<FontName>,
}

impl Choice {
    fn usual() -> Self {
        Self {
            name: text::fonts::usual(face::usual()).into(),
            value: None,
        }
    }

    fn of(name: FontName) -> Self {
        Self {
            name: name.0.into(),
            value: Some(name),
        }
    }
}

impl SelectItem for Choice {
    type Value = Option<FontName>;

    fn title(&self) -> SharedString {
        self.name.clone()
    }

    fn render(&self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let family = self.value.map_or_else(face::usual, |name| name.0);
        div()
            .h(TOUCHABLE - px(8.))
            .flex()
            .items_center()
            .gap(px(12.))
            .text_size(style::TEXT_SIZE)
            .child(div().min_w_0().truncate().child(self.title()))
            .child(
                div()
                    .flex_none()
                    .font_family(family)
                    .text_color(style::MUTED)
                    .child(text::fonts::sample()),
            )
    }

    fn value(&self) -> &Self::Value {
        &self.value
    }
}

pub struct Fonts {
    state: Entity<SelectState<SearchableVec<Choice>>>,
    /// この PC に入っている、選べるもの。調べ終わるまでは空。
    found: Vec<FontName>,
    /// 選んでいるものが、この PC に入っていない。
    is_missing: bool,
    _finding: Option<Task<()>>,
    _subscription: Subscription,
}

impl Fonts {
    pub fn new(window: &mut Window, cx: &mut Context<Settings>) -> Self {
        let items = SearchableVec::new(vec![Choice::usual()]);
        let state = cx.new(|cx| SelectState::new(items, None, window, cx).searchable(true));
        let subscription = cx.subscribe_in(&state, window, |settings, _, event, window, cx| {
            let SelectEvent::Confirm(chosen) = event;
            if let Some(font) = *chosen {
                settings.change(Field::Font, Change::Font(font), window, cx);
            }
        });
        Self {
            state,
            found: Vec::new(),
            is_missing: false,
            _finding: None,
            _subscription: subscription,
        }
    }
}

impl Settings {
    /// 入っているフォントを調べる。多いと時間がかかるので、画面を待たせない。
    pub fn find_fonts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.fonts._finding.is_some() {
            return;
        }
        let system = cx.text_system().clone();
        let finding = cx.background_spawn(async move { usable(&system) });
        self.fonts._finding = Some(cx.spawn_in(window, async move |settings, cx| {
            let found = finding.await;
            // 失敗するのは、画面を閉じたときだけ。
            let _ = settings.update_in(cx, |settings, window, cx| {
                settings.fonts.found = found;
                settings.follow_font(window, cx);
                cx.notify();
            });
        }));
    }

    /// 欄を、設定に合わせる。
    pub fn follow_font(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = self.config.look.font.filter(|font| font.0 != face::usual());
        let found = &self.fonts.found;
        // 一覧にないものも、今の値としては出す。入っていないものと、英語の名前で書いたもの。
        let unlisted = chosen.filter(|font| !found.contains(font));
        let is_missing =
            |font: FontName| !found.is_empty() && !is_installed(font, found, cx.text_system());
        self.fonts.is_missing = unlisted.is_some_and(is_missing);
        let found = self.fonts.found.iter().copied();
        let choices = unlisted.into_iter().chain(found).map(Choice::of);
        let choices: Vec<_> = [Choice::usual()].into_iter().chain(choices).collect();
        self.fonts.state.update(cx, |state, cx| {
            state.set_items(SearchableVec::new(choices), window, cx);
            state.set_selected_value(&chosen, window, cx);
        });
    }

    pub fn font_row(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let note = text::fonts::missing();
        let note = self.fonts.is_missing.then_some(note);
        let choices =
            parts::select(&self.fonts.state, text::fonts::title(), window, cx).w(px(280.));
        parts::row(
            text::fonts::title(),
            note.map(Into::into),
            self.problem(Field::Font),
            choices,
        )
    }
}

/// 数字と英字のある書体。今の言語の文字があるものを、前に並べる。
///
/// 絵文字や記号だけの書体を選ぶと、何も読めなくなる。
fn usable(system: &TextSystem) -> Vec<FontName> {
    let names = system.all_font_names();
    let mut found: Vec<_> = names
        .iter()
        .filter(|name| *name != face::usual())
        .filter_map(|name| {
            let name = FontName::new(name)?;
            let id = system.resolve_font(&font(name.0));
            is_readable(system, id).then(|| (!has(system, id, text::fonts::sample_short()), name))
        })
        .collect();
    found.sort_by_key(|&(is_foreign, name)| (is_foreign, name.0.to_lowercase()));
    found.into_iter().map(|(_, name)| name).collect()
}

/// `name` の書体が、この PC にあるか。
///
/// 日本語の書体は、英語の名前（`Meiryo` など）でも見つかるのに、一覧には日本語の名前だけが載る。
fn is_installed(name: FontName, found: &[FontName], system: &TextSystem) -> bool {
    // ないものには、どれも同じ、代わりの書体が返る。代わりの書体そのものは、一覧で見分ける。
    let of = |name| system.resolve_font(&font(name));
    let is_listed = |held: &FontName| held.0.eq_ignore_ascii_case(name.0);
    of(name.0) != of(text::fonts::other()) || found.iter().any(is_listed)
}

/// 数字と英字が、その字の形で出るか。
fn is_readable(system: &TextSystem, font: FontId) -> bool {
    // 記号だけの書体は、英字の番号にも記号を割り当てている。
    // そのとき、U+F000 から始まる記号用の番号でも、同じ形が返る。
    let is_symbol = shape(system, font, 'A') == shape(system, font, '\u{F041}');
    has(system, font, "09Aa") && !is_symbol
}

/// `letters` の字が、すべてその書体にあるか。
///
/// GPUI は、書体にない字にも「字がない」印の形を返す。どの書体にもない字の形と見比べて、見分ける。
fn has(system: &TextSystem, font: FontId, letters: &str) -> bool {
    let missing = shape(system, font, '\u{10FFFF}');
    let mut shapes = letters.chars().map(|letter| shape(system, font, letter));
    shapes.all(|shape| shape.is_some() && shape != missing)
}

fn shape(system: &TextSystem, font: FontId, letter: char) -> Option<Bounds<Pixels>> {
    system.typographic_bounds(font, px(100.), letter).ok()
}
