//! 設定画面の部品。動きとキーボードの操作は `gpui-kit` に任せ、見た目をここで決める。

use std::{cell::Cell, ops::RangeInclusive, rc::Rc, time::Duration};

use gpui::{
    AccessibleAction, Animation, AnimationElement, AnimationExt as _, App, AppContext as _, Bounds,
    Context, Div, ElementId, Entity, FocusHandle, Focusable as _, FontWeight, Hsla,
    InteractiveElement as _, IntoElement, KeyUpEvent, Keystroke, ParentElement, Pixels,
    PlatformInput, Point, Rgba, Role, SharedString, Stateful, StatefulInteractiveElement, Styled,
    Subscription, Text, Window, accesskit::Live, canvas, div, ease_out_quint, hsla,
    linear_color_stop, linear_gradient, point, prelude::FluentBuilder as _, px, relative, size,
};
use gpui_kit::{
    base::{
        Button, Slider, SliderIndicator, SliderThumb, SliderTrack, Switch, SwitchThumb,
        SwitchTrack, spring,
    },
    component::{
        ActiveTheme as _, ThemeStyled as _,
        input::{Input, InputState},
        select::{Select, SelectDelegate, SelectItem, SelectState},
        slider::{SliderEvent, SliderState},
    },
};

use super::{
    style::{self, TOUCHABLE},
    view::Settings,
};
use crate::{text, ui::tile::glyph};

/// ごみ箱の絵。
pub const TRASH: char = '\u{E74D}';

/// 高さ 34 px の部品を、`TOUCHABLE` まで広げる分。中に、一回り小さいものを入れるときの縁も、同じにする。
const REACH: Pixels = px(3.);

/// 出てきたものが、落ち着くまでの時間。
const ENTER: Duration = Duration::from_millis(180);
/// 下から少し上がって出てくるときの、始まりのずれ。
pub const RISE: Point<Pixels> = Point::new(px(0.), px(8.));

/// 2枚の板を横に並べる、最小の幅。
const PAIR: Pixels = px(660.);
/// `panel` の行の高さ。
pub const PANEL_ROW: Pixels = px(44.);

/// 画面全体。中の文字の決まりも、ここで決める。
pub fn screen() -> Div {
    div()
        .size_full()
        .bg(style::BACKGROUND)
        .text_color(style::TEXT)
        .font_family(style::font())
        .text_size(style::TEXT_SIZE)
        .line_height(relative(1.35))
}

/// ページの見出し。
pub fn title(text: &'static str) -> Stateful<Div> {
    headline(text, 1)
        .mb(px(12.))
        .text_size(style::TITLE)
        .font_weight(FontWeight::SEMIBOLD)
}

/// 板の上の見出し。
pub fn heading(text: &'static str) -> Stateful<Div> {
    headline(text, 2)
        .text_size(style::SMALL)
        .text_color(style::MUTED)
        .mt(px(20.))
        .mb(px(6.))
        .font_weight(FontWeight::SEMIBOLD)
}

/// 見出しだと、画面を読み上げるときに伝える。
fn headline(text: &'static str, level: usize) -> Stateful<Div> {
    div()
        .id((ElementId::from(text), "heading"))
        .role(Role::Heading)
        .aria_level(level)
        .aria_label(text)
        .child(text)
}

/// 控えめな説明。
pub fn small(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(style::SMALL)
        .text_color(style::MUTED)
        .child(spoken(text))
}

/// 画面を読み上げるときにも読む文。ただの文字は、画面に出るだけで、読まれない。
///
/// 部品の名前と同じ文字は、部品が読まれるので、ただの文字のままにする。
///
/// 同じ文を2か所に出すときは、親に別々の ID を付ける。
pub fn spoken(text: impl Into<SharedString>) -> Text {
    let text = text.into();
    Text::new((ElementId::from(text.clone()), "text").into(), text)
}

