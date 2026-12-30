//! マウスと指の両方で、引いて動かす操作。GPUI の `on_drag` は、指では動かない。

use std::rc::Rc;

use gpui::{
    App, Context, HitboxBehavior, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, Styled as _, TouchDragEvent, TouchPhase, Window, canvas, px,
};

use super::view::Settings;

/// 引けるもの。番号は、どれも 0 から数える。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Held {
    /// 見本のタイル。
    Tile(usize),
    /// 見本のタイルの、大きさを変えるつまみ。
    Corner(usize),
    /// 見本の空いている所。`at` は、見本の左上から数えた位置。どのタイルも選んでいなければ、`is_fresh`。
    Blank { at: Point<Pixels>, is_fresh: bool },
    /// 選んだタイルの `item` 番目の項目の、`row` 番目の行。
    Row { item: usize, row: usize },
    /// 画像のタイルの、位置を決める欄の画像。
    Picture,
    /// ページのタブ。
    Tab(usize),
}

/// 引いている間の状態。離すまで、設定は変えない。
#[derive(Debug, Clone, Copy)]
pub struct Drag {
    pub held: Held,
    /// 引いているのは、マウスでなく指か。
    pub is_finger: bool,
    start: Point<Pixels>,
    now: Point<Pixels>,
}

impl Drag {
    /// 押しただけで動いてしまう長さ。
    const SLOP: Pixels = px(4.);

    pub fn new(held: Held, is_finger: bool, start: Point<Pixels>) -> Self {
        Self {
            held,
            is_finger,
            start,
            now: start,
        }
    }

    pub fn to(&mut self, position: Point<Pixels>) {
        self.now = position;
    }

    /// 今の、マウスか指の位置。
    pub fn position(&self) -> Point<Pixels> {
        self.now
    }

    /// 引いた長さ。
    pub fn travel(&self) -> Point<Pixels> {
        let travel = self.now - self.start;
        match travel.magnitude() < Self::SLOP.into() {
            true => Point::default(),
            false => travel,
        }
    }
}

/// 親の全体に敷いて、引く操作を受け取る層。
///
/// `find` は、層の左上から数えた位置にあるもの。指なら、最後の値が `true`。何もない所から始めた指は、スクロールになる。
pub fn layer(
    find: impl Fn(&Settings, Point<Pixels>, &Window, bool) -> Option<Held> + 'static,
    cx: &Context<Settings>,
) -> impl IntoElement {
    let settings = cx.entity();
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hitbox, window, _| {
            // 押した所にあるものと、層の左上から数えた位置。
            let find = Rc::new({
                let settings = settings.clone();
                move |is_finger, position: Point<Pixels>, window: &Window, cx: &App| {
                    let at = position - bounds.origin;
                    let is_ours = hitbox.is_hovered(window);
                    let held = is_ours.then(|| find(settings.read(cx), at, window, is_finger));
                    Some((held.flatten()?, at))
                }
            });
            // 押したものを引き始める。何もなければ `false`。
            let hold = Rc::new({
                let settings = settings.clone();
                let find = find.clone();
                move |is_finger, position: Point<Pixels>, window: &mut Window, cx: &mut App| {
                    let found = find(is_finger, position, window, cx);
                    if let Some((held, _)) = found {
                        settings.update(cx, |settings, cx| {
                            settings.hold(Drag::new(held, is_finger, position), window, cx);
                        });
                    }
                    found.is_some()
                }
            });
            window.on_mouse_event({
                let settings = settings.clone();
                let hold = hold.clone();
                move |event: &MouseDownEvent, phase, window, cx| {
                    if phase.capture() && event.click_count == 1 {
                        settings.update(cx, |settings, _| settings.boards.tapped = None);
                    }
                    if phase.bubble()
                        && event.button == MouseButton::Right
                        && let Some((held, at)) = find(false, event.position, window, cx)
                    {
                        cx.stop_propagation();
                        settings
                            .update(cx, |settings, cx| settings.open_menu(held, at, window, cx));
                    }
                    let is_ours = phase.bubble() && event.button == MouseButton::Left;
                    if is_ours && hold(false, event.position, window, cx) {
                        cx.stop_propagation();
                        settings.update(cx, |settings, cx| match event.click_count {
                            1 => {
                                settings.boards.tapped = settings.boards.drag.map(|drag| drag.held)
                            }
                            2 => settings.open_held(window, cx),
                            _ => {}
                        });
                    }
                }
            });
            window.on_mouse_event({
                let settings = settings.clone();
                move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase.capture() {
                        // 離した知らせは、届かないことがある。
                        let is_held = event.pressed_button == Some(MouseButton::Left);
                        settings.update(cx, |settings, cx| {
                            settings.pull(false, is_held.then_some(event.position), cx);
                        });
                    }
                }
            });
            window.on_mouse_event({
                let settings = settings.clone();
                move |event: &MouseUpEvent, phase, window, cx| {
                    if phase.capture() && event.button == MouseButton::Left {
                        settings.update(cx, |settings, cx| settings.release(false, window, cx));
                    }
                }
            });
            window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                if !phase.bubble() {
                    return;
                }
                match event.phase {
                    TouchPhase::Started => {
                        if !window.default_prevented()
                            && hold(true, event.start_position, window, cx)
                        {
                            // この指を、タップやスクロールにしない。
                            window.prevent_default();
                        }
                    }
                    TouchPhase::Moved => settings.update(cx, |settings, cx| {
                        settings.pull(true, Some(event.position), cx);
                    }),
                    TouchPhase::Ended => {
                        settings.update(cx, |settings, cx| settings.release(true, window, cx));
                    }
                    TouchPhase::Cancelled => {
                        settings.update(cx, |settings, cx| settings.pull(true, None, cx));
                    }
                }
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}
