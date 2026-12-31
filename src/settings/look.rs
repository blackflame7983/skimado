//! 「見た目」のページ。

use gpui::{
    Context, Div, Hsla, ParentElement as _, Rgba, SharedString, Styled as _, Window, div, hsla,
    prelude::FluentBuilder as _, px, rgb,
};
use gpui_kit::base::Button;

use super::{
    entry::Entry,
    parts::{self, Knob, card, heading, opened, pressable, row, segments, small, switch, title},
    preview, style,
    view::{Field, Settings},
};
use crate::{
    config::{Change, IconStyle, Look, Material, Paint, Rgb},
    text,
    theme::Theme,
};

/// すぐに選べる、ドックの板の色。
const BACKGROUNDS: [(text::Label, Rgb); 5] = [
    (text::look::black, Rgb(0x000000)),
    (text::look::gray, Rgb(0x17181a)),
    (text::look::navy, Rgb(0x0e1726)),
    (text::look::purple, Rgb(0x1c1320)),
    (text::look::white, Rgb(0xe9ebee)),
];
/// すぐに選べる、タイルの色。
pub const TILES: [(text::Label, Rgb); 5] = [
    (text::look::black, Rgb(0x101113)),
    (text::look::navy, Rgb(0x1f3358)),
    (text::look::green, Rgb(0x1d4035)),
    (text::look::red, Rgb(0x4d2430)),
    (text::look::white, Rgb(0xffffff)),
];
/// すぐに選べる、文字の色。
pub const TEXTS: [(text::Label, Rgb); 5] = [
    (text::look::white, Rgb(0xffffff)),
    (text::look::black, Rgb(0x1c1e22)),
    (text::look::blue, Rgb(0x8ab4f8)),
    (text::look::green, Rgb(0x7fe3d0)),
    (text::look::orange, Rgb(0xffc56b)),
];
/// すぐに選べる、強調の色。
pub const ACCENTS: [(text::Label, Rgb); 5] = [
    (text::look::blue, Rgb(0x5b9dff)),
    (text::look::green, Rgb(0x2dd4bf)),
    (text::look::orange, Rgb(0xf5a524)),
    (text::look::pink, Rgb(0xf472b6)),
    (text::look::purple, Rgb(0xa78bfa)),
];

/// すぐに選べる色の丸と、色相、鮮やかさ、明るさで選ぶつまみ。
pub struct Picker {
    /// 画面の中の、自分。
    own: fn(&mut Settings) -> &mut Self,
    is_open: bool,
    hue: Knob,
    saturation: Knob,
    lightness: Knob,
    /// 色の番号の欄。相手は、色を選んでいるもの。
    code: Entry<String>,
    choose: Choose,
}

/// 選んだ色を、設定に書く。書けなければ、理由を出した所を返す。
type Choose = fn(&mut Settings, Rgb, &mut Window, &mut Context<Settings>) -> Result<(), Field>;

impl Picker {
    /// `choose` は、つまみを離したときと、色の番号を書いたときに、選んだ色で呼ぶ。
    pub fn new(
        own: fn(&mut Settings) -> &mut Self,
        choose: Choose,
        window: &mut Window,
        cx: &mut Context<Settings>,
    ) -> Self {
        let mut knob = |max| {
            let release =
                move |settings: &mut Settings, window: &mut Window, cx: &mut Context<Settings>| {
                    let color = own(settings).color(cx);
                    // 書けなかった理由は、もう行に出ている。
                    let _ = choose(settings, color, window, cx);
                };
            Knob::new(0..=max, release, window, cx)
        };
        Self {
            own,
            is_open: false,
            hue: knob(360).hue(),
            saturation: knob(100),
            lightness: knob(100),
            code: Entry::new("#5B9DFF", window, cx),
            choose,
        }
    }

    /// つまみの色。動かしている間も変わる。
    pub fn color(&self, cx: &Context<Settings>) -> Rgb {
        to_rgb(hsla(
            self.hue.value(cx) / 360.,
            self.saturation.value(cx) / 100.,
            self.lightness.value(cx) / 100.,
            1.,
        ))
    }

    /// 番号の欄にいれば、書きかけの文字を捨てる。
    pub fn restore(&mut self, window: &mut Window, cx: &mut Context<Settings>) {
        self.code.restore(window, cx);
    }

    pub fn close(&mut self) {
        self.is_open = false;
    }

    /// 出しているつまみ。
    pub fn knobs(&self) -> impl Iterator<Item = &Knob> {
        [&self.hue, &self.saturation, &self.lightness]
            .into_iter()
            .filter(|_| self.is_open)
    }