/// 出たときと変わったときに、選んでいる所を離れずに読み上げる文。
pub fn told(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Stateful<Div> {
    counted(id, text, true)
}

/// `is_told` の間だけ、変わるたびに読み上げる数。いつもは、`spoken` と同じ。
///
/// 数を変えるボタンにフォーカスがある間だけにする。いつも読み上げると、ページを開くたびに読む。
pub fn counted(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    is_told: bool,
) -> Stateful<Div> {
    let text = text.into();
    let shown = div()
        .id(id)
        .role(Role::Label)
        .aria_value(text.clone())
        .child(text);
    shown.when(is_told, |shown| {
        shown.a11y_synthetic_children(|builder| builder.parent_node().set_live(Live::Polite))
    })
}

/// 書けなかった理由。
pub fn problem(text: SharedString) -> Div {
    div()
        .text_size(style::SMALL)
        .text_color(style::PROBLEM)
        .child(told((ElementId::from(text.clone()), "problem"), text))
}

/// 角を丸めた板に、行を並べる。
pub fn card(rows: impl IntoIterator<Item = Div>) -> Div {
    let rows = rows
        .into_iter()
        .enumerate()
        .map(|(index, row)| row.when(index > 0, |row| row.border_t_1().border_color(style::LINE)));
    div()
        .rounded(style::CARD_RADIUS)
        .bg(style::CARD)
        .children(rows)
}

/// 見出しの付いた、低い行の板。
pub fn panel(heading: &'static str, rows: impl IntoIterator<Item = Div>) -> Div {
    let rows = rows.into_iter().map(|row| row.min_h(PANEL_ROW).py(px(2.)));
    div()
        .rounded(style::CARD_RADIUS)
        .bg(style::CARD)
        .py(px(2.))
        .child(
            self::heading(heading)
                .mt(px(8.))
                .mx(style::INSET)
                .mb(px(4.)),
        )
        .child(card(rows))
}

/// `from` だけずれた所から、薄い状態で始まり、すぐに落ち着く。`id` が変わるたびに、始めからになる。
///
/// 並べ方は変えないので、動いている間も、押せる所は変わらない。Windows の「アニメーション効果」がオフなら、動かない。
pub fn enter<E: Styled + IntoElement + 'static>(
    id: impl Into<ElementId>,
    element: E,
    from: Point<Pixels>,
) -> AnimationElement<E> {
    let animation = Animation::new(ENTER).with_easing(ease_out_quint());
    element.with_animation(id, animation, move |element, at| {
        let rest = 1. - at;
        element
            .relative()
            .left(from.x * rest)
            .top(from.y * rest)
            .opacity(at)
    })
}

/// 2枚の板を横に並べる。`width` に並ばなければ、縦に並べる。
pub fn pair(panels: [Div; 2], width: Pixels) -> Div {
    let area = div().flex().gap(px(12.));
    match width < PAIR {
        true => area.flex_col().children(panels),
        false => area
            .items_start()
            .children(panels.map(|panel| panel.flex_1().min_w_0())),
    }
}

