//! 画面に触れた指の動きを、GPUI に渡す形に直す。GPUI は、これをタップ、スクロール、つまみの移動に変える。
//!
//! `gpui-kit` のつまみは、触れただけで指を受け取り、縦に動かしてもスクロールさせない。
//! スクロールのつもりで値を変えないように、つまみに触れた指は、向きがわかってから渡す。

use std::time::{Duration, Instant};

use gpui::{Bounds, Pixels, Point, ScrollHandle, TouchEvent, TouchId, TouchPhase, point, px};

/// 向きを決めるまでに動く長さ。GPUI がスクロールを始める長さと同じ。
const SLOP: f64 = 8.;

/// どの部品もない所。
const NOWHERE: Point<Pixels> = point(px(-1.), px(-1.));

/// `scroll` の、画面に出る位置。端を越えた分は、GPUI が描くときに捨てる。
pub fn shown_offset(scroll: &ScrollHandle) -> Point<Pixels> {
    let (offset, end) = (scroll.offset(), scroll.max_offset());
    point(offset.x.max(-end.x), offset.y.max(-end.y)).min(&Point::default())
}

/// スクロールする所が動いて見えるかを、描くたびに位置を比べて調べる。
#[derive(Default)]
pub struct Motion {
    last: Vec<Point<Pixels>>,
    moved_at: Option<Instant>,
}

impl Motion {
    /// 最後に動いてから、止まったとみなすまでの時間。
    const REST: Duration = Duration::from_millis(100);

    /// `now` に描くコマでの、スクロールの位置。
    pub fn follow(&mut self, offsets: Vec<Point<Pixels>>, now: Instant) {
        // 1画素に満たない動きは、たまるまで数えない。
        let has_moved =
            |(last, offset): (&Point<Pixels>, &Point<Pixels>)| (*offset - *last).magnitude() >= 0.5;
        if self.last.len() != offsets.len() {
            self.last = offsets;
        } else if self.last.iter().zip(&offsets).any(has_moved) {
            self.last = offsets;
            self.moved_at = Some(now);
        }
    }

    /// 惰性が残っていても、止まって見えるか。
    pub fn is_still(&self, now: Instant) -> bool {
        self.moved_at.is_none_or(|at| now - at > Self::REST)
    }
}

#[derive(Default)]
pub struct Finger {
    /// 最初に触れた指。ほかの指は使わない。
    id: Option<TouchId>,
    /// つまみへの触れ始め。向きがわかるまで、渡さずに持つ。
    held: Option<Held>,
    /// 渡す位置を、左へずらす長さ。
    shift: Pixels,
}

struct Held {
    start: TouchEvent,
    knob: Bounds<Pixels>,
}

impl Finger {
    /// `touch` の代わりに、順に GPUI に渡すもの。`knob` は、その位置にあるつまみ。`is_still` は、
    /// `Motion::is_still`。
    pub fn follow(
        &mut self,
        touch: TouchEvent,
        is_primary: bool,
        knob: Option<Bounds<Pixels>>,
        is_still: bool,
    ) -> Vec<TouchEvent> {
        let events = match touch.phase {
            TouchPhase::Started if is_primary => {
                // 前の指の終わりが届いていなければ、ここで中断する。
                let cancelled = TouchEvent {
                    phase: TouchPhase::Cancelled,
                    ..touch.clone()
                };
                *self = Self {
                    id: Some(touch.id),
                    ..Self::default()
                };
                let mut events = vec![cancelled];
                if is_still {
                    // GPUI は、払ったあとの惰性が残っている間に触れた指を、タップにしない。端に
                    // 着くと、止まって見えるのに惰性だけが残る。何もない所に触れて、先に捨てる。
                    events.extend([TouchPhase::Started, TouchPhase::Cancelled].map(|phase| {
                        TouchEvent {
                            phase,
                            position: NOWHERE,
                            ..touch.clone()
                        }
                    }));
                }
                match knob {
                    Some(knob) => self.held = Some(Held { start: touch, knob }),
                    None => events.push(touch),
                }
                events
            }
            _ if self.id != Some(touch.id) => Vec::new(),
            TouchPhase::Started | TouchPhase::Moved => match self.held.take() {
                Some(held) => self.decide(held, touch),
                None => vec![touch],
            },
            TouchPhase::Ended => {
                self.id = None;
                let start = self.held.take().map(|held| held.start);
                start.into_iter().chain([touch]).collect()
            }
            TouchPhase::Cancelled => {
                self.id = None;
                self.held = None;
                vec![touch]
            }
        };
        let give = |mut event: TouchEvent| {
            // 番号をそろえると、前の指を中断できる。
            event.id = TouchId::default();
            event.position.x -= self.shift;
            event
        };
        events.into_iter().map(give).collect()
    }

    /// つまみに触れた指が、つまみを動かすのか、スクロールするのかを決める。
    fn decide(&mut self, held: Held, touch: TouchEvent) -> Vec<TouchEvent> {
        let moved = touch.position - held.start.position;
        if moved.magnitude() <= SLOP {
            self.held = Some(held);
            return Vec::new();
        }
        if moved.y.abs() > moved.x.abs() {
            // つまみの左の、何もない所に触れたことにする。
            self.shift = held.start.position.x - held.knob.left() + px(1.);
        }
        vec![held.start, touch]
    }
}

