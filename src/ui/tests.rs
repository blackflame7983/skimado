//! 画面を出さない試験用のウィンドウに、マウス、指、ホイールの知らせを送る。

use std::{fs, iter, path::Path};

use async_channel::Receiver;
use gpui::{Modifiers, PlatformInput, TestAppContext, VisualTestContext};

use super::*;
use crate::{
    config::{self, Widget},
    picture::{mark_of, mark_of_all},
    platform::showing,
    test_dir::TestDir,
};

/// 左上の半分がボタンで、ほかは空いている、3ページのドックと、2ページのダッシュボード。
fn config(edge: &str) -> Config {
    let (grid, span) = match edge {
        "left" | "right" => ("{ columns = 2, rows = 12 }", "[2, 6]"),
        _ => ("{ columns = 12, rows = 2 }", "[6, 2]"),
    };
    let text = format!(
        r#"version = 1
[dock]
edge = "{edge}"
grid = {grid}
[[pages]]
id = "a"
[[pages.tiles]]
widget = "button"
pos = [1, 1]
span = {span}
label = "ボタン"
action = {{ type = "dashboard" }}
[[pages]]
id = "b"
[[pages]]
id = "c"
[[dashboard.pages]]
id = "d"
[[dashboard.pages]]
id = "e"
"#
    );
    config::parse(&text, Path::new("")).unwrap()
}

/// 1920×1200 のモニターに、厚さ 240 のドックを出した画面。
struct Screen<'a> {
    view: Entity<DockView>,
    events: Receiver<AppEvent>,
    cx: &'a mut VisualTestContext,
}

impl<'a> Screen<'a> {
    fn new(edge: &str, cx: &'a mut TestAppContext) -> Self {
        let (sender, events) = async_channel::unbounded();
        let (view, cx) = cx.add_window_view(|_, cx| DockView::new(sender, cx));
        cx.simulate_resize(size(px(1920.), px(1200.)));
        let config = config(edge);
        cx.update(|window, cx| {
            let thickness = DevicePixels((240. * window.scale_factor()) as i32);
            view.update(cx, |view, cx| {
                view.show(&config, window, cx);
                view.set_strip(config.dock.edge, thickness, window, cx);
                view.set_thickness(240, 172..=600);
            });
        });
        cx.run_until_parked();
        let mut screen = Self { view, events, cx };
        screen.sent();
        screen
    }

    /// 前に見てから、送られた知らせ。
    fn sent(&mut self) -> Vec<String> {
        let events = iter::from_fn(|| self.events.try_recv().ok());
        events.map(|event| format!("{event:?}")).collect()
    }

    /// ドックの、今のページの番号。
    fn page(&mut self) -> usize {
        let view = self.view.clone();
        self.cx.read(|cx| {
            let decks = view.read(cx).decks.as_ref().unwrap();
            decks.dock.read(cx).page().index()
        })
    }

    /// 何も押していない状態に戻っているか。
    fn is_free(&mut self) -> bool {
        let view = self.view.clone();
        self.cx.read(|cx| {
            let view = view.read(cx);
            let mut decks = view.decks.iter().flat_map(Decks::iter);
            view.finger.is_none()
                && !view.has_dragged
                && !view.live.read(cx).is_pressed()
                && decks.all(|deck| !deck.read(cx).is_dragged)
        })
    }

    fn act(&mut self, act: impl FnOnce(&mut DockView, &mut Window, &mut Context<DockView>)) {
        let view = self.view.clone();
        self.cx
            .update(|window, cx| view.update(cx, |view, cx| act(view, window, cx)));
        self.cx.run_until_parked();
    }

    fn press(&mut self, x: f32, y: f32) {
        let modifiers = Modifiers::default();
        self.cx
            .simulate_mouse_down(at(x, y), MouseButton::Left, modifiers);
    }

