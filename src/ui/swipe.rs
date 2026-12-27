//! 追っている指かマウスの動きを、払った向きと長さに変える。ホイールの回りを、ページの数に変える。ウィンドウも
//! `App` も使わない。

use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use gpui::{Pixels, Point, Size, TouchEvent, TouchId, px};

use crate::config::{self, Edge};

/// 離したときの速さを、最後のどれだけの間の動きから出すか。
const RECENT: Duration = Duration::from_millis(100);

/// 払う向き。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    /// ドックの付いた辺に平行。ページを変える。
    Pages,
    /// ドックの付いた辺に垂直。ダッシュボードを開閉する。
    Dashboard,
    /// 音量の帯の上で左右。どの辺のドックでも同じ。
    Slider,
    /// 一覧の上で上下。どの辺のドックでも同じ。
    List,
}

/// 触れ始めた所にある、払うと動くもの。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Under {
    Nothing,
    /// 音量の帯。
    Slider,
    /// 送れる一覧。
    List,
}

impl Axis {
    /// `size` の画面の、この向きの長さ。
    pub fn length(self, edge: Edge, size: Size<Pixels>) -> Pixels {
        match (self, edge) {
            (Self::Pages, Edge::Bottom | Edge::Top)
            | (Self::Dashboard, Edge::Left | Edge::Right)
            | (Self::Slider, _) => size.width,
            (Self::Pages, Edge::Left | Edge::Right)
            | (Self::Dashboard, Edge::Bottom | Edge::Top)
            | (Self::List, _) => size.height,
        }
    }

    /// 指が `moved` だけ動いたときに、この向きに進む長さ。次のページか、開くほうが正。
    fn travel(self, edge: Edge, moved: Point<Pixels>) -> Pixels {
        match (self, edge) {
            (Self::Pages, Edge::Bottom | Edge::Top) => -moved.x,
            (Self::Pages, Edge::Left | Edge::Right) => -moved.y,
            (Self::Dashboard, Edge::Bottom) => -moved.y,
            (Self::Dashboard, Edge::Top) => moved.y,
            (Self::Dashboard, Edge::Left) => moved.x,
            (Self::Dashboard, Edge::Right) => -moved.x,
            (Self::Slider, _) => moved.x,
            (Self::List, _) => -moved.y,
        }
    }
}

/// 払っている指の、今の動き。長さと速さの正負は、`Axis::travel` と同じ。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Swipe {
    pub axis: Axis,
    /// 払い始めてから進んだ長さ。
    pub travel: Pixels,
    /// 1秒に進む長さ。
    pub speed: Pixels,
}

/// 追っている指か、ボタンを押したままのマウス。
#[derive(Debug)]
pub struct Finger {
    pub id: TouchId,
    edge: Edge,
    /// 触れ始めた画面で使える向き。
    allowed: config::Swipe,
    under: Under,
    /// これだけ動いたら、払い始めたとみなす長さ。
    slop: f64,
    start: Point<Pixels>,
    /// 払い始めたら、その向きと、長さを数え始める位置。離すまで変えない。
    swipe: Option<(Axis, Point<Pixels>)>,
    /// 最後の `RECENT` の間の位置。
    recent: VecDeque<(Instant, Point<Pixels>)>,
}

impl Finger {
    /// `touch` で触れ始めた指。
    pub fn new(
        touch: &TouchEvent,
        edge: Edge,
        allowed: config::Swipe,
        under: Under,
        slop: f64,
        now: Instant,
    ) -> Self {
        Self {
            id: touch.id,
            edge,
            allowed,
            under,
            slop,
            start: touch.position,
            swipe: None,
            recent: VecDeque::from([(now, touch.position)]),
        }
    }

    /// 動いたか、離れた通知を反映する。払っていないか、使えない向きに払っていれば `None`。
    pub fn follow(&mut self, touch: &TouchEvent, now: Instant) -> Option<Swipe> {
        let position = touch.position;
        self.recent.push_back((now, position));
        self.recent.retain(|&(at, _)| now - at <= RECENT);

        let moved = position - self.start;
        let distance = moved.magnitude();
        if self.swipe.is_none() && distance >= self.slop {
            let [pages, dashboard] =
                [Axis::Pages, Axis::Dashboard].map(|axis| axis.travel(self.edge, moved).abs());
            let is_sideways = moved.x.abs() >= moved.y.abs();
            let axis = match self.under {
                Under::Slider if is_sideways => Axis::Slider,
                Under::List if !is_sideways => Axis::List,
                _ if pages >= dashboard => Axis::Pages,
                _ => Axis::Dashboard,
            };
            // 触れ始めた位置から数えると、払い始めた瞬間に、境目の分だけ飛ぶ。
            self.swipe = Some((axis, self.start + moved * (self.slop / distance) as f32));
        }

        let (axis, origin) = self.swipe?;
        let allowed = match axis {
            Axis::Pages => self.allowed.pages,
            Axis::Dashboard => self.allowed.dashboard,
            Axis::Slider | Axis::List => true,
        };
        let &(_, before) = self.recent.front()?;
        // 画面の端の近くでは、通知がまとめて届き、時刻の差が 0 に近いことがある。届いた間隔ではなく
        // `RECENT` で割れば、短い動きを速い払いと間違えない。
        let speed = axis.travel(self.edge, position - before) / RECENT.as_secs_f32();
        allowed.then(|| Swipe {
            axis,
            travel: axis.travel(self.edge, position - origin),
            speed,
        })
    }
}

