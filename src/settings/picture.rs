//! 画像のタイルの設定。画像を選ぶ所と、選んだ画像の見本。

use std::path::Path;

use gpui::{
    Context, Div, Img, InteractiveElement as _, KeyDownEvent, ParentElement as _, Pixels, Point,
    Role, Size, Stateful, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px, size,
};
use gpui_kit::component::ThemeStyled as _;

use super::{
    board::Shown,
    drag::{self, Held},
    parts::{self, panel, pressable, row},
    style,
    view::{Field, Settings},
};
use crate::{
    config::{CENTER, Fit, Kind, Picture, Setting, TileEdit, Widget, is_picture},
    text,
    theme::Theme,
    ui::{
        icons::snap,
        pictures::{self, HasPictures, Pictures},
    },
    widgets::items::{self, about},
};

/// 位置を決める欄の、大きさの上限。
const PAD: Size<Pixels> = size(px(320.), px(160.));

/// 矢印を1回押して動く割合。
const STEP: f32 = 5.;

impl Settings {
    pub fn picture_panel(
        &mut self,
        shown: &Shown,
        picture: &Picture,
        items: Vec<items::Item>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut pick = |id: &'static str, label: &'static str, title: &'static str| {
            pressable(id, title, parts::face(id, label), window, cx)
        };
        let (file, folder) = (
            pick(
                "pick-picture",
                text::picture_settings::file(),
                text::picture_settings::file_title(),
            ),
            pick(
                "pick-pictures",
                text::picture_settings::folder(),
                text::picture_settings::folder_title(),
            ),
        );
        let picks = div()
            .flex()
            .flex_none()
            .gap(px(8.))
            .child(file.on_click(cx.listener(|settings, _, window, cx| {
                settings.ask_file(Field::Picture, Self::set_picture_file, window, cx);
            })))
            .child(folder.on_click(cx.listener(|settings, _, window, cx| {
                settings.ask_folder(Field::Picture, Self::set_picture, window, cx);
            })));
        let note = match picture.path.as_deref() {
            Some(path) if picture.is_folder() => text::picture_settings::folder_note(name_of(path)),
            Some(path) => name_of(path),
            None => text::picture_settings::always_shown().into(),
        };
        let choose = row(
            text::picture_settings::shown(),
            Some(note.into()),
            self.problem(Field::Picture),
            picks,
        );
        let items = items.iter().enumerate();
        // まだ選んでいないうちは、見せ方を決めても、何も変わらない。
        let items = items.filter(|_| picture.path.is_some());
        let mut rows: Vec<_> = items
            .map(|(index, item)| self.item(index, item, window, cx))
            .collect();
        // 位置は、見せ方のすぐ下に置く。
        if let Some(position) = self.position(shown, picture, window, cx) {
            rows.insert(1, position);
        }
        panel(about(Kind::Picture).name, [choose].into_iter().chain(rows))
    }

    /// 画像を引いて、見せる位置を決める行。決めることがなければ `None`。
    fn position(
        &mut self,
        shown: &Shown,
        picture: &Picture,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if picture.path.is_none() || picture.fit == Fit::Repeat {
            return None;
        }
        let whole = whole(picture);
        // はみ出す分も要るので、欄の2倍の大きさで読む。
        let side = (f32::from(PAD.width) * 2. * window.scale_factor()) as u32;
        let image = self
            .boards
            .pictures
            .get(&whole, [side; 2], cx)
            .image
            .clone()?;
        let area = self.pad_size(shown, window)?;
        let travel = self.boards.drag.filter(|drag| drag.held == Held::Picture);
        let travel = travel.map_or(Point::default(), |drag| drag.travel());
        let align = picture.align.map(f32::from);
        let rest = rest(
            pictures::spread(&image, picture.fit, align, area).size,
            area,
        );
        let can_move = rest.width != px(0.) || rest.height != px(0.);
        let note = match (can_move, picture.is_folder()) {
            (false, _) => text::picture_settings::nothing_to_adjust(),
            (true, false) => text::picture_settings::drag_to_adjust(),
            (true, true) => text::picture_settings::drag_to_adjust_all(),
        };
        let is_centered = picture.align == CENTER;
        let face = parts::face("center-picture", text::picture_settings::center())
            .when(is_centered, |face| face.opacity(style::DISABLED));
        let center = pressable(
            "center-picture",
            text::picture_settings::center_title(),
            face,
            window,
            cx,
        )
        .disabled(is_centered)
        .on_click(cx.listener(|settings, _, window, cx| {
            settings.edit_tile(TileEdit::set("align", None), window, cx);
        }));

        let align = pulled(rest, align, travel);
        let bounds = pictures::spread(&image, picture.fit, align, area);
        let theme = Theme::shown(&self.config.look, cx);
        let (focus, is_marked) = parts::focus("picture-pad".into(), window, cx);
        let held = |_: &Self, _, _: &Window, _| Some(Held::Picture);
        let pad: Stateful<Div> = div()
            .id("picture-pad")
            .role(Role::Image)
            .aria_label(text::picture_settings::position_title())
            .relative()
            .flex_none()
            .w(area.width)
            .h(area.height)
            .overflow_hidden()
            .bg(theme.board())
            .child(pictures::place(image, bounds))
            .when(can_move, |pad| {
                pad.cursor_grab()
                    .track_focus(&focus.tab_stop(true))
                    .on_key_down(
                        cx.listener(move |settings, event: &KeyDownEvent, window, cx| {
                            let Some(step) = step(&event.keystroke) else {
                                return;
                            };
                            cx.stop_propagation();
                            settings.edit_tile(aligned(stepped(rest, align, step)), window, cx);
                        }),
                    )
                    .child(drag::layer(held, cx))
            });
        // 枠を中に描くと、画像の端が見えない。
        let pad = div()
            .p(px(2.))
            .rounded(style::RADIUS)
            .border_1()
            .border_color(style::LINE)
            .when(is_marked, |frame| frame.focus_ring_style(window, cx))
            .child(pad);
        let row = row(
            text::picture_settings::position(),
            Some(note.into()),
            None,
            center,
        );
        let pad = div().flex().justify_center().px(style::INSET).child(pad);
        Some(parts::opened(row, [pad]))
    }

    /// 位置を決める欄の大きさ。選んだタイルと同じ形にする。
    fn pad_size(&self, shown: &Shown, window: &Window) -> Option<Size<Pixels>> {
        let place = shown.page().tiles[shown.tile?].place;
        let tile = self.mini(shown, window).bounds(place).size;
        let share = (PAD.width / tile.width).min(PAD.height / tile.height);
        Some(tile.map(|side| side * share))
    }

    /// 引いた画像を、今の位置で離したときの書き換え。動かなければ `None`。
    pub fn realigned(&self, travel: Point<Pixels>, window: &Window) -> Option<TileEdit> {
        let shown = self.shown()?;
        let Widget::Picture(picture) = &shown.page().tiles[shown.tile?].widget else {
            return None;
        };
        let area = self.pad_size(&shown, window)?;
        let image = self.boards.pictures.image(&whole(picture))?;
        let align = picture.align.map(f32::from);
        let rest = rest(pictures::spread(image, picture.fit, align, area).size, area);
        let edit = aligned(pulled(rest, align, travel));
        (edit != aligned(align)).then_some(edit)
    }

    /// 選んだか、落としたファイルを出す。画像でなければ、理由を出す。
    pub fn set_picture_file(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        match is_picture(Path::new(&path)) {
            true => self.set_picture(path, window, cx),
            false => self.report(Field::Picture, text::picture_settings::not_picture(), cx),
        }
    }

    /// 落としたファイルか、フォルダーを出す。
    pub fn set_dropped_picture(
        &mut self,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match Path::new(&path).is_dir() {
            true => self.set_picture(path, window, cx),
            false => self.set_picture_file(path, window, cx),
        }
    }

    fn set_picture(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        self.edit_tile(TileEdit::set("path", Some(Setting::Text(path))), window, cx);
    }

    /// 見本のタイルに敷く画像。まだ読めていなければ `None`。
    pub fn picture_face(
        &mut self,
        picture: &Picture,
        tile: Size<Pixels>,
        radius: Pixels,
        scale: f32,
        cx: &Context<Self>,
    ) -> Option<Img> {
        picture.path.as_ref()?;
        let size = [tile.width, tile.height].map(|side| snap(side, scale).0);
        let image = self.boards.pictures.get(picture, size, cx).image.clone()?;
        Some(pictures::draw(image, picture, tile, radius))
    }
}