    /// `is_held` なら、左のボタンを押したまま動かす。
    fn glide(&mut self, x: f32, y: f32, is_held: bool) {
        let button = is_held.then_some(MouseButton::Left);
        self.cx
            .simulate_mouse_move(at(x, y), button, Modifiers::default());
    }

    fn release(&mut self, x: f32, y: f32) {
        let modifiers = Modifiers::default();
        self.cx
            .simulate_mouse_up(at(x, y), MouseButton::Left, modifiers);
    }

    /// `from` を押して、`to` まで引く。まだ離さない。
    fn pull(&mut self, from: (f32, f32), to: (f32, f32)) {
        self.press(from.0, from.1);
        for step in 1..=5 {
            let share = step as f32 / 5.;
            let x = from.0 + (to.0 - from.0) * share;
            self.glide(x, from.1 + (to.1 - from.1) * share, true);
        }
    }

    fn drag(&mut self, from: (f32, f32), to: (f32, f32)) {
        self.pull(from, to);
        self.release(to.0, to.1);
    }

    fn wheel(&mut self, delta: ScrollDelta) {
        self.cx.simulate_event(ScrollEvent {
            position: at(1500., 1100.),
            delta,
            ..Default::default()
        });
    }

    fn touch(&mut self, phase: TouchPhase, x: f32, y: f32) {
        let touch = TouchEvent {
            id: TouchId(5),
            phase,
            position: at(x, y),
            ..Default::default()
        };
        self.act(|view, window, cx| view.touch(touch, true, window, cx));
    }
}

fn at(x: f32, y: f32) -> Point<Pixels> {
    point(px(x), px(y))
}

#[gpui::test]
fn click_presses_the_button_and_drag_turns_the_page(cx: &mut TestAppContext) {
    let mut screen = Screen::new("bottom", cx);
    screen.press(300., 1100.);
    screen.release(304., 1100.);
    assert_eq!(screen.sent(), ["ToggleDashboard"], "4 px のずれはクリック");
    screen.drag((900., 1100.), (500., 1100.));
    assert_eq!(screen.page(), 1);
    assert!(screen.sent().is_empty(), "払ったボタンは押さない");
    screen.drag((900., 1100.), (900., 500.));
    assert_eq!(screen.sent(), ["DashboardSwiped(true)"]);
    assert!(screen.is_free());
}

/// 押してから離すまでに、1コマも描かれない。
#[gpui::test]
fn quick_click_leaves_nothing_behind(cx: &mut TestAppContext) {
    let mut screen = Screen::new("bottom", cx);
    let (position, modifiers) = (at(1500., 1100.), Modifiers::default());
    let button = MouseButton::Left;
    screen.cx.update(|window, cx| {
        let down = MouseDownEvent {
            button,
            position,
            modifiers,
            click_count: 1,
            first_mouse: false,
        };
        let up = MouseUpEvent {
            button,
            position,
            modifiers,
            click_count: 1,
        };
        window.dispatch_event(PlatformInput::MouseDown(down), cx);
        window.dispatch_event(PlatformInput::MouseUp(up), cx);
    });
    assert!(screen.is_free());
    screen.glide(900., 1100., false);
    screen.glide(900., 700., false);
    assert_eq!(screen.page(), 0);
    assert!(screen.sent().is_empty());
}

#[gpui::test]
fn drag_whose_end_is_lost_is_taken_back(cx: &mut TestAppContext) {
    let mut screen = Screen::new("bottom", cx);
    screen.pull((900., 1100.), (500., 1100.));
    screen.glide(200., 1000., false);
    assert_eq!(screen.page(), 0);
    // 次に離す知らせは、新しく押したもの。
    screen.press(300., 1100.);
    screen.release(300., 1100.);
    assert_eq!(screen.sent(), ["ToggleDashboard"]);
    assert!(screen.is_free());
}

#[gpui::test]
fn interrupted_drag_never_presses_the_button(cx: &mut TestAppContext) {
    let mut screen = Screen::new("bottom", cx);
    screen.pull((900., 1100.), (700., 1100.));
    screen.act(DockView::cancel_touch);
    screen.glide(690., 1100., true);
    screen.release(690., 1100.);
    assert!(screen.sent().is_empty());
    assert!(screen.is_free());
}