/// 続けて回したとき、次のページへ進むまで待つ時間。一気に回しても、いくつも飛ばさない。
const PAUSE: Duration = Duration::from_millis(200);

/// タッチパッドの、1目盛り分の長さ。
const NOTCH: Pixels = px(80.);

/// ホイールの回し方。どちらも、手前か右へ回すと負になる。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Turn {
    /// 目盛りの数。細かく回るものでは、1 より小さい。
    Notches(f32),
    /// タッチパッドで動かした長さ。
    Pixels(Pixels),
}

/// 回っている途中のホイール。
#[derive(Debug, Default)]
pub struct Wheel {
    /// 1目盛りに足りない分。
    rest: f32,
    /// 最後に回った時刻。
    last: Option<Instant>,
    /// 最後に進んだ時刻と、そのときの回り方が細かかったか。
    turned: Option<(Instant, bool)>,
}

impl Wheel {
    /// `turn` だけ回した。前のページなら -1、次のページなら 1。まだなら 0。
    pub fn turn(&mut self, turn: Turn, now: Instant) -> isize {
        let is_paused = self.last.is_none_or(|last| now - last >= PAUSE);
        self.last = Some(now);
        let (notches, is_fine) = match turn {
            Turn::Notches(notches) => (notches, notches.abs() < 0.99),
            Turn::Pixels(length) => (length / NOTCH, true),
        };
        let is_waiting = self.turned.is_some_and(|(at, was_fine)| match was_fine {
            // タッチパッドは、指を離しても、しばらく回り続ける。途切れるまで、次へ進まない。
            true => !is_paused,
            false => now - at < PAUSE,
        });
        if is_waiting {
            self.rest = 0.;
            return 0;
        }
        self.turned = None;
        if is_paused || self.rest * notches < 0. {
            self.rest = 0.;
        }
        self.rest += notches;
        if self.rest.abs() < 0.99 {
            return 0;
        }
        self.rest = 0.;
        self.turned = Some((now, is_fine));
        if notches < 0. { 1 } else { -1 }
    }
}

#[cfg(test)]
mod tests {
    use gpui::point;

    use super::{super::press::SLOP, *};

    const BOTH: config::Swipe = config::Swipe {
        pages: true,
        dashboard: true,
        wheel: true,
    };
    const START: (f32, f32) = (900., 600.);

    /// 触れ始めてからの時刻（ミリ秒）と、触れ始めた位置からの動き。
    type Path<'a> = &'a [(u64, (f32, f32))];

    /// `path` のとおりに動かして、最後の通知の結果を返す。
    fn follow(edge: Edge, allowed: config::Swipe, path: Path) -> Option<Swipe> {
        follow_from(Under::Nothing, edge, allowed, path)
    }

    fn follow_from(under: Under, edge: Edge, allowed: config::Swipe, path: Path) -> Option<Swipe> {
        let touch = |(x, y): (f32, f32)| TouchEvent {
            position: point(px(START.0 + x), px(START.1 + y)),
            ..Default::default()
        };
        let start = Instant::now();
        let mut finger = Finger::new(&touch((0., 0.)), edge, allowed, under, SLOP, start);
        path.iter().fold(None, |_, &(time, moved)| {
            finger.follow(&touch(moved), start + Duration::from_millis(time))
        })
    }

    #[test]
    fn tap_is_not_a_swipe_until_it_moves_20_px() {
        for moved in [(0., 0.), (19., 0.), (0., -19.), (-14., 14.)] {
            let swipe = follow(Edge::Bottom, BOTH, &[(8, moved), (16, moved)]);
            assert_eq!(swipe, None, "{moved:?}");
        }
        for moved in [(20., 0.), (0., -20.), (-15., 15.)] {
            let swipe = follow(Edge::Bottom, BOTH, &[(8, moved)]);
            assert!(swipe.is_some(), "{moved:?}");
        }
    }