    /// つまみと番号を `color` に合わせる。`owner` は、色を選んでいるもの。
    pub fn follow(
        &mut self,
        owner: String,
        color: Rgb,
        window: &mut Window,
        cx: &mut Context<Settings>,
    ) {
        self.code
            .follow(Some((owner, color.to_string())), window, cx);
        // 白や黒は、色相を持たない。合わせ直すと、ほかのつまみまで 0 に戻る。
        if self.color(cx) == color {
            return;
        }
        let Hsla { h, s, l, .. } = rgb(color.0).into();
        self.hue.set(h * 360., window, cx);
        self.saturation.set(s * 100., window, cx);
        self.lightness.set(l * 100., window, cx);
    }

    /// `dots` の色の丸と、「ほかの色」。`choose` は、丸を押したときに、その値で呼ぶ。
    pub fn dots(
        &self,
        dots: impl IntoIterator<Item = (&'static str, Rgb, Option<Rgb>)>,
        selected: Option<Rgb>,
        choose: impl Fn(&mut Settings, Option<Rgb>, &mut Window, &mut Context<Settings>)
        + Copy
        + 'static,
        window: &mut Window,
        cx: &mut Context<Settings>,
    ) -> Div {
        let mut is_custom = selected.is_some();
        let dots: Vec<_> = dots
            .into_iter()
            .enumerate()
            .map(|(at, (label, color, value))| {
                let is_selected = selected == value;
                is_custom &= !is_selected;
                // 0 番目は、呼ぶ側が左に置く。
                dot(label, label, color, at + 1, is_selected, window, cx).on_click(
                    cx.listener(move |settings, _, window, cx| choose(settings, value, window, cx)),
                )
            })
            .collect();
        let own = self.own;
        let other = parts::face("other", text::look::other_color())
            .h(px(26.))
            .px(px(8.))
            .when(is_custom, |face| parts::chosen("other", face));

        let button = pressable("other", text::look::other_color(), other, window, cx);
        let other = parts::unfold(
            button,
            self.is_open,
            move |settings, _, cx| {
                let picker = own(settings);
                picker.is_open = !picker.is_open;
                cx.notify();
            },
            cx,
        );
        div()
            .flex()
            .items_center()
            .children(dots)
            .child(other.ml(px(4.)))
    }

    /// 開いていれば、つまみの行。
    pub fn rows(&self, window: &mut Window, cx: &mut Context<Settings>) -> Vec<Div> {
        let labels = [
            text::look::hue(),
            text::look::saturation(),
            text::look::lightness(),
        ];
        let knobs = labels.into_iter().zip(self.knobs());
        let mut rows: Vec<_> = knobs
            .map(|(label, knob)| row(label, None, None, knob.draw(label, window, cx)))
            .collect();
        if self.is_open {
            let code = self
                .code
                .draw(text::look::color_number(), window, cx)
                .w(px(120.));
            rows.push(row(
                text::look::color_number(),
                None,
                self.code.refusal(cx),
                code,
            ));
        }
        rows
    }
}

/// 書いた色の番号。「#」は、なくてもよい。
fn parse_code(written: &str) -> Option<Rgb> {
    Rgb::parse(&format!(
        "#{}",
        written.strip_prefix('#').unwrap_or(written)
    ))
}

/// 今の見た目に出ている、`paint` の色。
fn color_of(look: &Look, paint: Paint) -> Rgb {
    let theme = Theme::new(look);
    let color = match paint {
        Paint::Background => theme.background,
        Paint::Tile => theme.tile,
        Paint::Text => theme.text,
        Paint::Accent => theme.accent,
    };
    to_rgb(color.into())
}

/// `paint` の名前と、すぐに選べる色。
fn about(paint: Paint) -> (&'static str, &'static [(text::Label, Rgb)]) {
    match paint {
        Paint::Background => (text::look::dock_color(), &BACKGROUNDS),
        Paint::Tile => (text::look::tile_color(), &TILES),
        Paint::Text => (text::look::text_color(), &TEXTS),
        Paint::Accent => (text::look::accent_color(), &ACCENTS),
    }
}

pub fn to_rgb(color: Hsla) -> Rgb {
    let color = Rgba::from(color);
    let [red, green, blue] = [color.r, color.g, color.b].map(|part| (part * 255.).round() as u32);
    Rgb(red << 16 | green << 8 | blue)
}

impl Settings {
    /// つまみを動かしている間の値も入れた見た目。
    fn shown_look(&self, cx: &Context<Self>) -> Look {
        let look = Look {
            radius: self.radius.number(cx),
            gap: self.gap.number(cx),
            ..self.config.look
        };
        let picked = self.picker.color(cx);
        match self.painting {
            Some(paint) if picked != color_of(&look, paint) => look.painted(paint, Some(picked)),
            _ => look,
        }
    }