impl HasPictures for Settings {
    fn pictures(&mut self) -> &mut Pictures {
        &mut self.boards.pictures
    }

    fn shows_picture(&self, picture: &Picture) -> bool {
        self.shown()
            .is_some_and(|shown| shown.page().shows_files_of(picture))
    }
}

/// 切り取らずに読むための、`picture` の写し。
fn whole(picture: &Picture) -> Picture {
    Picture {
        fit: Fit::Contain,
        align: CENTER,
        ..picture.clone()
    }
}

/// `area` の中で、`shown` の大きさの画像が動ける長さ。はみ出しているほうは、負。
fn rest(shown: Size<Pixels>, area: Size<Pixels>) -> Size<Pixels> {
    // 端数の分は、動かしても見た目が変わらない。
    (area - shown).map(|side| if side.abs() < px(1.) { px(0.) } else { side })
}

/// 画像を `travel` だけ引いたあとの位置。
fn pulled(rest: Size<Pixels>, align: [f32; 2], travel: Point<Pixels>) -> [f32; 2] {
    let side = |rest: Pixels, align: f32, travel: Pixels| match rest == px(0.) {
        true => align,
        false => (align + travel / rest * 100.).clamp(0., 100.),
    };
    [
        side(rest.width, align[0], travel.x),
        side(rest.height, align[1], travel.y),
    ]
}

