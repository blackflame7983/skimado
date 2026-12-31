//! 選んだタイルの設定。

use std::rc::Rc;

use gpui::{
    Context, Div, InteractiveElement as _, KeyDownEvent, ParentElement as _, Pixels, Point, Rgba,
    Role, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px, rgb,
};
use gpui_kit::component::ThemeStyled as _;

use super::{
    board::{Shown, Step},
    drag::{self, Held},
    look::{ACCENTS, Picker, TEXTS, TILES, to_rgb},
    parts::{
        self, PANEL_ROW, inner, opened, panel, pressable, row, segments, small, stepper, switch,
    },
    style,
    view::{Field, Page, Settings},
};
use crate::{
    config::{Rgb, Setting, TileColors, TileEdit, Widget},
    text,
    theme::Theme,
    widgets::{
        items::{self, Choice, Item, ItemValue, about},
        source::{self, Source},
    },
};

/// 行を並べ替えるつまみの幅。
const GRIP: Pixels = px(36.);

/// 1枚のタイルだけに決められる色。
struct Tint {
    /// 設定ファイルに書く名前。
    key: &'static str,
    label: text::Label,
    /// すぐに選べる色。
    dots: &'static [(text::Label, Rgb)],
    /// 今の値。
    of: fn(&TileColors) -> Option<Rgb>,
    set: fn(&mut TileColors, Rgb),
    /// タイルに出ている色。
    shown: fn(&Theme) -> Rgba,
}

const TINTS: [Tint; 3] = [
    Tint {
        key: "accent",
        label: text::tile::accent_color,
        dots: &ACCENTS,
        of: |colors| colors.accent,
        set: |colors, color| colors.accent = Some(color),
        shown: |theme| theme.accent,
    },
    Tint {
        key: "background",
        label: text::tile::tile_color,
        dots: &TILES,
        of: |colors| colors.background,
        set: |colors, color| colors.background = Some(color),
        shown: |theme| theme.tile,
    },
    Tint {
        key: "text",
        label: text::tile::text_color,
        dots: &TEXTS,
        of: |colors| colors.text,
        set: |colors, color| colors.text = Some(color),
        shown: |theme| theme.text,
    },
];

/// タイルの色を選ぶところ。
pub struct Tints {
    /// 色の一覧を出している、`TINTS` の番号。
    open: Option<usize>,
    picker: Picker,
}

impl Tints {
    pub fn new(window: &mut Window, cx: &mut Context<Settings>) -> Self {
        let choose =
            |settings: &mut Settings, color, window: &mut Window, cx: &mut Context<Settings>| {
                let Some(open) = settings.boards.tints.open else {
                    return Ok(());
                };
                let edit = TileEdit::set(TINTS[open].key, Some(Setting::Color(color)));
                let is_written = settings.write_tile(edit, window, cx);
                is_written.then_some(()).ok_or(Field::Board)
            };
        Self {
            open: None,
            picker: Picker::new(
                |settings| &mut settings.boards.tints.picker,
                choose,
                window,
                cx,
            ),
        }
    }

    pub fn picker(&mut self) -> &mut Picker {
        &mut self.picker
    }

    /// 出している色の一覧の、つまみ。
    pub fn shown(&self) -> Option<&Picker> {
        self.open.map(|_| &self.picker)
    }
}

impl Settings {
    /// 色のつまみを、選んだタイルの色に合わせる。
    pub fn follow_tint(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(open) = self.boards.tints.open
            && let Some(shown) = self.shown()
            && let Some(tile) = shown.tile
        {
            let color = self.color_in(&TINTS[open], &shown.page().tiles[tile].colors);
            let owner = format!("{:?} {}", shown.owner(), TINTS[open].key);
            self.boards.tints.picker.follow(owner, color, window, cx);
        }
    }

    /// `colors` のタイルに出ている、`tint` の色。
    fn color_in(&self, tint: &Tint, colors: &TileColors) -> Rgb {
        let theme = Theme::new(&self.config.look).with(colors);
        to_rgb((tint.shown)(&theme).into())
    }

    /// 見本に出す、`tile` 番目のタイルの色。つまみを動かしている間の色も入れる。
    pub fn shown_colors(&self, shown: &Shown, tile: usize, cx: &Context<Self>) -> TileColors {
        let mut colors = shown.page().tiles[tile].colors;
        if let Some(open) = self.boards.tints.open
            && shown.tile == Some(tile)
        {
            let picked = self.boards.tints.picker.color(cx);
            if picked != self.color_in(&TINTS[open], &colors) {
                (TINTS[open].set)(&mut colors, picked);
            }
        }
        colors
    }