    /// 書いた色の番号を、設定に書く。色の番号でないか、書けなければ、理由を出して `false`。
    pub fn commit_colors(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let pickers: [fn(&mut Self) -> &mut Picker; 2] = [
            |settings| &mut settings.picker,
            |settings| settings.boards.tints.picker(),
        ];
        pickers.into_iter().all(|own| {
            let picker = own(self);
            let Some((.., written)) = picker.code.written(window, cx).filter(|_| picker.is_open)
            else {
                return true;
            };
            let Some(color) = parse_code(&written) else {
                let reason = text::look::color_format().into();
                picker.code.refuse(Some(reason), window, cx);
                cx.notify();
                return false;
            };
            let written = (picker.choose)(self, color, window, cx);
            let reason = written.err().and_then(|field| self.take_problem(field));
            let code = &mut own(self).code;
            match written {
                Ok(()) => code.accept(window, cx),
                Err(_) => code.refuse(reason, window, cx),
            }
            written.is_ok()
        })
    }

    /// 色のつまみを、開いている行の色に合わせる。
    pub fn follow_paint(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(paint) = self.painting {
            let color = color_of(&self.config.look, paint);
            self.picker.follow(paint.key().into(), color, window, cx);
        }
    }

    /// 見出しと見本。下をスクロールしても、見えるように残す。
    pub fn look_head(&self, window: &Window, cx: &Context<Self>) -> Div {
        let width = style::column_width(window);
        let head = div()
            .max_w(style::COLUMN)
            .child(title(text::look::title()))
            .child(preview::draw(&self.shown_look(cx), width, cx))
            .child(small(text::look::applied_at_once()).mt(px(8.)));
        // 下の線は、幅いっぱいに引く。
        div().child(head)
    }

    pub fn look(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let shown = self.shown_look(cx);
        let width = style::column_width(window);
        let mut rows = Vec::new();
        for paint in Paint::ALL {
            let row = self.paint_row(paint, &shown, window, cx);
            rows.push(match self.painting == Some(paint) {
                true => {
                    let mut rest = vec![self.paint_dots(paint, &shown, window, cx)];
                    rest.extend(self.picker.rows(window, cx));
                    opened(row, rest)
                }
                false => row,
            });
        }
        let materials = [
            (text::look::flat(), Material::Flat),
            (text::look::soft(), Material::Soft),
            (text::look::glass(), Material::Glass),
        ];
        let set_material =
            |settings: &mut Self, material, window: &mut Window, cx: &mut Context<Self>| {
                settings.change(Field::Material, Change::Material(material), window, cx);
            };
        let note = match shown.material {
            Material::Glass => Some(text::look::glass_note()),
            Material::Flat | Material::Soft => None,
        };
        rows.push(row(
            text::look::material(),
            note.map(Into::into),
            self.problem(Field::Material),
            segments(
                text::look::material(),
                &materials,
                shown.material,
                false,
                set_material,
                window,
                cx,
            ),
        ));
        let plate = text::look::icon_plate();
        let set_icons =
            |settings: &mut Self, is_on, window: &mut Window, cx: &mut Context<Self>| {
                let style = match is_on {
                    true => IconStyle::Plate,
                    false => IconStyle::Plain,
                };
                settings.change(Field::Icons, Change::Icons(style), window, cx);
            };
        let has_plates = shown.icons == IconStyle::Plate;
        rows.extend([
            self.font_row(window, cx),
            row(
                plate,
                Some(text::look::icon_plate_note().into()),
                self.problem(Field::Icons),
                switch(plate, has_plates, set_icons, window, cx),
            ),
            row(
                text::look::radius(),
                None,
                self.problem(Field::Radius),
                self.radius.draw(text::look::radius(), window, cx),
            ),
            row(
                text::look::gap(),
                None,
                self.problem(Field::Gap),
                self.gap.draw(text::look::gap(), window, cx),
            ),
        ]);
        let smooth = text::look::bars();
        let set_smooth =
            |settings: &mut Self, is_on, window: &mut Window, cx: &mut Context<Self>| {
                settings.change(Field::Smooth, Change::Smooth(is_on), window, cx);
            };
        let motion = row(
            smooth,
            None,
            self.problem(Field::Smooth),
            switch(smooth, shown.smooth, set_smooth, window, cx),
        );
        div()
            .child(self.theme_cards(width, window, cx))
            .child(heading(text::look::customize()))
            .child(card(rows))
            .child(heading(text::look::save_theme()))
            .child(self.theme_rows(window, cx))
            .child(heading(text::look::animation()))
            .child(card([motion]))
    }