#[gpui::test]
fn finger_takes_over_from_the_mouse(cx: &mut TestAppContext) {
    let mut screen = Screen::new("bottom", cx);
    screen.pull((900., 1100.), (700., 1100.));
    screen.touch(TouchPhase::Started, 1500., 1100.);
    screen.glide(400., 1100., true);
    screen.release(400., 1100.);
    assert_eq!(screen.page(), 0, "マウスの続きは使わない");
    // 指が触れている間は、マウスを追わない。
    screen.drag((1700., 1100.), (1300., 1100.));
    assert_eq!(screen.page(), 0);
    screen.touch(TouchPhase::Ended, 1500., 1100.);
    assert!(screen.sent().is_empty());
}

#[gpui::test]
fn reloaded_config_ends_the_drag(cx: &mut TestAppContext) {
    let mut screen = Screen::new("bottom", cx);
    screen.pull((900., 1100.), (700., 1100.));
    let mut other = config("bottom");
    other.pages = config("left").pages;
    screen.act(|view, window, cx| view.show(&other, window, cx));
    screen.release(700., 1100.);
    assert!(screen.sent().is_empty());
    assert!(screen.is_free());
}

/// 上と左のドックでは、点が、厚さを変える縁の中にある。
#[gpui::test]
fn dots_are_clicked_on_every_edge(cx: &mut TestAppContext) {
    // 3つ並ぶうちの、最後の点。押せる所の中で、7 px ずれる。
    for (edge, from, to) in [
        ("bottom", (974., 1187.), (974., 1194.)),
        ("top", (974., 227.), (974., 234.)),
        ("left", (227., 614.), (234., 614.)),
        ("right", (1907., 614.), (1914., 614.)),
    ] {
        let mut screen = Screen::new(edge, cx);
        screen.drag(from, to);
        assert_eq!(screen.page(), 2, "{edge}");
        assert!(screen.sent().is_empty(), "{edge}: 厚さは変えない");
        assert!(screen.is_free(), "{edge}");
    }
}

#[gpui::test]
fn edge_is_pulled_by_the_mouse(cx: &mut TestAppContext) {
    let mut screen = Screen::new("bottom", cx);
    screen.drag((500., 964.), (500., 864.));
    let sent = screen.sent();
    assert_eq!(sent.first().unwrap(), "EdgeHeld");
    assert!(sent.last().unwrap().starts_with("EdgeReleased(Some(3"));
    assert_eq!(screen.page(), 0);
    assert!(screen.is_free());
}

#[gpui::test]
fn wheel_and_touchpad_turn_the_page_under_the_cursor(cx: &mut TestAppContext) {
    let mut screen = Screen::new("bottom", cx);
    let [_, rows] = wheel::notch();
    // 回しても動かない設定なら、知らせは届かない。
    let notch = rows.max(1) as f32;
    screen.wheel(ScrollDelta::Lines(point(0., -notch)));
    assert_eq!(screen.page(), 1);
    std::thread::sleep(Duration::from_millis(220));
    for _ in 0..5 {
        screen.wheel(ScrollDelta::Pixels(point(px(-30.), px(4.))));
    }
    assert_eq!(screen.page(), 2, "タッチパッドを、左へ払う");
    std::thread::sleep(Duration::from_millis(220));
    screen.act(|view, _, _| view.swipe.wheel = false);
    screen.wheel(ScrollDelta::Lines(point(0., notch)));
    assert_eq!(screen.page(), 2, "切ってある");
}

/// フォルダーの画像は、押すと次へ進む。1枚だけなら、押せない。
#[gpui::test]
fn click_turns_the_picture_of_a_folder(cx: &mut TestAppContext) {
    turn_pictures(&["1.svg"], &["1.svg", "1.svg"], cx);
    turn_pictures(&["1.svg", "2.svg"], &["1.svg", "2.svg", "1.svg"], cx);
}