    /// どの辺のドックでも、一覧の上の上下は一覧、左右は元のまま。
    #[test]
    fn up_and_down_on_a_list_scrolls_it_even_if_swipes_are_off() {
        let none = config::Swipe {
            pages: false,
            dashboard: false,
            wheel: false,
        };
        for edge in [Edge::Bottom, Edge::Top, Edge::Left, Edge::Right] {
            for allowed in [BOTH, none] {
                for (moved, sign) in [((10., -60.), 1.), ((10., 60.), -1.)] {
                    let swipe = follow_from(Under::List, edge, allowed, &[(50, moved)]).unwrap();
                    assert_eq!(swipe.axis, Axis::List, "{edge:?}");
                    assert_eq!(swipe.travel.signum(), sign, "{edge:?} {moved:?}");
                }
            }
            let sideways = follow_from(Under::List, edge, BOTH, &[(50, (60., 10.))]).unwrap();
            assert_ne!(sideways.axis, Axis::List, "{edge:?}");
        }
    }

    /// どの辺のドックでも、帯の上の左右は音量、上下は元のまま。
    #[test]
    fn sideways_on_a_slider_changes_the_volume_even_if_swipes_are_off() {
        let none = config::Swipe {
            pages: false,
            dashboard: false,
            wheel: false,
        };
        for edge in [Edge::Bottom, Edge::Top, Edge::Left, Edge::Right] {
            let slide = |allowed, path: Path| follow_from(Under::Slider, edge, allowed, path);
            for allowed in [BOTH, none] {
                for (moved, sign) in [((60., 10.), 1.), ((-60., 10.), -1.)] {
                    let swipe = slide(allowed, &[(50, moved)]).unwrap();
                    assert_eq!(swipe.axis, Axis::Slider, "{edge:?}");
                    assert_eq!(swipe.travel.signum(), sign, "{edge:?}");
                }
            }
            let down = slide(BOTH, &[(50, (10., 60.))]).unwrap();
            assert_ne!(down.axis, Axis::Slider, "{edge:?}");
            // なぞり始めたら、上下に動いても音量のまま。
            let bent = slide(BOTH, &[(50, (60., 0.)), (90, (60., 300.))]).unwrap();
            assert_eq!(bent.axis, Axis::Slider, "{edge:?}");
            assert_eq!(bent.travel, px(40.), "始めの 20 px は数えない");
        }
    }

    #[test]
    fn direction_depends_on_the_edge_of_the_dock() {
        use Axis::{Dashboard, Pages};
        // 左、右、上、下へ 100 px 払ったとき。正なら、次のページか、開くほう。
        for (edge, expected) in [
            (
                Edge::Bottom,
                [(Pages, 1.), (Pages, -1.), (Dashboard, 1.), (Dashboard, -1.)],
            ),
            (
                Edge::Top,
                [(Pages, 1.), (Pages, -1.), (Dashboard, -1.), (Dashboard, 1.)],
            ),
            (
                Edge::Left,
                [(Dashboard, -1.), (Dashboard, 1.), (Pages, 1.), (Pages, -1.)],
            ),
            (
                Edge::Right,
                [(Dashboard, 1.), (Dashboard, -1.), (Pages, 1.), (Pages, -1.)],
            ),
        ] {
            let paths = [(-100., 10.), (100., 10.), (10., -100.), (10., 100.)];
            for (moved, (axis, sign)) in paths.into_iter().zip(expected) {
                let swipe = follow(edge, BOTH, &[(50, moved)]).unwrap();
                assert_eq!(swipe.axis, axis, "{edge:?} {moved:?}");
                assert_eq!(swipe.travel.signum(), sign, "{edge:?} {moved:?}");
                assert_eq!(swipe.speed, px(1000. * sign), "{edge:?} {moved:?}");
            }
        }
    }

    #[test]
    fn direction_is_kept_until_the_finger_lifts() {
        let path = [(50, (-30., 5.)), (100, (-30., -300.))];
        let swipe = follow(Edge::Bottom, BOTH, &path).unwrap();
        assert_eq!(swipe.axis, Axis::Pages);
        assert!(swipe.travel < px(20.), "{swipe:?}");
    }

    #[test]
    fn swipe_begins_without_a_jump() {
        let travel = |x: f32| {
            let path = [(8, (-x, 0.))];
            follow(Edge::Bottom, BOTH, &path).unwrap().travel
        };
        assert_eq!(travel(20.), px(0.));
        assert_eq!(travel(60.), px(40.));
    }

    #[test]
    fn speed_comes_from_the_last_tenth_of_a_second() {
        let speed = |path| follow(Edge::Bottom, BOTH, path).unwrap().speed;
        let slowing = [(100, (-300., 0.)), (200, (-340., 0.)), (300, (-350., 0.))];
        assert_eq!(speed(&slowing), px(100.));
        let turning = [(200, (-300., 0.)), (300, (-250., 0.))];
        assert_eq!(speed(&turning), px(-500.));
        // 止めている間、通知が届くときも、届かないときもある。
        assert_eq!(speed(&[(100, (-300., 0.)), (400, (-300., 0.))]), px(0.));
    }