    /// 色の名前と、今の色。押すと、下に色の一覧を出す。
    fn paint_row(
        &self,
        paint: Paint,
        shown: &Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = paint.key();
        let text = match (shown.paint(paint), paint) {
            (Some(color), _) => color.to_string(),
            (None, Paint::Text) => text::look::automatic().into(),
            (None, _) => text::look::theme_color().into(),
        };
        let color = div()
            .size(px(16.))
            .rounded_full()
            .border_1()
            .border_color(style::BAR_EDGE)
            .bg(rgb(color_of(shown, paint).0));

        let button = pressable(
            id,
            format!("{} {text}", about(paint).0),
            parts::face(id, text.clone()).gap(px(8.)).child(color),
            window,
            cx,
        );
        let button = parts::unfold(
            button,
            self.painting == Some(paint),
            move |settings, window, cx| {
                if !settings.commit(window, cx) {
                    return;
                }
                settings.painting = (settings.painting != Some(paint)).then_some(paint);
                settings.picker.close();
                settings.follow_paint(window, cx);
                cx.notify();
            },
            cx,
        );
        let note = match (paint, shown.material) {
            (Paint::Background, Material::Glass) => Some(text::look::glass_tint()),
            _ => None,
        };
        let is_hard = paint == Paint::Text && Theme::new(shown).is_hard_to_read();
        row(
            about(paint).0,
            note.map(Into::into),
            self.problem(Field::Color(paint))
                .or(is_hard.then(|| text::look::hard_to_read().into())),
            button,
        )
    }

    /// 「テーマの色」と、色の丸と、「ほかの色」。
    fn paint_dots(
        &self,
        paint: Paint,
        shown: &Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let value = shown.paint(paint);
        let choose = move |settings: &mut Self,
                           color: Option<Rgb>,
                           window: &mut Window,
                           cx: &mut Context<Self>| {
            settings.change(Field::Color(paint), Change::Color(paint, color), window, cx);
        };
        let none = match paint {
            Paint::Text => text::look::automatic(),
            _ => text::look::theme_color(),
        };
        let face = parts::face("none", none)
            .h(px(26.))
            .px(px(8.))
            .when(value.is_none(), |face| parts::chosen("none", face));
        let none = parts::option(
            pressable("none", none, face, window, cx),
            0,
            value.is_none(),
        )
        .on_click(cx.listener(move |settings, _, window, cx| choose(settings, None, window, cx)));
        let (name, dots) = about(paint);
        let count = dots.len() + 1;
        let dots = dots
            .iter()
            .map(|&(label, color)| (label(), color, Some(color)));
        let dots = parts::one_of(div(), name, count)
            .flex()
            .flex_wrap()
            .items_center()
            .justify_end()
            .px(style::INSET)
            .child(none.mr(px(4.)))
            .child(self.picker.dots(dots, value, choose, window, cx));
        div().child(dots)
    }
}

/// 色の丸。選んでいれば、白い輪で囲む。`id` は画面の中で1つだけのもの、`label` は読み上げる名前、`at` は何番目か。
pub fn dot(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    color: Rgb,
    at: usize,
    is_selected: bool,
    window: &mut Window,
    cx: &mut Context<Settings>,
) -> Button {
    let ring = div()
        .relative()
        .size(px(34.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .when(is_selected, |ring| {
            ring.border_2().border_color(style::WHITE)
        })
        .child(
            div()
                .size(px(26.))
                .rounded_full()
                .border_1()
                .border_color(style::BAR_EDGE)
                .bg(rgb(color.0)),
        );
    parts::option(pressable(id, label, ring, window, cx), at, is_selected)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_code_may_omit_the_hash() {
        for written in ["#5B9DFF", "5b9dff"] {
            assert_eq!(parse_code(written), Some(Rgb(0x5b9dff)));
        }
        for written in ["", "#", "##5B9DF", "5B9DF", "青", "#5B9DFF00"] {
            assert_eq!(parse_code(written), None, "{written}");
        }
    }

    /// つまみの値から色に戻しても、同じ色になる。違うと、触れていないのに変わったことになる。
    #[test]
    fn color_survives_the_three_knobs() {
        for color in (0..=0xffffff).step_by(997).chain([0xffffff, 0x5b9dff]) {
            let Hsla { h, s, l, .. } = rgb(color).into();
            let [hue, saturation, lightness] = [h * 360., s * 100., l * 100.];
            let back = to_rgb(hsla(hue / 360., saturation / 100., lightness / 100., 1.));
            assert_eq!(back, Rgb(color), "{color:06x}");
        }
    }
}