    /// 左に種類ごとの項目、右に見た目と場所。`width` に並ばなければ、縦に並べる。
    pub fn tile_panels(
        &mut self,
        shown: &Shown,
        tile: usize,
        width: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let widget = &shown.page().tiles[tile].widget;
        let own = match widget {
            Widget::Button(button) => self.button_panel(button, window, cx),
            Widget::Picture(picture) => {
                let items = items::items(widget, &[]);
                self.picture_panel(shown, picture, items, window, cx)
            }
            _ => {
                let kind = widget.kind();
                let guide = source::missing(kind, &self.config).and_then(|source| {
                    let note = match source {
                        Source::Calendars => text::tile::no_calendar(),
                        Source::Plugins => text::tile::no_product(),
                        // 画像は、そのタイルの板で選ぶ。更新は、タイルの元ではない。
                        Source::Pictures | Source::Update => return None,
                    };
                    Some(self.guide(
                        text::tile::nothing_yet(),
                        note,
                        Page::of(source),
                        window,
                        cx,
                    ))
                });
                let note = matches!(widget, Widget::Brightness).then(|| {
                    let note = text::tile::brightness_note();
                    row(
                        text::tile::brightness_monitors(),
                        Some(note.into()),
                        None,
                        div(),
                    )
                });
                let items = items::items(widget, &self.boards.drives);
                let items = items.iter().enumerate();
                let items = items.map(|(index, item)| self.item(index, item, window, cx));
                let rows: Vec<_> = guide.into_iter().chain(note).chain(items).collect();
                panel(about(kind).name, rows)
            }
        };
        let look = self.look_panel(shown, tile, window, cx);
        parts::pair([own, look], width)
    }

    /// `index` 番目の項目。
    pub fn item(
        &self,
        index: usize,
        item: &Item,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let key = item.key;
        match &item.value {
            &ItemValue::Switch(is_on) => {
                let change =
                    move |settings: &mut Self, is_on, window: &mut Window, cx: &mut Context<_>| {
                        let edit = TileEdit::set(key, Some(Setting::Switch(is_on)));
                        settings.edit_tile(edit, window, cx);
                    };
                let control = switch(item.label, is_on, change, window, cx);
                row(item.label, None, None, control)
            }
            ItemValue::One { options, chosen } => {
                let labels = options.iter().enumerate();
                let labels: Vec<_> = labels.map(|(at, (label, _))| (*label, Some(at))).collect();
                let values: Rc<[Setting]> =
                    options.iter().map(|(_, value)| value.clone()).collect();
                let change = move |settings: &mut Self,
                                   at: Option<usize>,
                                   window: &mut Window,
                                   cx: &mut Context<_>| {
                    let value = at.map(|at| values[at].clone());
                    settings.edit_tile(TileEdit::set(key, value), window, cx);
                };
                let control = segments(item.label, &labels, *chosen, false, change, window, cx);
                row(item.label, None, None, control)
            }
            ItemValue::Steps { shown, sides } => {
                let edits = sides
                    .clone()
                    .map(|side| Some(TileEdit::set(key, Some(side?))));
                let value = (shown.clone(), px(64.));
                let control = stepper(item.label, value, edits, Self::edit_tile, window, cx);
                row(item.label, None, None, control)
            }
            ItemValue::List(choices) => {
                let label = small(item.label).px(style::INSET).py(px(4.));
                let has_grips = shown_rows(choices) > 1;
                let hint = has_grips.then(|| parts::spoken(text::tile::drag_to_order()));
                div()
                    .child(label.children(hint))
                    .child(self.list(index, key, choices, window, cx))
            }
        }
    }

    /// 並べ替えられる一覧。引いている間は、離したあとの順に並べる。
    fn list(
        &self,
        item: usize,
        key: &'static str,
        choices: &[Choice],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let shown = shown_rows(choices);
        let held = self.boards.drag.and_then(|drag| match drag.held {
            Held::Row { item: held, row } if held == item => Some((row, drag.travel())),
            _ => None,
        });
        let mut order: Vec<_> = (0..choices.len()).collect();
        if let Some((from, travel)) = held {
            let row = order.remove(from);
            order.insert(landing_row(from, travel, shown), row);
        }
        let mut rows = Vec::new();
        for (place, index) in order.into_iter().enumerate() {
            let choice = &choices[index];
            let on = items::toggled(choices, index);
            let is_last = on.is_none();
            let change =
                move |settings: &mut Self, _, window: &mut Window, cx: &mut Context<Self>| {
                    if let Some(on) = on.clone() {
                        let edit = TileEdit::set(key, Some(items::written(on)));
                        settings.edit_tile(edit, window, cx);
                    }
                };
            let control = switch(choice.label.clone(), choice.is_on, change, window, cx)
                .disabled(is_last)
                .when(is_last, |switch| switch.opacity(style::DISABLED));
            let is_held = held.is_some_and(|(from, _)| from == index);
            let grip = choice.is_on.then(|| {
                let sort = [
                    index.checked_sub(1),
                    Some(index + 1).filter(|&to| to < shown),
                ];
                let sort = sort.map(|to| to.map(|to| items::reordered(choices, index, to)));
                self.grip(key, choice, sort, window, cx)
            });
            let line = row(
                choice.label.clone(),
                is_last.then(|| text::tile::last_item().into()),
                None,
                control,
            );
            rows.push(
                div()
                    .relative()
                    .h(PANEL_ROW)
                    .when(place > 0, |row| row.border_t_1().border_color(style::LINE))
                    .when(is_held, |row| row.bg(style::FIELD))
                    // Tab では、左のつまみから先に移る。
                    .children(grip)
                    .child(line.min_h_0().h_full().py(px(0.)).pl(GRIP)),
            );
        }
        let find = move |_: &Self, position: Point<Pixels>, _: &Window, _| {
            let row = (position.y / PANEL_ROW) as usize;
            (row < shown).then_some(Held::Row { item, row })
        };
        let grips = div()
            .absolute()
            .left_0()
            .top_0()
            .w(GRIP)
            .h(PANEL_ROW * shown)
            .child(drag::layer(find, cx));
        div().relative().children(rows).child(grips)
    }