/// 左に名前、右に操作を置いた行。`note` は、名前の下の、2行までに収める説明。
pub fn row(
    label: impl Into<SharedString>,
    note: Option<SharedString>,
    reason: Option<SharedString>,
    control: impl IntoElement,
) -> Div {
    let label = label.into();
    let id = ElementId::from(label.clone());
    let name = (!label.is_empty()).then(|| Text::new((id.clone(), "name").into(), label));
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .min_h(px(52.))
        .px(style::INSET)
        .py(px(4.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .children(name)
                .children(note.map(|note| {
                    div()
                        .mt(px(2.))
                        .text_size(style::SMALL)
                        .text_color(style::MUTED)
                        .overflow_hidden()
                        .text_ellipsis()
                        .line_clamp(2)
                        .child(Text::new((id, "note").into(), note))
                }))
                .children(reason.map(|reason| problem(reason).mt(px(2.)))),
        )
        .child(control)
}

/// `row` と、そこから開いた `rest`。`card` に渡すと、1つの行になり、間に線が入らない。
pub fn opened(row: Div, rest: impl IntoIterator<Item = Div>) -> Div {
    let rest = rest.into_iter().map(inner);
    div().child(row).child(div().pb(px(8.)).children(rest))
}

/// まとまりの中の行。`panel` の余白を足すと、`panel` に直に置いた行と同じ高さになる。
pub fn inner(row: Div) -> Div {
    row.min_h(px(40.)).py(px(2.))
}

/// `id` の部品のフォーカスと、それをキーボードで選んでいるか。
pub fn focus(
    id: ElementId,
    window: &mut Window,
    cx: &mut Context<Settings>,
) -> (FocusHandle, bool) {
    let handle = window.use_keyed_state((id, "focus"), cx, |_, cx| cx.focus_handle());
    let handle = handle.read(cx).clone();
    let is_marked = is_marked(&handle, window);
    (handle, is_marked)
}

/// マウスや指で選んだものは、囲まない。
fn is_marked(handle: &FocusHandle, window: &Window) -> bool {
    handle.is_focused(window) && window.last_input_was_keyboard()
}

/// `face` の見た目のボタン。押せる所は、上下に `TOUCHABLE` まで広げる。
///
/// `name` は、画面を読み上げるときの名前。「削除」だけでは何を消すのかわからないので、相手も入れる。
pub fn pressable(
    id: impl Into<SharedString>,
    name: impl Into<SharedString>,
    face: Div,
    window: &mut Window,
    cx: &mut Context<Settings>,
) -> Button {
    let id = id.into();
    let (handle, is_marked) = focus(id.clone().into(), window, cx);
    let button = Button::new(id.clone())
        .group(id)
        .accessibility_label(name)
        .track_focus(&handle)
        .flex_none()
        .h(TOUCHABLE)
        .child(face.when(is_marked, |face| face.focus_ring_style(window, cx)));
    reachable(button, &handle, window, cx)
}

/// 画面の読み上げから送られる「見える所まで送る」と「押す」に答える部品。`handle` は、`element` のフォーカス。
///
/// GPUI は「押す」を、部品の真ん中を押すマウスに変える。見えていない部品では、ほかのものを押してしまう。
pub fn reachable<E: StatefulInteractiveElement + ParentElement>(
    element: E,
    handle: &FocusHandle,
    window: &Window,
    cx: &mut Context<Settings>,
) -> E {
    if !window.is_a11y_active() {
        return element;
    }
    // 部品の範囲と、それが見える範囲。
    let area = Rc::new(Cell::new([Bounds::default(); 2]));
    let measure = canvas(
        {
            let area = area.clone();
            move |bounds, window, _| area.set([bounds, window.content_mask().bounds])
        },
        |_, (), _, _| {},
    );
    let reveal = cx.listener(move |settings, (): &(), _, cx| {
        let [bounds, seen] = area.get();
        settings.reveal(bounds, seen, cx);
    });
    let reveal = Rc::new(reveal);
    let handle = handle.clone();
    element
        .child(measure.absolute().top_0().left_0().size_full())
        .on_a11y_action(AccessibleAction::ScrollIntoView, {
            let reveal = reveal.clone();
            move |_, window, cx| reveal(&(), window, cx)
        })
        .on_a11y_action(AccessibleAction::Click, move |_, window, cx| {
            reveal(&(), window, cx);
            handle.focus(window, cx);
            let Ok(keystroke) = Keystroke::parse("enter") else {
                return;
            };
            window.dispatch_keystroke(keystroke.clone(), cx);
            window.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx);
        })
}

/// いくつかから1つを選ぶボタンを入れる所。`name` は、何を選ぶのか。
///
/// 画面の読み上げは、入ったときに `name` を読み、中のボタンでは、その名前と、何番目かだけを読む。
pub fn one_of(area: Div, name: impl Into<SharedString>, count: usize) -> Stateful<Div> {
    let name = name.into();
    area.id((ElementId::from(name.clone()), "choices"))
        .role(Role::RadioGroup)
        .aria_label(name)
        .aria_size_of_set(count)
}

