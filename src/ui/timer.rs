//! タイマーのタイルと、時間になったことを知らせる札。

use std::time::{Duration, Instant};

use gpui::{
    Bounds, Context, Div, InteractiveElement as _, ParentElement as _, Pixels, Point, Rgba, Size,
    Stateful, StatefulInteractiveElement as _, Styled as _, div, point, px, size,
};

use super::{
    deck::{Control, Deck, TileId},
    material,
    press::Piece,
    tile::{self, Contents, MARGIN, glyph},
};
use crate::{
    face::Face,
    platform::clock,
    text,
    theme::Theme,
    widgets::{
        part::{self, Align, Part, placed},
        timer::{self, Command, Layout, Timer},
    },
};

const STOPWATCH: char = '\u{E916}';
impl Deck {
    /// タイマーのタイル。始める前は、`minutes` のボタンを並べる。
    pub(super) fn timer(
        &mut self,
        id: TileId,
        minutes: &[u32],
        bounds: Bounds<Pixels>,
        timer: &Timer,
        theme: &Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let layout = Layout::fit(bounds.size, timer, minutes, theme);
        // 文字の下に敷く。タイルの枠をボタンにすると、押している間に状態が変わったとき、GPUI が
        // 変わったあとの操作を、押したことにする。
        let whole = layout.whole.map(|command| {
            let whole = placed(Bounds::new(Point::default(), bounds.size))
                .id(("timer", number(command)))
                .rounded(theme.radius);
            self.commands(whole, id, command, theme, cx)
        });
        let frame = self.frame(id, bounds, theme);
        let tile = match (timer, layout.whole) {
            (Timer::Idle, Some(Command::Start(minutes))) => {
                let contents = Contents::fit(bounds.size);
                let symbol = glyph(STOPWATCH, contents.icon);
                let label = timer::length(Duration::from_secs(u64::from(minutes) * 60));
                tile::fill(frame.children(whole), &contents, Some(symbol), &label)
            }
            (Timer::Done { .. }, _) => frame
                .bg(theme.accent)
                .children(whole)
                .children(finished(&layout, timer, theme)),
            _ => frame
                .children(whole)
                .children(remaining(&layout, timer, theme)),
        };
        let buttons: Vec<_> = layout
            .buttons
            .iter()
            .map(|&(command, bounds)| {
                let button = placed(bounds)
                    .id(("timer", number(command)))
                    .rounded(theme.inner_radius);
                let button = material::button(button, theme);
                self.commands(face(button, command, bounds, theme), id, command, theme, cx)
            })
            .collect();
        tile.children(buttons)
    }

    /// `element` を、`command` を行うボタンにする。
    fn commands(
        &self,
        element: Stateful<Div>,
        id: TileId,
        command: Command,
        theme: &Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        self.pressable(element, id, Some(Piece::Timer(command)), theme)
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(Control::Timer(command))))
    }
}

/// GPUI がボタンを見分ける番号。
fn number(command: Command) -> usize {
    match command {
        Command::Start(minutes) => minutes as usize,
        // 分数は 1440 まで。
        Command::Pause => 10_001,
        Command::Resume => 10_002,
        Command::More => 10_003,
        Command::Stop => 10_004,
    }
}

/// 残りの時間と棒。
fn remaining(layout: &Layout, timer: &Timer, theme: &Theme) -> Vec<Div> {
    let now = Instant::now();
    let left = timer.left(now);
    let is_paused = matches!(timer, Timer::Paused { .. });
    let mut parts = Vec::new();
    if let Some(line) = layout.main {
        let text = timer::clock(left);
        let most = line.bounds.size.width / theme.face.width(&text, px(1.));
        let color = if is_paused { theme.muted } else { theme.text };
        let font = line.size.min(px(most));
        parts.extend(part::ticking(line.bounds, &text, font, color, theme));
    }
    if let Some(bar) = layout.bar {
        parts.push(Part::fill(bar, theme.track));
        let mut filled = bar;
        filled.size.width *= timer.share(now);
        parts.push(Part::fill(filled, theme.accent));
    }
    if let Some(line) = layout.note {
        let end = timer::end_of(left, today());
        let choices = match is_paused {
            true => [
                text::timer::paused().to_owned(),
                text::timer::paused_short().to_owned(),
            ],
            false => [text::timer::ends_at(&end), text::timer::until(&end)],
        };
        parts.extend(fitting(
            theme.face,
            line.bounds,
            &choices,
            line.size,
            theme.muted,
        ));
    }
    parts.into_iter().map(Part::draw).collect()
}