    /// 行を並べ替えるつまみ。マウスと指は、上に重ねた `drag::layer` が受け取る。
    ///
    /// `sorted` は、↑ と ↓ で動かしたあとの、オンのもの。端なら `None`。
    fn grip(
        &self,
        key: &'static str,
        choice: &Choice,
        sorted: [Option<Vec<String>>; 2],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        // 順番が変わっても、枠は同じ項目に残る。
        let id = format!("grip-{key}-{}", choice.name);
        let (handle, is_marked) = parts::focus(id.clone().into(), window, cx);
        let mark = div()
            .relative()
            .size(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(style::RADIUS)
            .text_color(style::GRIP)
            .font_family("Segoe UI Symbol")
            .child("⠿")
            .when(is_marked, |mark| mark.focus_ring_style(window, cx));
        parts::reachable(div().id(SharedString::from(id)), &handle, window, cx)
            .track_focus(&handle.tab_stop(true))
            .role(Role::Button)
            .aria_label(text::tile::order(&choice.label))
            .aria_description(text::tile::order_keys())
            .on_key_down(
                cx.listener(move |settings, event: &KeyDownEvent, window, cx| {
                    let pressed = &event.keystroke;
                    let place = ["up", "down"].iter().position(|name| pressed.key == *name);
                    let Some(place) = place.filter(|_| !pressed.modifiers.modified()) else {
                        return;
                    };
                    // 端でも、ページをスクロールさせない。
                    cx.stop_propagation();
                    if let Some(names) = sorted[place].clone() {
                        let edit = TileEdit::set(key, Some(items::written(names)));
                        settings.edit_tile(edit, window, cx);
                    }
                }),
            )
            .absolute()
            .left_0()
            .top_0()
            .w(GRIP)
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .cursor_grab()
            .child(mark)
    }

    /// `item` 番目の一覧の `row` 番目の行を、`travel` だけ引いて離したときの書き換え。
    pub fn sorted(
        &self,
        shown: &Shown,
        item: usize,
        row: usize,
        travel: Point<Pixels>,
    ) -> Option<TileEdit> {
        let widget = &shown.page().tiles[shown.tile?].widget;
        let items = items::items(widget, &self.boards.drives);
        let Item { key, value, .. } = items.get(item)?;
        let ItemValue::List(choices) = value else {
            return None;
        };
        let to = landing_row(row, travel, shown_rows(choices));
        let on = items::reordered(choices, row, to);
        Some(TileEdit::set(key, Some(items::written(on))))
    }

    /// 大きさと、このタイルだけの色。
    fn look_panel(
        &mut self,
        shown: &Shown,
        tile: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let page = shown.page();
        let colors = page.tiles[tile].colors;
        // 画像は縁まで敷くので、色はほとんど見えない。前に決めた色は、外せるように出す。
        let is_picture = matches!(page.tiles[tile].widget, Widget::Picture(_));
        let has_tints = !is_picture || TINTS.iter().any(|tint| (tint.of)(&colors).is_some());
        let mut rows = Vec::new();
        for (index, tint) in TINTS.iter().enumerate() {
            let row = self.tint_row(index, tint, &colors, window, cx);
            rows.push(match self.boards.tints.open == Some(index) {
                true => {
                    let mut rest = vec![self.tint_dots(tint, &colors, window, cx)];
                    rest.extend(self.boards.tints.picker.rows(window, cx));
                    opened(inner(row), rest)
                }
                false => row,
            });
        }

        let place = page.tiles[tile].place;
        let mut side = |label, value: u8, step: fn(i8) -> Step, full: &'static str| {
            let edits = [-1, 1].map(|by| step(by).edit(page, tile));
            // 反対側へは広げない。「＋」と「−」を押して戻すたびに、タイルがずれていく。
            let note = edits[1].is_none().then(|| full.into());
            let value = (value.to_string(), px(24.));
            let control = stepper(label, value, edits, Self::edit_tile, window, cx);
            row(label, note, None, control)
        };
        let sides = [
            side(
                text::tile::width(),
                place.width,
                Step::Width,
                text::tile::no_room_right(),
            ),
            side(
                text::tile::height(),
                place.height,
                Step::Height,
                text::tile::no_room_below(),
            ),
        ];
        // 色のつまみを開いても、大きさの行は動かさない。
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(panel(text::tile::size(), sides))
            .children(has_tints.then(|| panel(text::tile::colors(), rows)))
    }