/// `one_of` の中の、`at` 番目のボタンだと、画面を読み上げるときに伝える。番号は 0 から。
pub fn option(button: Button, at: usize, is_chosen: bool) -> Button {
    let button = button.role(Role::RadioButton).aria_position_in_set(at);
    button.aria_toggled(is_chosen.into())
}

/// 押すと、続きを開くか閉じるボタン。画面の読み上げは、クリックではなく、開く操作と閉じる操作を送る。
pub fn unfold(
    button: Button,
    is_open: bool,
    toggle: impl Fn(&mut Settings, &mut Window, &mut Context<Settings>) + 'static,
    cx: &mut Context<Settings>,
) -> Button {
    let toggle = cx.listener(move |settings, (): &(), window, cx| toggle(settings, window, cx));
    let toggle = Rc::new(toggle);
    let (change, unchanged) = match is_open {
        true => (AccessibleAction::Collapse, AccessibleAction::Expand),
        false => (AccessibleAction::Expand, AccessibleAction::Collapse),
    };
    button
        .aria_expanded(is_open)
        .on_a11y_action(change, {
            let toggle = toggle.clone();
            move |_, window, cx| toggle(&(), window, cx)
        })
        .on_a11y_action(unchanged, |_, _, _| {})
        .on_click(move |_, window, cx| toggle(&(), window, cx))
}

/// `id` の `pressable` に渡す、文字のボタンの見た目。
pub fn face(id: impl Into<SharedString>, text: impl Into<SharedString>) -> Div {
    div()
        .relative()
        .h(px(34.))
        .px(px(12.))
        .flex()
        .items_center()
        .rounded(style::RADIUS)
        .bg(style::FIELD)
        .group_hover(id.into(), |face| face.bg(style::FIELD_HOVER))
        .child(text.into())
}

/// 選ばれているものの見た目。`id` は、`face` を渡す `pressable` と同じもの。
pub fn chosen(id: impl Into<SharedString>, face: Div) -> Div {
    face.bg(style::ACCENT)
        .group_hover(id.into(), |face| face.bg(style::ACCENT_HOVER))
        .text_color(style::ON_ACCENT)
        .font_weight(FontWeight::SEMIBOLD)
}

/// 消すボタンの見た目。`id` は、`face` を渡す `pressable` と同じもの。
pub fn danger(id: impl Into<SharedString>, text: &'static str) -> Div {
    let id = id.into();
    face(id.clone(), "")
        .gap(px(6.))
        .bg(style::DANGER)
        .group_hover(id, |face| face.bg(style::DANGER_HOVER))
        .text_color(style::ON_DANGER)
        .child(glyph(TRASH, px(14.)))
        .child(text)
}

/// `TOUCHABLE` の高さの部品の下に敷く、`face` と同じ高さの地。
pub fn base() -> Div {
    div()
        .absolute()
        .left_0()
        .right_0()
        .top(px(3.))
        .bottom(px(3.))
        .rounded(style::RADIUS)
        .bg(style::FIELD)
}

/// 1行の文字を書く欄。幅は、呼ぶ側で決める。`label` は、画面を読み上げるときの名前。
pub fn text_field(
    input: &Entity<InputState>,
    label: &'static str,
    window: &Window,
    cx: &App,
) -> Div {
    let is_focused = input.focus_handle(cx).is_focused(window);
    div()
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .h(TOUCHABLE)
        .child(base().when(is_focused, |base| base.focus_ring_style(window, cx)))
        .child(
            Input::new(input)
                .appearance(false)
                .aria_label(label)
                .h(TOUCHABLE)
                .text_size(style::TEXT_SIZE),
        )
}

/// `select` の選択肢。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice<T> {
    pub label: String,
    pub value: T,
}

pub type Choices<T> = Entity<SelectState<Vec<Choice<T>>>>;