/// `names` の入ったフォルダーを出し、1回ずつ押して、`seen` の順に出ることを確かめる。
fn turn_pictures(names: &[&str], seen: &[&str], cx: &mut TestAppContext) {
    let dir = TestDir::new("dock-pictures");
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"/>"#;
    for name in names {
        fs::write(dir.path().join(name), svg).unwrap();
    }
    let mut screen = Screen::new("bottom", cx);
    let text = format!(
        "version = 1\n[[pages]]\nid = \"a\"\n[[pages.tiles]]\nwidget = \"picture\"\n\
         pos = [1, 1]\nspan = [6, 2]\npath = '{}'",
        dir.path().display()
    );
    let config = config::parse(&text, Path::new("")).unwrap();
    let Widget::Picture(picture) = &config.pages.get(config.pages.id(0)).tiles[0].widget else {
        panic!("画像のタイルがない");
    };
    let click = |screen: &mut Screen| {
        let at = point(px(300.), px(1080.));
        screen.cx.simulate_click(at, Modifiers::default());
        screen.cx.run_until_parked();
    };
    let file = |screen: &mut Screen| {
        screen.view.read_with(screen.cx, |view, cx| {
            let dock = view.decks.as_ref().unwrap().dock.read(cx);
            let file = dock.pictures.file(picture).unwrap();
            file.file_name().unwrap().to_owned()
        })
    };
    let show = |screen: &mut Screen| {
        let view = screen.view.clone();
        screen
            .cx
            .update(|window, cx| view.update(cx, |view, cx| view.show(&config, window, cx)));
        screen.cx.run_until_parked();
    };
    show(&mut screen);
    for (index, name) in seen.iter().enumerate() {
        if index > 0 {
            click(&mut screen);
        }
        assert_eq!(file(&mut screen), *name, "{index} 回押したあと");
        // 設定画面の見本は、この印を見て、同じ画像を出す。
        let shown = showing::read(mark_of_all(picture));
        let expected = (names.len() > 1).then(|| mark_of(&dir.path().join(name)));
        assert_eq!(shown, expected, "{index} 回押したあとの印");
    }
}

/// 更新の札は、閉じるか、ボタンを押すまで出ている。
#[gpui::test]
fn update_plate_opens_the_settings_or_closes(cx: &mut TestAppContext) {
    let mut screen = Screen::new("bottom", cx);
    let layout = notice::Layout::fit(Bounds::new(
        point(px(0.), px(960.)),
        size(px(1920.), px(240.)),
    ));
    let plate = layout.plate;
    // 札の中を右へ探し、ボタンの上の点を見つける。
    let act = (0..plate.size.width.as_f32() as i32)
        .map(|x| point(plate.left() + px(x as f32), plate.center().y))
        .find(|at| layout.zone(*at) == Some(Zone::Act))
        .unwrap()
        + point(px(20.), px(0.));
    let close = point(plate.right() - px(30.), plate.center().y);
    let open = |screen: &mut Screen| {
        let view = screen.view.clone();
        screen.cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.offer_update(true, cx);
                // 出たばかりの札は、押しても何も起きない。
                view.update = view.update.map(|since| since - SUDDEN);
            });
        });
        screen.cx.run_until_parked();
        screen.sent();
    };
    let click = |screen: &mut Screen, at| {
        screen.cx.simulate_click(at, Modifiers::none());
        let is_shown = screen.cx.read(|cx| screen.view.read(cx).news().is_some());
        (screen.sent(), is_shown)
    };
    open(&mut screen);
    let closed = "UpdateClosed".to_owned();
    assert_eq!(click(&mut screen, close), (vec![closed.clone()], false));
    open(&mut screen);
    let sent = vec![closed, "OpenSettings(Some(Update))".to_owned()];
    assert_eq!(click(&mut screen, act), (sent, false));
}