#[cfg(test)]
mod tests {
    use TouchPhase::{Cancelled, Ended, Moved, Started};
    use gpui::{point, size};

    use super::*;

    /// 指の動きを順に渡したときに、GPUI に届くもの。つまみは、左の端が 100、幅が 150。
    fn given(moves: &[(u64, TouchPhase, f32, f32)], on_knob: bool) -> Vec<(TouchPhase, f32, f32)> {
        given_while(false, moves, on_knob)
    }

    fn given_while(
        is_still: bool,
        moves: &[(u64, TouchPhase, f32, f32)],
        on_knob: bool,
    ) -> Vec<(TouchPhase, f32, f32)> {
        let knob = Bounds::new(point(px(100.), px(0.)), size(px(150.), px(40.)));
        let mut finger = Finger::default();
        let follow = |&(id, phase, x, y): &(u64, TouchPhase, f32, f32)| {
            let touch = TouchEvent {
                id: TouchId(id),
                phase,
                position: point(px(x), px(y)),
                ..Default::default()
            };
            finger.follow(touch, id == 1, on_knob.then_some(knob), is_still)
        };
        let events = moves.iter().flat_map(follow);
        events
            .map(|event| {
                assert_eq!(event.id, TouchId::default());
                let position = event.position.map(f32::from);
                (event.phase, position.x, position.y)
            })
            .collect()
    }

    #[test]
    fn finger_off_the_knobs_is_passed_as_it_is() {
        let moves = [
            (1, Started, 50., 20.),
            (2, Started, 60., 20.),
            (1, Moved, 50., 21.),
            (2, Moved, 60., 90.),
            (2, Ended, 60., 90.),
            (1, Ended, 50., 21.),
            (1, Moved, 50., 22.),
        ];
        let expected = [
            (Cancelled, 50., 20.),
            (Started, 50., 20.),
            (Moved, 50., 21.),
            (Ended, 50., 21.),
        ];
        assert_eq!(given(&moves, false), expected);
    }

    #[test]
    fn knob_moves_only_after_the_finger_goes_sideways_or_taps() {
        let start = (1, Started, 200., 20.);
        let cancelled = (Cancelled, 200., 20.);
        assert_eq!(given(&[start, (1, Moved, 206., 24.)], true), [cancelled]);
        assert_eq!(
            given(&[start, (1, Moved, 206., 24.), (1, Moved, 209., 24.)], true),
            [cancelled, (Started, 200., 20.), (Moved, 209., 24.)]
        );
        assert_eq!(
            given(&[start, (1, Ended, 200., 20.)], true),
            [cancelled, (Started, 200., 20.), (Ended, 200., 20.)]
        );
    }

    #[test]
    fn vertical_drag_on_a_knob_scrolls_from_beside_it() {
        let moves = [
            (1, Started, 200., 20.),
            (1, Moved, 202., 30.),
            (1, Moved, 230., 60.),
            (1, Ended, 230., 60.),
        ];
        let expected = [
            (Cancelled, 200., 20.),
            (Started, 99., 20.),
            (Moved, 101., 30.),
            (Moved, 129., 60.),
            (Ended, 129., 60.),
        ];
        assert_eq!(given(&moves, true), expected);
    }

    #[test]
    fn scroll_is_still_soon_after_the_last_visible_step() {
        let start = Instant::now();
        let at = |time| start + Duration::from_millis(time);
        let mut motion = Motion::default();
        assert!(motion.is_still(at(0)));
        for (time, page, tabs, expected) in [
            (0, 0., 0., true),
            (16, -30., 0., false),
            (32, -30., 0., false),
            // ページは端に着いて、タブだけが動いている。
            (110, -30., -9., false),
            (220, -30., -9.3, true),
            // 遅い動きも、たまれば数える。
            (240, -30., -9.6, false),
        ] {
            let offsets = vec![point(px(0.), px(page)), point(px(tabs), px(0.))];
            motion.follow(offsets, at(time));
            assert_eq!(motion.is_still(at(time)), expected, "{time}");
        }
        assert!(motion.is_still(at(400)));
        // 一覧を開くと、位置の数が変わる。
        motion.follow(vec![point(px(0.), px(-500.))], at(420));
        assert!(motion.is_still(at(420)));
    }

    #[test]
    fn leftover_fling_is_dropped_before_the_finger_when_nothing_moves() {
        let moves = [(1, Started, 200., 20.), (1, Ended, 200., 20.)];
        let expected = [
            (Cancelled, 200., 20.),
            (Started, -1., -1.),
            (Cancelled, -1., -1.),
            (Started, 200., 20.),
            (Ended, 200., 20.),
        ];
        for on_knob in [false, true] {
            assert_eq!(given_while(true, &moves, on_knob), expected);
        }
    }

    /// 触れたことにして中断すると、つまみが動いてしまう。
    #[test]
    fn cancelled_finger_never_touches_the_knob() {
        let moves = [(1, Started, 200., 20.), (1, Cancelled, 200., 20.)];
        let expected = [(Cancelled, 200., 20.), (Cancelled, 200., 20.)];
        assert_eq!(given(&moves, true), expected);
    }
}
