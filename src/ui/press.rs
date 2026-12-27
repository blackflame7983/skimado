//! 指の動きから、押しているボタンを決める。ウィンドウも `App` も使わない。

use gpui::{Pixels, Point, TouchEvent, TouchId, TouchPhase};

use crate::{platform::media::MediaCommand, widgets::timer};

/// 触れた位置からこれ以上動いた指は、タップではない。論理ピクセル。
///
/// 実際の指では、速いタップでも 9 px 転がった。14インチの 1920×1200 で約 3 mm になる。
pub const SLOP: f64 = 20.;

/// 指で押せるところ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    /// ページの中での、タイルの番号。
    pub tile: usize,
    /// タイルの中のどのボタンか。全体が1つのボタンなら `None`。
    pub piece: Option<Piece>,
}

/// タイルの中のボタン。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Piece {
    Media(MediaCommand),
    /// 音量のタイルの、上から数えた行の消音。
    Mute(usize),
    Timer(timer::Command),
    /// エージェントの行。`Agent::key` で見分ける。
    Agent(u64),
}

/// 追っている指。1本だけを追う。
#[derive(Debug, Default)]
pub struct Press(Option<Finger>);

#[derive(Debug)]
struct Finger {
    id: TouchId,
    start: Point<Pixels>,
    /// 今離せばタップになるところ。
    target: Option<Target>,
}

impl Press {
    pub fn target(&self) -> Option<Target> {
        self.0.as_ref()?.target
    }

    /// 追っている指があるか。押せるところに触れていない指も含む。
    pub fn is_active(&self) -> bool {
        self.0.is_some()
    }

    /// `touch` の指が触れ始めた位置。追っていない指か、触れ始めなら、今の位置。
    pub fn origin(&self, touch: &TouchEvent) -> Point<Pixels> {
        let finger = self.0.as_ref().filter(|finger| finger.id == touch.id);
        let finger = finger.filter(|_| touch.phase != TouchPhase::Started);
        finger.map_or(touch.position, |finger| finger.start)
    }

    /// 指の通知を反映し、GPUI に渡す通知に変える。追っていない指なら `None`。
    ///
    /// `primary` は、ほかに触れている指がないときに触れた指かどうか。`target` は、`origin` の位置に
    /// 今ある、押せるところ。別のページに変えるときは、`Press` を作り直す。
    pub fn update(
        &mut self,
        mut touch: TouchEvent,
        primary: bool,
        target: Option<Target>,
    ) -> Option<TouchEvent> {
        if touch.phase == TouchPhase::Started {
            // 追っている指があるのに primary なら、その指の終わりが届いていない。
            if self.0.is_some() && !primary {
                return None;
            }
            self.0 = Some(Finger {
                id: touch.id,
                start: touch.position,
                target,
            });
            return Some(touch);
        }

        let finger = self.0.as_mut().filter(|finger| finger.id == touch.id)?;
        if (touch.position - finger.start).magnitude() >= SLOP {
            finger.target = None;
        }
        if finger.target.is_some() {
            // GPUI は 8 px を超えて動くとタップをやめ、離した位置をクリックする。タップのうちは
            // 動いていないことにして、押していたボタンを確実に動かす。
            touch.position = finger.start;
        }
        if touch.phase == TouchPhase::Moved {
            return Some(touch);
        }
        if finger.target != target {
            // 押している間に、ボタンが別のものに変わった。
            finger.target = None;
        }
        if finger.target.is_none() {
            // Ended で終えると、GPUI は慣性スクロールを始めることがあり、その間のタップを1回捨てる。
            touch.phase = TouchPhase::Cancelled;
        }
        self.0 = None;
        Some(touch)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::tile::{
            self,
            tests::{DOCK, GAP, page},
        },
        *,
    };
    use TouchPhase::{Cancelled, Ended, Moved, Started};
    use gpui::{point, px};

    /// 左上にあるタイルの中。
    const TILE: (f32, f32) = (89., 65.);
    /// `TILE` にあるもの。
    const PRESSED: Option<Target> = Some(Target {
        tile: 1,
        piece: None,
    });
    /// タイルのない場所。
    const EMPTY: (f32, f32) = (960., 180.);

    const FIRST: u64 = 1;
    const SECOND: u64 = 2;
    const THIRD: u64 = 3;

    /// 右上と左上に、ボタンが1つずつあるページ。
    fn button_at(position: Point<Pixels>) -> Option<Target> {
        let corners = page(12, 2, &[[12, 1, 1, 1], [1, 1, 1, 1]]);
        let tile = tile::at(position, &corners, DOCK, GAP)?;
        Some(Target { tile, piece: None })
    }

    impl Press {
        /// 指の通知を送り、GPUI に渡す通知を返す。
        fn touch(
            &mut self,
            id: u64,
            primary: bool,
            phase: TouchPhase,
            (x, y): (f32, f32),
        ) -> Option<TouchEvent> {
            let touch = TouchEvent {
                id: TouchId(id),
                phase,
                position: point(px(x), px(y)),
                ..Default::default()
            };
            let target = button_at(self.origin(&touch));
            self.update(touch, primary, target)
        }

        /// 指の通知を送り、GPUI に渡す段階を返す。
        fn send(
            &mut self,
            id: u64,
            primary: bool,
            phase: TouchPhase,
            position: (f32, f32),
        ) -> Option<TouchPhase> {
            Some(self.touch(id, primary, phase, position)?.phase)
        }