impl<T: Clone + PartialEq> SelectItem for Choice<T> {
    type Value = T;

    fn title(&self) -> SharedString {
        self.label.clone().into()
    }

    /// 行の余白と合わせて、指で押せる高さにする。
    fn render(&self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div()
            .h(TOUCHABLE - px(8.))
            .flex()
            .items_center()
            .text_size(style::TEXT_SIZE)
            .child(self.title())
    }

    fn value(&self) -> &T {
        &self.value
    }
}

/// 押すと選択肢を出す欄。幅は、呼ぶ側で決める。`label` は、画面を読み上げるときの名前。
pub fn select<D: SelectDelegate + 'static>(
    choices: &Entity<SelectState<D>>,
    label: &'static str,
    window: &Window,
    cx: &App,
) -> Div {
    let is_marked = is_marked(&choices.focus_handle(cx), window);
    div()
        .relative()
        .flex_none()
        .child(base().when(is_marked, |base| base.focus_ring_style(window, cx)))
        .child(
            Select::new(choices)
                .appearance(false)
                .accessibility_label(label)
                .h(TOUCHABLE)
                .text_size(style::TEXT_SIZE),
        )
}

/// `options` から1つを選ぶ、横に並べたボタン。`name` は、何を選ぶのか。
pub fn segments<T: Copy + PartialEq + 'static>(
    name: &'static str,
    options: &[(&'static str, T)],
    selected: T,
    is_disabled: bool,
    choose: impl Fn(&mut Settings, T, &mut Window, &mut Context<Settings>) + Clone + 'static,
    window: &mut Window,
    cx: &mut Context<Settings>,
) -> Stateful<Div> {
    let buttons: Vec<_> = options
        .iter()
        .enumerate()
        .map(|(at, &(label, value))| {
            let is_selected = value == selected;
            // 同じ名前の選択肢が、ほかの行にもあることがある。
            let id = SharedString::from(format!("{name} {label}"));
            let face = div()
                .relative()
                .h(px(28.))
                .px(px(12.))
                .flex()
                .items_center()
                .rounded(px(4.))
                .text_color(style::MUTED)
                .child(label)
                .when(is_selected, |face| chosen(id.clone(), face));
            let button = pressable(id, label, face, window, cx);
            let choose = choose.clone();
            option(button, at, is_selected)
                .disabled(is_disabled)
                .on_click(cx.listener(move |settings, _, window, cx| {
                    choose(settings, value, window, cx);
                }))
        })
        .collect();
    one_of(div(), name, options.len())
        .relative()
        .flex()
        .flex_none()
        .gap(px(2.))
        .px(REACH)
        .child(base())
        .children(buttons)
}

/// `−` と `＋` で1段ずつ変える値。`values` は、それぞれを押したときに `choose` に渡す値。
///
/// 値がない方は、押せない。
///
/// `value` は、出す文字と、その欄の幅。文字が変わっても、ボタンの場所を変えない。
pub fn stepper<T: Clone + 'static>(
    label: &'static str,
    (value, width): (String, Pixels),
    values: [Option<T>; 2],
    choose: fn(&mut Settings, T, &mut Window, &mut Context<Settings>),
    window: &mut Window,
    cx: &mut Context<Settings>,
) -> Div {
    let signs = ["−", "＋"].map(|sign| format!("{label}{sign}"));
    let is_told = signs.iter().any(|id| {
        let (handle, _) = focus(SharedString::from(id.clone()).into(), window, cx);
        handle.is_focused(window)
    });
    let mut button = |sign: &'static str, name: String, value: Option<T>| {
        let id = format!("{label}{sign}");
        let is_disabled = value.is_none();
        let face = face(id.clone(), sign)
            .w(px(34.))
            .px_0()
            .justify_center()
            .when(is_disabled, |face| face.opacity(style::DISABLED));
        pressable(id, name, face, window, cx)
            .px(REACH)
            .disabled(is_disabled)
            .on_click(cx.listener(move |settings, _, window, cx| {
                if let Some(value) = value.clone() {
                    choose(settings, value, window, cx);
                }
            }))
    };
    let [less, more] = values;
    let less = button("−", text::tile::less(label), less);
    let more = button("＋", text::tile::more(label), more);
    let value = counted((ElementId::from(label), "value"), value, is_told);
    div()
        .flex()
        .flex_none()
        .items_center()
        // ボタンの見た目の端を、ほかの行の端にそろえる。
        .mr(-REACH)
        .child(less)
        .child(div().w(width).text_center().child(value))
        .child(more)
}