/// 時間になったときの文。
fn finished(layout: &Layout, timer: &Timer, theme: &Theme) -> Vec<Div> {
    let color = theme.on_accent;
    let main = layout.main.map(|line| {
        Part::text(
            line.bounds,
            Align::Center,
            text::timer::done(),
            line.size,
            color,
        )
        .weight(theme.strong)
    });
    let note = layout.note.zip(timer.done()).and_then(|(line, length)| {
        let choices = [text::timer::passed(&length), length];
        fitting(theme.face, line.bounds, &choices, line.size, color)
    });
    main.into_iter().chain(note).map(Part::draw).collect()
}

/// 今日の 0 時からたった時間。
fn today() -> Duration {
    let (time, left) = clock::now();
    let hours = u64::from(time.hour) * 60 + u64::from(time.minute);
    let seconds = hours * 60 + u64::from(time.second);
    // `left` は、次の秒までの時間。
    Duration::from_secs(seconds + 1).saturating_sub(left)
}

/// `choices` のうち、`bounds` の幅に入る最初の文。どれも入らなければ、最後の文を縮める。読めないほど
/// 小さくなるなら `None`。
pub fn fitting(
    face: Face,
    bounds: Bounds<Pixels>,
    choices: &[String],
    font: Pixels,
    color: Rgba,
) -> Option<Part> {
    let most = |text: &str| px(bounds.size.width / face.width(text, px(1.)));
    let text = choices.iter().find(|text| most(text) >= font);
    let text = text.or(choices.last())?;
    let font = font.min(most(text));
    (font >= part::MIN_TEXT).then(|| Part::text(bounds, Align::Center, text.clone(), font, color))
}

/// `button` に、`command` の絵と名前を描く。
fn face(
    button: Stateful<Div>,
    command: Command,
    bounds: Bounds<Pixels>,
    theme: &Theme,
) -> Stateful<Div> {
    let side = bounds.size.width.min(bounds.size.height);
    let (symbol, name) = match command {
        Command::Start(minutes) => {
            let parts = length(minutes, bounds.size, theme);
            return button.children(parts.into_iter().map(Part::draw));
        }
        Command::Pause => ('\u{F8AE}', text::timer::pause()),
        Command::Resume => ('\u{F5B0}', text::timer::resume()),
        Command::More => ('\u{E710}', text::timer::one_more()),
        Command::Stop => ('\u{E711}', text::timer::stop()),
    };
    let text = (side * 0.17).clamp(px(13.), px(18.));
    button
        .flex_col()
        .gap(side * 0.08)
        .child(glyph(symbol, (side * 0.3).min(px(34.)).round()))
        .child(
            div()
                .text_size(text)
                .line_height(text * 1.3)
                .text_color(theme.muted)
                .child(name),
        )
}

/// 大きさが `button` のボタンの中央に、「5 分」と書く。数字だけを大きくする。
fn length(minutes: u32, button: Size<Pixels>, theme: &Theme) -> Vec<Part> {
    let text = minutes.to_string();
    // 2桁までは、どのボタンの数字も同じ大きさにする。
    let digits = theme
        .face
        .width(&text, px(1.))
        .max(theme.face.width("00", px(1.)));
    // 数字の大きさに対する、単位の大きさと、間。
    const UNIT: f32 = 0.44;
    const GAP: f32 = 0.12;
    let name = text::timer::minute_unit();
    let whole = digits.as_f32() + GAP + UNIT * theme.face.width(name, px(1.)).as_f32();
    let font = (button.width * 0.86 / whole)
        .min(button.height * 0.42)
        .min(px(72.));
    let unit = (font * UNIT).max(part::MIN_TEXT);
    // 単位をこれより小さくできなければ、数字を縮める。
    let rest = (button.width - theme.face.width(name, unit)) / (digits.as_f32() + GAP);
    let font = font.min(rest).max(part::MIN_TEXT);
    let gap = font * GAP;
    let widths = [theme.face.width(&text, font), theme.face.width(name, unit)];
    let left = (button.width - widths[0] - gap - widths[1]) / 2.;
    if left < px(0.) {
        // それでも入らなければ、数字だけにする。
        let whole = Bounds::new(Point::default(), button);
        let number = Part::text(whole, Align::Center, text, font, theme.text);
        return vec![number.weight(theme.strong)];
    }
    let column =
        |left: Pixels, width: Pixels| Bounds::new(point(left, px(0.)), size(width, button.height));
    let mut below = column(left + widths[0] + gap, widths[1]);
    // 中央を下げるために、上を縮める。
    let shift = theme.face.baseline_shift(font, unit) * 2.;
    below.origin.y += shift;
    below.size.height -= shift;
    vec![
        Part::text(
            column(left, widths[0]),
            Align::Center,
            text,
            font,
            theme.text,
        )
        .weight(theme.strong),
        Part::text(below, Align::Center, name, unit, theme.muted),
    ]
}