    /// 画面の端の近くでは、ゆっくりした動きも、通知がまとめて届く。
    #[test]
    fn notices_delivered_at_once_do_not_look_fast() {
        let speed = |x: f32| {
            let path = [(0, (-x / 2., 0.)), (1, (-x, 0.)), (2, (-x, 0.))];
            follow(Edge::Bottom, BOTH, &path).unwrap().speed
        };
        assert_eq!(speed(30.), px(300.));
        assert_eq!(speed(400.), px(4000.));
    }

    #[test]
    fn direction_turned_off_in_the_config_does_nothing() {
        let (sideways, up) = ([(50, (-300., 0.))], [(50, (0., -300.))]);
        let only_pages = config::Swipe {
            dashboard: false,
            ..BOTH
        };
        assert!(follow(Edge::Bottom, only_pages, &sideways).is_some());
        assert_eq!(follow(Edge::Bottom, only_pages, &up), None);
        // 左端のドックでは、上下がページになる。
        assert!(follow(Edge::Left, only_pages, &up).is_some());
        assert_eq!(follow(Edge::Left, only_pages, &sideways), None);

        let only_dashboard = config::Swipe {
            pages: false,
            ..BOTH
        };
        assert_eq!(follow(Edge::Bottom, only_dashboard, &sideways), None);
        assert!(follow(Edge::Bottom, only_dashboard, &up).is_some());
        // 切った向きに払い始めたら、途中で曲げても、開閉にはならない。
        let bent = [(50, (-30., 0.)), (100, (-30., -300.))];
        assert_eq!(follow(Edge::Bottom, only_dashboard, &bent), None);
    }

    /// `turns` を回して、進んだ時刻と向きを返す。時刻は、始めからのミリ秒。
    fn wheel(turns: impl IntoIterator<Item = (u64, Turn)>) -> Vec<(u64, isize)> {
        let (start, mut wheel) = (Instant::now(), Wheel::default());
        let turned = turns.into_iter().map(|(at, turn)| {
            let pages = wheel.turn(turn, start + Duration::from_millis(at));
            (at, pages)
        });
        turned.filter(|(_, pages)| *pages != 0).collect()
    }

    #[test]
    fn each_notch_turns_one_page() {
        let notches = |list: &[(u64, f32)]| {
            let turns = list
                .iter()
                .map(|&(at, notches)| (at, Turn::Notches(notches)));
            wheel(turns)
        };
        let expected = [(0, 1), (300, 1), (600, -1)];
        assert_eq!(notches(&[(0, -1.), (300, -1.), (600, 1.)]), expected);
        assert_eq!(notches(&[(0, -2.)]), [(0, 1)], "2目盛りがまとめて届いた");
        let quick: Vec<_> = (0..5).map(|step| (step * 50, -1.)).collect();
        assert_eq!(notches(&quick), [(0, 1), (200, 1)], "一気に回す");
        assert!(notches(&[(0, 0.), (300, 0.)]).is_empty(), "動かない設定");
    }

    #[test]
    fn smooth_wheel_turns_once_until_it_rests() {
        for parts in [8, 120] {
            let turn = Turn::Notches(-1. / parts as f32);
            // 0.01 秒ごとに回し続け、0.3 秒休んで、また回す。
            let first = (0..parts * 3).map(|step| (step * 10, turn));
            let later = (0..parts * 3).map(|step| (parts * 30 + 300 + step * 10, turn));
            let turned = wheel(first.chain(later));
            assert_eq!(turned.len(), 2, "{parts}: {turned:?}");
            assert!(turned[0].0 < parts * 10, "{parts}: 1目盛り分で進む");
        }
        // 少しずつ、間を空けて触れた分は、たまらない。
        let touched = (0..20).map(|step| (step * 1000, Turn::Notches(-0.5)));
        assert!(wheel(touched).is_empty());
    }

    #[test]
    fn touchpad_turns_one_page_however_long_it_coasts() {
        for coast in [0.2, 0.5, 1.] {
            // 0.15 秒払って、そのあとは惰性で弱くなる。
            let turns = (0..400).map(|step| {
                let time = step as f32 * 0.01;
                let length = match time < 0.15 {
                    true => 25.,
                    false => 25. * (-(time - 0.15) / coast).exp(),
                };
                (step * 10, Turn::Pixels(px(-length)))
            });
            let turns = turns.take_while(|(_, turn)| *turn != Turn::Pixels(px(0.)));
            assert_eq!(wheel(turns).len(), 1, "{coast}");
        }
        assert!(
            wheel([(0, Turn::Pixels(px(-40.)))]).is_empty(),
            "少し触れただけ"
        );
    }
}