        /// 1本だけで触れている指の通知。
        fn first(&mut self, phase: TouchPhase, position: (f32, f32)) -> Option<TouchPhase> {
            self.send(FIRST, true, phase, position)
        }
    }

    #[test]
    fn tile_is_pressed_until_the_finger_lifts() {
        let mut press = Press::default();
        assert_eq!(press.target(), None);
        assert_eq!(press.first(Started, TILE), Some(Started));
        assert_eq!(press.target(), PRESSED);
        assert_eq!(press.first(Moved, (108., 65.)), Some(Moved), "19 px の移動");
        assert_eq!(press.target(), PRESSED);
        assert_eq!(press.first(Ended, (108., 65.)), Some(Ended));
        assert_eq!(press.target(), None);
    }

    #[test]
    fn moving_20_px_stops_the_press_and_the_tap() {
        for position in [(109., 65.), (89., 45.), (101., 81.)] {
            let mut press = Press::default();
            press.first(Started, TILE);
            press.first(Moved, position);
            assert_eq!(press.target(), None);
            assert_eq!(press.first(Ended, position), Some(Cancelled));
        }
    }

    #[test]
    fn press_does_not_come_back_when_the_finger_returns() {
        let mut press = Press::default();
        press.first(Started, TILE);
        press.first(Moved, EMPTY);
        press.first(Moved, TILE);
        assert_eq!(press.target(), None);
        assert_eq!(press.first(Ended, TILE), Some(Cancelled));
    }

    #[test]
    fn lifting_away_from_the_start_is_not_a_tap() {
        let mut press = Press::default();
        press.first(Started, TILE);
        assert_eq!(press.first(Ended, EMPTY), Some(Cancelled));
    }

    #[test]
    fn tap_hits_the_pressed_tile_even_if_the_finger_slips_off_its_edge() {
        let (inside, outside) = ((160., 65.), (167., 65.));
        let mut press = Press::default();
        press.first(Started, inside);
        for phase in [Moved, Ended] {
            assert_eq!(press.target(), PRESSED);
            let touch = press.touch(FIRST, true, phase, outside);
            let touch = touch.expect("追っている指の通知");
            assert_eq!(touch.phase, phase);
            assert_eq!(touch.position, point(px(inside.0), px(inside.1)));
        }
    }

    #[test]
    fn tap_does_nothing_if_the_button_changes_before_the_finger_lifts() {
        let other = Some(Target {
            tile: 1,
            piece: Some(Piece::Mute(0)),
        });
        for target in [None, other] {
            let mut press = Press::default();
            press.first(Started, TILE);
            let touch = TouchEvent {
                id: TouchId(FIRST),
                phase: Ended,
                position: point(px(TILE.0), px(TILE.1)),
                ..Default::default()
            };
            let given = press.update(touch, true, target).map(|touch| touch.phase);
            assert_eq!(given, Some(Cancelled));
        }
    }

    #[test]
    fn finger_that_starts_outside_the_tiles_never_presses() {
        let mut press = Press::default();
        press.first(Started, EMPTY);
        assert_eq!(press.target(), None);
        press.first(Moved, TILE);
        assert_eq!(press.target(), None);
        assert_eq!(press.first(Ended, TILE), Some(Cancelled));
    }

    #[test]
    fn cancelled_touch_releases_the_press() {
        let mut press = Press::default();
        press.first(Started, TILE);
        assert_eq!(press.first(Cancelled, TILE), Some(Cancelled));
        assert_eq!(press.target(), None);
        assert_eq!(press.first(Ended, TILE), None, "中断のあとの通知");
    }

    #[test]
    fn later_fingers_are_ignored_while_the_first_one_touches() {
        let mut press = Press::default();
        press.first(Started, EMPTY);
        assert_eq!(press.send(SECOND, false, Started, TILE), None);
        assert_eq!(press.send(SECOND, false, Moved, EMPTY), None);
        assert_eq!(press.send(SECOND, false, Ended, TILE), None);
        assert_eq!(press.target(), None);
        assert_eq!(press.first(Ended, EMPTY), Some(Cancelled));
        assert_eq!(press.send(THIRD, true, Started, TILE), Some(Started));
        assert_eq!(press.target(), PRESSED);
    }

    #[test]
    fn next_tap_works_when_the_end_of_the_last_touch_is_lost() {
        let mut press = Press::default();
        press.first(Started, EMPTY);
        assert_eq!(press.send(SECOND, true, Started, TILE), Some(Started));
        assert_eq!(press.target(), PRESSED);
        assert_eq!(press.first(Ended, EMPTY), None, "前の指の、遅れた終わり");
        assert_eq!(press.send(SECOND, true, Ended, TILE), Some(Ended));
    }

    #[test]
    fn finger_that_started_elsewhere_is_ignored() {
        let mut press = Press::default();
        assert_eq!(press.first(Moved, TILE), None);
        assert_eq!(press.first(Ended, TILE), None);
        assert_eq!(press.target(), None);
    }

    /// ドックの外で別の指が触れていると、ドックに最初に触れた指でも primary にならない。
    #[test]
    fn first_finger_on_the_dock_works_while_another_window_is_touched() {
        let mut press = Press::default();
        assert_eq!(press.send(SECOND, false, Started, TILE), Some(Started));
        assert_eq!(press.send(SECOND, false, Ended, TILE), Some(Ended));
    }
}