/// タイマーのタイルが見えていないときに、`dock` の中央に重ねる札の場所。
pub fn notice(dock: Bounds<Pixels>) -> Bounds<Pixels> {
    let room = dock.size - size(MARGIN * 2., MARGIN * 2.);
    let plate = size(room.width.min(px(440.)), room.height.min(px(132.)));
    let shift = (dock.size - plate) / 2.;
    Bounds::new(dock.origin + point(shift.width, shift.height), plate)
}

/// 時間になったことを知らせる札。押すと止まる。
pub fn alarm(dock: Bounds<Pixels>, length: &str, theme: &Theme) -> Div {
    let plate = notice(dock);
    material::overlay(placed(plate), theme)
        .bg(theme.accent)
        .children(words(plate.size, length, theme).into_iter().map(Part::draw))
}

/// 大きさが `plate` の札に書く文。2行目は、入るときだけ書く。
fn words(plate: Size<Pixels>, length: &str, theme: &Theme) -> Vec<Part> {
    const NOTE: Pixels = px(17.);
    let inner = Bounds::new(Point::default(), plate).inset(px(8.));
    let Size { width, height } = inner.size;
    let main = (width * 0.24).min(height * 0.6);
    let main = main.clamp(part::MIN_TEXT, px(34.));
    let (line, below) = (main * 1.25, NOTE * 1.5);
    let has_note = height >= line + below;
    let used = line + if has_note { below } else { px(0.) };
    let top = inner.top() + (height - used) / 2.;
    let row =
        |top: Pixels, height: Pixels| Bounds::new(point(inner.left(), top), size(width, height));
    let color = theme.on_accent;
    let choices = [
        text::timer::passed_press(length),
        text::timer::press_to_stop().to_owned(),
    ];
    let note = has_note.then(|| fitting(theme.face, row(top + line, below), &choices, NOTE, color));
    // 文字の広いフォントでは、いちばん細い札に「時間です」が入らない。
    let titles = [
        text::timer::done().to_owned(),
        text::timer::time().to_owned(),
    ];
    let title = fitting(theme.face, row(top, line), &titles, main, color);
    let title = title.map(|title| title.weight(theme.strong));
    title.into_iter().chain(note.flatten()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::part::tests::{check, texts, themes};

    #[test]
    fn any_length_fits_in_the_button_it_starts() {
        for theme in themes() {
            for width in (64..300).step_by(7) {
                for height in (64..300).step_by(7) {
                    let button = size(px(width as f32), px(height as f32));
                    for minutes in [1, 25, 120, 1440] {
                        check(&length(minutes, button, &theme), button, &theme);
                    }
                }
            }
        }
    }

    #[test]
    fn notice_is_written_inside_the_plate_on_any_dock() {
        for theme in themes() {
            let written = |width: f32, height: f32| {
                let plate = notice(Bounds::new(Point::default(), size(px(width), px(height))));
                let parts = words(plate.size, "23 時間 59 分", &theme);
                check(&parts, plate.size, &theme);
                texts(&parts).len()
            };
            // 下の辺と左の辺の、ふつうの厚さと、いちばん薄いとき。
            assert_eq!(written(1920., 240.), 2);
            assert_eq!(written(240., 1200.), 2);
            assert_eq!(written(1920., 96.), 1);
            assert_eq!(written(172., 1200.), 2);
            assert_eq!(written(96., 1200.), 1);
        }
    }

    #[test]
    fn longest_text_that_fits_is_chosen() {
        let color = Theme::default().text;
        let choices = ["14:52 に終わります".to_owned(), "〜14:52".to_owned()];
        let text = |width: f32| {
            let bounds = Bounds::new(Point::default(), size(px(width), px(30.)));
            let part = fitting(Face::default(), bounds, &choices, px(24.), color)?;
            check(std::slice::from_ref(&part), bounds.size, &Theme::default());
            Some(texts(&[part])[0].to_owned())
        };
        assert_eq!(text(300.).unwrap(), choices[0]);
        assert_eq!(text(100.).unwrap(), choices[1]);
        assert_eq!(text(60.).unwrap(), choices[1], "縮めて入れる");
        assert_eq!(text(20.), None);
    }
}