/// `label` は、画面を読み上げるときの名前。
pub fn switch(
    label: impl Into<SharedString>,
    is_on: bool,
    change: impl Fn(&mut Settings, bool, &mut Window, &mut Context<Settings>) + 'static,
    window: &mut Window,
    cx: &mut Context<Settings>,
) -> Switch {
    let label = label.into();
    let id = ElementId::from(label.clone());
    let (handle, is_marked) = focus(id.clone(), window, cx);
    let motion = cx.theme().motion_tokens().spring_move;
    let left = if is_on { px(21.) } else { px(3.) };
    let left = spring((id.clone(), "thumb"), left, motion, window, cx);
    let (track, thumb) = match is_on {
        true => (style::ACCENT, style::WHITE),
        false => (style::OFF, style::OFF_THUMB),
    };
    let change = cx.listener(move |settings, &is_on, window, cx| {
        change(settings, is_on, window, cx);
    });
    let switch = Switch::new(id)
        .checked(is_on)
        .accessibility_label(label)
        .track_focus(&handle);
    reachable(switch, &handle, window, cx)
        .on_change(move |is_on, _, window, cx| change(&is_on, window, cx))
        .flex()
        .flex_none()
        .items_center()
        .h(TOUCHABLE)
        .child(
            SwitchTrack::new("track")
                .checked(is_on)
                .relative()
                .w(px(40.))
                .h(px(22.))
                .rounded_full()
                .bg(track)
                .when(is_marked, |track| track.focus_ring_style(window, cx))
                .child(
                    SwitchThumb::new(is_on)
                        .absolute()
                        .top(px(3.))
                        .left(left)
                        .size(px(16.))
                        .rounded_full()
                        .bg(thumb),
                ),
        )
}

fn hue(share: f32) -> Hsla {
    hsla(share, 1., 0.5, 1.)
}

/// 色相の帯。つまみの中心が動く範囲に合わせる。
fn rainbow() -> Div {
    let parts = (0..6).map(|part| {
        let stop = |at: usize, place| linear_color_stop(hue(at as f32 / 6.), place);
        let fill = linear_gradient(90., stop(part, 0.), stop(part + 1, 1.));
        div().flex_1().h_full().bg(fill)
    });
    let edge = px(Knob::THUMB / 2.);
    div()
        .absolute()
        .left(edge)
        .right(edge)
        .h(px(6.))
        .flex()
        .children(parts)
}

/// 引きずって値を変えるつまみ。動かしている間の値は、ここだけが持つ。
pub struct Knob {
    state: Entity<SliderState>,
    focus: FocusHandle,
    /// 棒を、色相の帯にするか。
    is_hue: bool,
    _moved: Subscription,
}

impl Knob {
    const WIDTH: f32 = 150.;
    const THUMB: f32 = 16.;

    /// `release` は、指かマウスが離れたときと、キーで動かしたときに呼ぶ。
    pub fn new(
        range: RangeInclusive<u32>,
        release: impl Fn(&mut Settings, &mut Window, &mut Context<Settings>) + 'static,
        window: &mut Window,
        cx: &mut Context<Settings>,
    ) -> Self {
        let state = cx.new(|_| {
            let (min, max) = range.into_inner();
            SliderState::new().min(min as f32).max(max as f32).step(1.)
        });
        let moved =
            cx.subscribe_in(
                &state,
                window,
                move |settings, _, event, window, cx| match event {
                    SliderEvent::Change(_) => cx.notify(),
                    SliderEvent::Release(_) => release(settings, window, cx),
                },
            );
        Self {
            state,
            focus: cx.focus_handle().tab_stop(true),
            is_hue: false,
            _moved: moved,
        }
    }