/// 矢印で、`step` の向きに画像を動かしたあとの位置。
fn stepped(rest: Size<Pixels>, align: [f32; 2], step: Point<f32>) -> [f32; 2] {
    let share = STEP / 100.;
    let travel = Point::new(
        rest.width.abs() * step.x * share,
        rest.height.abs() * step.y * share,
    );
    pulled(rest, align, travel)
}

fn step(key: &gpui::Keystroke) -> Option<Point<f32>> {
    let (x, y) = match key.key.as_str() {
        _ if key.modifiers.modified() => return None,
        "left" => (-1., 0.),
        "right" => (1., 0.),
        "up" => (0., -1.),
        "down" => (0., 1.),
        _ => return None,
    };
    Some(Point::new(x, y))
}

/// 真ん中なら、項目を消す。
fn aligned(align: [f32; 2]) -> TileEdit {
    let align = align.map(|side| side.round() as u32);
    let is_centered = align == CENTER.map(u32::from);
    let align = (!is_centered).then(|| Setting::Numbers(align.into()));
    TileEdit::set("align", align)
}

/// `path` の、最後の名前。ドライブなら、そのまま。
fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picture_follows_the_pointer_whether_it_sticks_out_or_not() {
        let [wide, narrow] = [-100., 50.].map(|side| size(px(side), px(0.)));
        let right = Point::new(px(25.), px(25.));
        // はみ出した画像を右へ引くと、左のほうが見える。
        assert_eq!(pulled(wide, [50., 50.], right), [25., 50.]);
        assert_eq!(pulled(narrow, [50., 50.], right), [100., 50.]);
        assert_eq!(pulled(wide, [10., 50.], right), [0., 50.]);
        let step = Point::new(1., 0.);
        assert_eq!(stepped(wide, [50., 50.], step), [45., 50.]);
        assert_eq!(stepped(narrow, [50., 50.], step), [55., 50.]);
    }

    #[test]
    fn centered_picture_needs_no_line() {
        assert_eq!(aligned([50.2, 49.8]), TileEdit::set("align", None));
        let edge = Some(Setting::Numbers(vec![0, 50]));
        assert_eq!(aligned([0., 50.]), TileEdit::set("align", edge));
    }
}