    /// 色の名前と、今の値。押すと、下に色の一覧を出す。
    fn tint_row(
        &self,
        index: usize,
        tint: &Tint,
        colors: &TileColors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = tint.key;
        let color = (tint.of)(colors);
        let text = match color {
            None => text::tile::colors_usual(),
            Some(_) => text::tile::colors_own(),
        };
        let face = parts::face(id, text)
            .gap(px(8.))
            .children(color.map(|color| {
                div()
                    .size(px(16.))
                    .rounded_full()
                    .border_1()
                    .border_color(style::BAR_EDGE)
                    .bg(rgb(color.0))
            }));

        let button = pressable(id, format!("{} {text}", (tint.label)()), face, window, cx);
        let button = parts::unfold(
            button,
            self.boards.tints.open == Some(index),
            move |settings, window, cx| {
                if !settings.commit(window, cx) {
                    return;
                }
                let Tints { open, picker } = &mut settings.boards.tints;
                *open = (*open != Some(index)).then_some(index);
                picker.close();
                settings.follow_tint(window, cx);
                cx.notify();
            },
            cx,
        );
        let has_own = colors.background.is_some() || colors.text.is_some();
        let theme = Theme::new(&self.config.look).with(colors);
        let is_hard = tint.key == "text" && has_own && theme.is_hard_to_read();
        let reason = is_hard.then(|| text::look::hard_to_read().into());
        row((tint.label)(), None, reason, button)
    }

    /// 「全体と同じ」と、色の丸と、「ほかの色」。
    fn tint_dots(
        &self,
        tint: &Tint,
        colors: &TileColors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let key = tint.key;
        let value = (tint.of)(colors);
        let choose = move |settings: &mut Self,
                           color: Option<Rgb>,
                           window: &mut Window,
                           cx: &mut Context<Self>| {
            settings.edit_tile(TileEdit::set(key, color.map(Setting::Color)), window, cx);
        };
        let same = parts::face("same", text::tile::colors_usual())
            .h(px(26.))
            .px(px(8.))
            .when(value.is_none(), |face| parts::chosen("same", face));
        let same = parts::option(
            pressable("same", text::tile::colors_usual(), same, window, cx),
            0,
            value.is_none(),
        )
        .on_click(cx.listener(move |settings, _, window, cx| choose(settings, None, window, cx)));
        let dots = tint
            .dots
            .iter()
            .map(|&(label, color)| (label(), color, Some(color)));
        let picker = &self.boards.tints.picker;
        let dots = picker.dots(dots, value, choose, window, cx);
        let dots = parts::one_of(div(), (tint.label)(), tint.dots.len() + 1)
            .flex()
            .flex_wrap()
            .items_center()
            .justify_end()
            .px(style::INSET)
            .child(same.mr(px(4.)))
            .child(dots);
        div().child(dots)
    }
}

/// オンの行の数。上にまとまっている。
fn shown_rows(choices: &[Choice]) -> usize {
    choices.iter().filter(|choice| choice.is_on).count()
}

/// `from` 番目の行を `travel` だけ引いたときに、入る所。オンの行は、上から `shown` 行。
fn landing_row(from: usize, travel: Point<Pixels>, shown: usize) -> usize {
    let rows = (travel.y / PANEL_ROW).round() as isize;
    from.saturating_add_signed(rows).min(shown - 1)
}

#[cfg(test)]
mod tests {
    use gpui::point;

    use super::*;

    #[test]
    fn dragged_row_stays_among_the_shown_ones() {
        let landing = |from, rows: f32| landing_row(from, point(px(300.), PANEL_ROW * rows), 4);
        assert_eq!(landing(1, 0.4), 1);
        assert_eq!(landing(1, 0.6), 2);
        assert_eq!(landing(1, -0.6), 0);
        assert_eq!(landing(1, -9.), 0);
        assert_eq!(landing(1, 9.), 3);
    }
}