    /// 色相を選ぶつまみにする。
    pub fn hue(mut self) -> Self {
        self.is_hue = true;
        self
    }

    pub fn value(&self, cx: &Context<Settings>) -> f32 {
        self.state.read(cx).value().end()
    }

    /// 整数に丸めた値。
    pub fn number(&self, cx: &Context<Settings>) -> u32 {
        self.value(cx).round() as u32
    }

    pub fn set(&self, value: f32, window: &mut Window, cx: &mut Context<Settings>) {
        self.state
            .update(cx, |state, cx| state.set_value(value, window, cx));
    }

    pub fn set_range(
        &self,
        range: RangeInclusive<u32>,
        window: &mut Window,
        cx: &mut Context<Settings>,
    ) {
        self.state.update(cx, |state, cx| {
            state.set_min(*range.start() as f32, window, cx);
            state.set_max(*range.end() as f32, window, cx);
        });
    }

    /// 指で触れられる範囲。最後に描いたときのもの。
    pub fn area(&self, cx: &App) -> Bounds<Pixels> {
        let track = self.state.read(cx).bounds();
        let thumb = px(Self::THUMB);
        let outset = size(thumb / 2., (TOUCHABLE - thumb) / 2.);
        Bounds::from_corners(
            track.origin - point(outset.width, outset.height),
            track.bottom_right() + point(outset.width, outset.height),
        )
    }

    /// つまみと、今の値。
    pub fn draw(
        &self,
        label: &'static str,
        window: &mut Window,
        cx: &mut Context<Settings>,
    ) -> Div {
        let is_marked = is_marked(&self.focus, window);
        // つまみの中心が動く長さ。端でも、つまみが棒からはみ出さない。
        let travel = Self::WIDTH - Self::THUMB;
        let center = self.state.read(cx).percentage().end * travel;
        let bar = |color: Rgba| {
            div()
                .absolute()
                .left_0()
                .h(px(8.))
                .rounded_full()
                .border_1()
                .border_color(style::BAR_EDGE)
                .bg(color)
        };
        let thumb = SliderThumb::new(&self.state)
            .absolute()
            .left(px(center - Self::THUMB / 2.))
            .size(px(Self::THUMB))
            .rounded_full()
            .map(|thumb| match self.is_hue {
                // 帯のどの色の上でも、見分けられるように。
                true => thumb.bg(style::SIDE).border_2().border_color(style::WHITE),
                false => thumb.bg(style::ACCENT),
            })
            .when(is_marked, |thumb| thumb.focus_ring_style(window, cx));
        let slider = Slider::new(&self.state)
            .track_focus(&self.focus)
            .accessibility_label(label)
            .flex_none()
            .w(px(Self::WIDTH))
            .h(TOUCHABLE)
            .child(
                SliderTrack::new(&self.state)
                    .relative()
                    .size_full()
                    .flex()
                    .items_center()
                    .px(px(Self::THUMB / 2.))
                    .map(|track| match self.is_hue {
                        // 両端は、どちらも赤。
                        true => track
                            .child(bar(style::BAR).right_0().bg(hue(0.)))
                            .child(rainbow()),
                        false => track
                            .child(bar(style::BAR).right_0())
                            .child(bar(style::ACCENT).w(px(center + Self::THUMB / 2.))),
                    })
                    .child(
                        SliderIndicator::new(&self.state)
                            .relative()
                            .w_full()
                            .h(px(Self::THUMB))
                            .child(thumb),
                    ),
            );
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.))
            .child(slider)
            .child(
                div()
                    .w(px(44.))
                    .text_right()
                    .text_color(style::MUTED)
                    .child(self.number(cx).to_string()),
            )
    }
}
