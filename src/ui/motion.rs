//! ダッシュボードの板が出入りする動きと、ページが横へ動く動き。時刻は引数で受け取る。

use std::{f32::consts::TAU, time::Instant};

use gpui::{Pixels, SpringConfig, SpringState, px};

use crate::config::Animation;

/// 残りがこの割合になったら、止まったとみなす。1920×1200 のモニターで 1〜2 px。
const EPSILON: f32 = 0.001;

/// 1秒にこれ以上進む速さで離した指は、その向きへ払ったとみなす。
///
/// 実際の指で払った記録では、止めてから離したものを除いて 1800〜3500 px だった。
const FLICK: Pixels = px(400.);

/// 遅く動かして離しても、ここまで進んでいれば、次の位置へ進む。
///
/// 実際の指の記録には、360 px ほど払ってから、止めて離したものがある。
const FAR: Pixels = px(240.);

/// 一覧を払ったときに、離したときの速さで、何秒分先まで進むか。
const REACH: f32 = 0.25;

/// 0、1、2… と並ぶ位置のどれかに止まる動き。
///
/// 板は、閉じていれば 0、開いていれば 1。ページは、先頭から数えた番号。
#[derive(Debug, Default)]
pub struct Motion {
    /// 止まっているか、向かっている先。
    target: usize,
    /// 弾む間は、行き過ぎる。
    state: SpringState,
    /// 動いている間だけある。
    run: Option<Run>,
}

#[derive(Debug)]
enum Run {
    /// 指で持っている。
    Held(Grip),
    /// 次のコマで着く。
    Jump,
    Spring {
        config: SpringConfig,
        /// 前のコマの時刻。最初のコマが遅れても途中から始まらないように、描くまでは `None`。
        last: Option<Instant>,
    },
}

/// 指での持ち方。
#[derive(Debug, Clone, Copy)]
struct Grip {
    /// 持つ前に向かっていた先。
    from: usize,
    /// いちばん先の、止まれる位置。
    last: usize,
    /// 次の位置までの長さ。
    length: Pixels,
    /// 指の `travel` が 0 のときに当たる位置。
    start: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    /// 止まっているか、指を待っている。
    Still,
    /// 次のコマが要る。
    Moving,
    /// このコマで着いた。
    Arrived,
}

impl Motion {
    /// `target` に止まっている。
    pub fn at(target: usize) -> Self {
        Self {
            target,
            state: SpringState {
                position: target as f32,
                velocity: 0.,
            },
            run: None,
        }
    }

    pub fn position(&self) -> f32 {
        self.state.position
    }

    pub fn target(&self) -> usize {
        self.target
    }

    /// 今の位置に、いちばん近い、止まれる位置。
    pub fn nearest(&self) -> usize {
        self.state.position.round() as usize
    }

    /// 動いているか、指で持っている。
    pub fn is_moving(&self) -> bool {
        self.run.is_some()
    }

    pub fn is_held(&self) -> bool {
        matches!(self.run, Some(Run::Held(_)))
    }

    /// `target` へ動かし始める。動いている途中なら、今の位置と速さから向きを変える。
    pub fn turn(&mut self, target: usize, animation: Animation) {
        if self.target == target {
            return;
        }
        let last = match self.run {
            Some(Run::Spring { last, .. }) => last,
            _ => None,
        };
        self.head(target, animation, last);
    }

    /// 指で持つ。離すまでは、指が進んだ分だけ動き、端で止まる。
    ///
    /// `from` は、`put_back` で戻る先。`last` はいちばん先の位置、`length` は次の位置までの長さ。
    /// 弾んで行き過ぎている間に持てば、端に合わせる。
    pub fn grab(&mut self, from: usize, last: usize, length: Pixels) {
        let position = self.state.position.clamp(0., last as f32);
        self.state = SpringState {
            position,
            velocity: 0.,
        };
        self.run = Some(Run::Held(Grip {
            from,
            last,
            length,
            start: position,
        }));
    }

    /// 持ってから指が `travel` 進んだ所へ動かす。端より先へは動かさない。
    pub fn drag(&mut self, travel: Pixels) {
        let Some(Run::Held(grip)) = &mut self.run else {
            return;
        };
        let moved = travel / grip.length;
        self.state.position = (grip.start + moved).clamp(0., grip.last as f32);
        // 端で止まっている間に進んだ分は、数えない。指を戻し始めると、すぐに動く。
        grip.start = self.state.position - moved;
    }

    /// 1秒に `speed` 進む指から離し、止まる先を決める。
    pub fn release(&mut self, speed: Pixels, animation: Animation, now: Instant) {
        let Some(Run::Held(grip)) = self.run else {
            return;
        };
        let (position, from) = (self.state.position, grip.from as f32);
        let target = if speed.abs() < FLICK {
            let moved = position - from;
            let far = (FAR / grip.length).min(0.5);
            let passed = (moved.abs() + 1. - far).floor();
            from + passed * moved.signum()
        } else if speed > px(0.) {
            position.ceil()
        } else {
            position.floor()
        };
        self.state.velocity = self.inward(speed / grip.length, grip.last);
        self.head(
            target.clamp(0., grip.last as f32) as usize,
            animation,
            Some(now),
        );
    }

    /// 端から外へ向かう `speed` を捨てる。`last` は、いちばん先の位置。
    fn inward(&self, speed: f32, last: usize) -> f32 {
        let position = self.state.position;
        let min = if position <= 0. { 0. } else { f32::MIN };
        let max = if position >= last as f32 {
            0.
        } else {
            f32::MAX
        };
        speed.clamp(min, max)
    }

    /// 1秒に `speed` 進む指から離し、その勢いで進んだ先の、いちばん近い位置で止める。
    pub fn throw(&mut self, speed: Pixels, now: Instant) {
        let Some(Run::Held(grip)) = self.run else {
            return;
        };
        let speed = speed / grip.length;
        let target = (self.state.position + speed * REACH).round();
        self.state.velocity = self.inward(speed, grip.last);
        self.head(
            target.clamp(0., grip.last as f32) as usize,
            Animation::Slide,
            Some(now),
        );
    }

    /// 指が中断したので、持つ前に向かっていた先へ戻す。
    pub fn put_back(&mut self, animation: Animation, now: Instant) {
        if let Some(Run::Held(grip)) = self.run {
            self.state.velocity = 0.;
            self.head(grip.from, animation, Some(now));
        }
    }

    fn head(&mut self, target: usize, animation: Animation, last: Option<Instant>) {
        self.target = target;
        let gap = target as f32 - self.state.position;
        let config = match animation {
            Animation::Bounce if gap > 0. => spring(0.34, 0.7),
            Animation::Slide | Animation::Bounce => spring(0.28, 1.),
            Animation::None => {
                self.run = Some(Run::Jump);
                return;
            }
        };
        // 速く払うほど早く着くが、弾まないばねが行き過ぎる速さまでは出さない。
        let (frequency, _) = config.canonical();
        if self.state.velocity * gap > 0. && self.state.velocity.abs() > frequency * gap.abs() {
            self.state.velocity = frequency * gap;
        }
        self.run = Some(Run::Spring { config, last });
    }

    /// `now` に描くコマまで進める。
    pub fn advance(&mut self, now: Instant) -> Progress {
        let target = self.target as f32;
        match &mut self.run {
            None | Some(Run::Held(_)) => return Progress::Still,
            Some(Run::Jump) => {}
            Some(Run::Spring { config, last }) => {
                let last = last.replace(now).unwrap_or(now);
                let next = config.step(self.state, target, (now - last).as_secs_f32());
                // 行き過ぎて戻ったら、そこで止める。次の揺れは 2 px ほどで、弾んでは見えず、板の先に
                // 下のウィンドウがのぞくだけになる。
                let came_back = self.state.position > target && next.position <= target;
                if !came_back && !config.is_settled(next, target, EPSILON) {
                    self.state = next;
                    return Progress::Moving;
                }
            }
        }
        *self = Self::at(self.target);
        Progress::Arrived
    }
}

/// 弾みがなければ `period` 秒で1往復するばね。`damping` が 1 以上なら、行き過ぎない。
fn spring(period: f32, damping: f32) -> SpringConfig {
    let frequency = TAU / period;
    SpringConfig::new(frequency * frequency, 2. * damping * frequency, 1.)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// 60 Hz と 165 Hz のモニターの、コマの間隔。ミリ秒。
    const INTERVALS: [u64; 2] = [16, 6];

    /// 描いたコマの、時刻（ミリ秒）と位置。
    type Frames = Vec<(u64, f32)>;

    impl Motion {
        /// 止まるか、`end` になるまで、`interval` ごとに描く。
        fn play(&mut self, start: Instant, times: std::ops::Range<u64>, interval: u64) -> Frames {
            let mut frames = Frames::new();
            for time in times.step_by(interval as usize) {
                let progress = self.advance(start + Duration::from_millis(time));
                frames.push((time, self.position()));
                if progress != Progress::Moving {
                    assert_eq!(progress, Progress::Arrived);
                    break;
                }
            }
            frames
        }
    }

    /// `interval` ごとに描いて、開き終わるまで。
    fn opening(animation: Animation, interval: u64) -> Frames {
        let mut motion = Motion::default();
        motion.turn(1, animation);
        motion.play(Instant::now(), 0..2000, interval)
    }

    fn closing(animation: Animation, interval: u64) -> Frames {
        let mut motion = Motion::at(1);
        motion.turn(0, animation);
        motion.play(Instant::now(), 0..2000, interval)
    }

    #[test]
    fn thrown_list_goes_on_by_its_speed_and_stops_at_a_row() {
        const ROW: Pixels = px(60.);
        for (travel, speed, expected) in [
            (20., 0., 2),
            (40., 0., 3),
            (30., 1200., 8),
            (30., -300., 1),
            (0., 90_000., 20),
            (0., -90_000., 0),
        ] {
            let mut motion = Motion::at(2);
            motion.grab(2, 20, ROW);
            motion.drag(px(travel));
            motion.throw(px(speed), Instant::now());
            assert_eq!(motion.target(), expected, "{travel} {speed}");
            assert!(!motion.is_held());
        }
    }

    #[test]
    fn slide_slows_down_to_the_end_without_passing_it() {
        for interval in INTERVALS {
            let opening = opening(Animation::Slide, interval);
            assert!(opening.is_sorted_by(|a, b| a.1 <= b.1), "{opening:?}");
            assert_eq!(opening.last().unwrap().1, 1.);
            let most = opening.iter().find(|frame| frame.1 >= 0.9).unwrap().0;
            assert!((150..=220).contains(&most), "9 割まで {most} ms");

            for animation in [Animation::Slide, Animation::Bounce] {
                let closing = closing(animation, interval);
                assert!(closing.is_sorted_by(|a, b| a.1 >= b.1), "{closing:?}");
                assert_eq!(closing.last().unwrap().1, 0.);
            }
        }
    }

    #[test]
    fn bounce_passes_the_end_a_little_and_comes_back() {
        for interval in INTERVALS {
            let opening = opening(Animation::Bounce, interval);
            let top = opening.iter().map(|frame| frame.1).fold(0., f32::max);
            assert!((1.03..=1.06).contains(&top), "{top}");
            assert_eq!(opening.last().unwrap().1, 1.);
            let mut covered = opening.iter().skip_while(|frame| frame.1 < 1.);
            assert!(covered.all(|frame| frame.1 >= 1.), "{opening:?}");
        }
    }

    #[test]
    fn every_animation_ends_within_600_ms() {
        for interval in INTERVALS {
            for frames in [
                opening(Animation::Slide, interval),
                opening(Animation::Bounce, interval),
                closing(Animation::Slide, interval),
            ] {
                let end = frames.last().unwrap().0;
                assert!((300..=600).contains(&end), "{end} ms");
            }
        }
    }

    #[test]
    fn position_depends_on_the_time_and_not_on_the_frame_rate() {
        for animation in [Animation::Slide, Animation::Bounce] {
            let [slow, fast] = INTERVALS.map(|interval| opening(animation, interval));
            for (time, position) in slow {
                if let Some(&(_, other)) = fast.iter().find(|frame| frame.0 == time) {
                    // 止まる直前の差は、止まったとみなす幅まで許す。
                    let difference = (position - other).abs();
                    assert!(difference <= EPSILON * 1.1, "{time} ms: {difference}");
                }
            }
        }
    }

    #[test]
    fn late_first_frame_still_starts_from_the_dock() {
        let mut motion = Motion::default();
        motion.turn(1, Animation::Slide);
        let late = Instant::now() + Duration::from_secs(1);
        assert_eq!(motion.advance(late), Progress::Moving);
        assert_eq!(motion.position(), 0.);
    }

    #[test]
    fn turning_back_keeps_the_position_and_the_speed() {
        for animation in [Animation::Slide, Animation::Bounce] {
            let start = Instant::now();
            let mut motion = Motion::default();
            motion.turn(1, animation);
            let before = motion.play(start, 0..61, 6);
            let state = motion.state;

            motion.turn(0, animation);
            assert_eq!(motion.state, state);
            let after = motion.play(start, 66..2000, 6);
            let step = before[before.len() - 1].1 - before[before.len() - 2].1;
            let first = after[0].1 - state.position;
            assert!(first > 0., "すぐには止まれず、少し先へ進む");
            assert!(first < step, "{first} {step}");
            assert!(after.iter().all(|frame| frame.1 >= 0.), "{after:?}");
            assert_eq!(after.last().unwrap().1, 0.);
        }
    }

    #[test]
    fn turning_back_before_the_first_frame_ends_at_once() {
        let mut motion = Motion::default();
        motion.turn(1, Animation::Slide);
        motion.turn(0, Animation::Slide);
        assert_eq!(motion.advance(Instant::now()), Progress::Arrived);
        assert_eq!(motion.position(), 0.);
    }

    #[test]
    fn none_arrives_in_the_first_frame() {
        assert_eq!(opening(Animation::None, 16), [(0, 1.)]);
        assert_eq!(closing(Animation::None, 16), [(0, 0.)]);
    }

    #[test]
    fn nothing_more_is_drawn_once_it_has_arrived() {
        let mut motion = Motion::default();
        let now = Instant::now();
        assert_eq!(motion.advance(now), Progress::Still);
        motion.turn(1, Animation::None);
        assert!(motion.is_moving());
        assert_eq!(motion.advance(now), Progress::Arrived);
        motion.turn(1, Animation::Slide);
        assert_eq!(motion.advance(now), Progress::Still);
        assert!(!motion.is_moving());
    }

    /// 1ページの長さ。
    const LENGTH: Pixels = px(1920.);

    /// 3ページの `from` を持ち、`travel` だけ払ったところ。
    fn held(from: usize, travel: f32) -> Motion {
        let mut motion = Motion::at(from);
        motion.grab(from, 2, LENGTH);
        motion.drag(px(travel));
        motion
    }

    #[test]
    fn held_motion_follows_the_finger_and_asks_for_no_frames() {
        let mut motion = held(1, 480.);
        assert_eq!(motion.position(), 1.25);
        assert_eq!(motion.advance(Instant::now()), Progress::Still);
        motion.drag(px(-960.));
        assert_eq!(motion.position(), 0.5);
        assert_eq!(motion.target(), 1, "離すまでは、元のページ");
        assert!(motion.is_held());
    }

    #[test]
    fn released_motion_goes_on_by_its_distance_or_its_speed() {
        for (from, travel, speed, target) in [
            (1, 239., 0., 1),
            (1, 241., 0., 2),
            (1, -239., 0., 1),
            (1, -241., 0., 0),
            // 速く払えば、短くても進む。
            (1, 30., 401., 2),
            (1, -30., -401., 0),
            (1, 30., 399., 1),
            // 進んでから払い戻せば、元に戻る。
            (1, 900., -401., 1),
            (1, -900., 401., 1),
            // 端の先にはページがない。
            (2, 900., 3000., 2),
            (0, -900., -3000., 0),
        ] {
            let mut motion = held(from, travel);
            motion.release(px(speed), Animation::Slide, Instant::now());
            assert!(!motion.is_held());
            assert_eq!(motion.target(), target, "{from} {travel} {speed}");
        }
    }

    #[test]
    fn released_motion_stops_at_its_target_without_passing_it() {
        for interval in INTERVALS {
            for speed in [0., 1000., 5000., 100_000.] {
                for (travel, speed, target) in [(300., speed, 1.), (-300., -speed, -1.)] {
                    let mut motion = held(1, travel);
                    let start = Instant::now();
                    motion.release(px(speed), Animation::Slide, start);
                    let frames = motion.play(start, interval..2000, interval);
                    let mut ahead = frames.iter().map(|frame| (frame.1 - 1.) * target);
                    assert!(ahead.clone().is_sorted(), "{speed}: {frames:?}");
                    assert!(ahead.clone().all(|ahead| ahead <= 1.0001), "{speed}");
                    assert_eq!(ahead.next_back(), Some(1.));
                }
            }
        }
    }

    #[test]
    fn released_motion_starts_at_the_speed_of_the_finger() {
        let start = Instant::now();
        let mut motion = held(1, 300.);
        motion.release(px(3000.), Animation::Slide, start);
        motion.advance(start + Duration::from_millis(1));
        let moved = (motion.position() - 1.) * 1920. - 300.;
        assert!((2.9..3.5).contains(&moved), "1 ms で {moved} px");
    }

    #[test]
    fn finger_past_the_end_moves_nothing_until_it_turns_back() {
        for (from, outward) in [(2, 1.), (0, -1.)] {
            let mut motion = held(from, outward * 400.);
            assert_eq!(motion.position(), from as f32);
            motion.drag(px(outward * 304.));
            let back = (motion.position() - from as f32) * 1920.;
            assert!(
                (back + outward * 96.).abs() < 0.01,
                "すぐに付いて戻る: {back}"
            );
        }
    }

    #[test]
    fn finger_that_reaches_the_end_shows_nothing_beyond_it() {
        const HEIGHT: Pixels = px(960.);
        for animation in [Animation::Slide, Animation::Bounce] {
            for speed in [0., 300., 3000., 100_000.] {
                for (from, outward, end) in [(0, 1., 1.), (1, -1., 0.)] {
                    let mut panel = Motion::at(from);
                    panel.grab(from, 1, HEIGHT);
                    for travel in [400., 960., 1100.] {
                        panel.drag(px(outward * travel));
                        assert!((0. ..=1.).contains(&panel.position()));
                    }
                    let start = Instant::now();
                    panel.release(px(outward * speed), animation, start);
                    let frames = panel.play(start, 6..2000, 6);
                    assert!(frames.iter().all(|frame| frame.1 == end), "{frames:?}");
                }
                let mut list = Motion::at(18);
                list.grab(18, 20, px(60.));
                list.drag(px(200.));
                let start = Instant::now();
                list.throw(px(speed), start);
                let frames = list.play(start, 6..2000, 6);
                assert!(frames.iter().all(|frame| frame.1 == 20.), "{frames:?}");
            }
        }
    }

    #[test]
    fn interrupted_motion_goes_back_to_where_it_was() {
        for travel in [900., -900.] {
            let mut motion = held(1, travel);
            let start = Instant::now();
            motion.put_back(Animation::Slide, start);
            assert_eq!(motion.target(), 1);
            assert_eq!(motion.play(start, 16..2000, 16).last().unwrap().1, 1.);
        }
        // 閉じていた板は、持ったときに向かう先を変えても、閉じた位置に戻る。
        let mut panel = Motion::default();
        panel.turn(1, Animation::Bounce);
        panel.grab(0, 1, px(960.));
        panel.drag(px(700.));
        panel.put_back(Animation::Bounce, Instant::now());
        assert_eq!(panel.target(), 0);
    }

    #[test]
    fn moving_panel_can_be_caught_without_a_jump() {
        for animation in [Animation::Slide, Animation::Bounce] {
            for time in [60, 150, 240] {
                let start = Instant::now();
                let mut panel = Motion::default();
                panel.turn(1, animation);
                panel.play(start, 0..time, 6);
                // 弾んで行き過ぎていれば、端に合わせる。
                let position = panel.position().min(1.);
                panel.grab(1, 1, px(960.));
                panel.drag(px(0.));
                let jump = (panel.position() - position).abs();
                assert!(jump < 1e-5, "{animation:?} {time} ms: {jump}");
            }
        }
    }

    #[test]
    fn panel_caught_past_the_end_stays_at_the_end_and_can_be_flicked_away() {
        let start = Instant::now();
        let caught = || {
            let mut panel = Motion::default();
            panel.turn(1, Animation::Bounce);
            panel.play(start, 0..240, 6);
            assert!(panel.position() > 1.02, "行き過ぎている");
            panel.grab(1, 1, px(960.));
            panel
        };
        let mut panel = caught();
        panel.drag(px(960.));
        assert_eq!(panel.position(), 1.);
        let mut panel = caught();
        panel.drag(px(-40.));
        panel.release(px(-600.), Animation::Bounce, start);
        assert_eq!(panel.target(), 0);
    }

    #[test]
    fn caught_list_forgets_the_speed_it_had() {
        const ROW: Pixels = px(60.);
        let start = Instant::now();
        let mut list = Motion::at(10);
        list.grab(10, 20, ROW);
        list.throw(px(2400.), start);
        list.play(start, 0..50, 6);
        list.grab(20, 20, ROW);
        list.drag(px(600.));
        // 持ったまま、ホイールで1行戻す。
        list.turn(19, Animation::Slide);
        let frames = list.play(start, 60..2000, 6);
        assert!(frames.iter().all(|frame| frame.1 <= 20.), "{frames:?}");
    }

    #[test]
    fn unanimated_panel_follows_the_finger_and_then_jumps() {
        let start = Instant::now();
        let mut panel = Motion::at(1);
        panel.grab(1, 1, px(960.));
        panel.drag(px(-480.));
        assert_eq!(panel.position(), 0.5);
        panel.release(px(0.), Animation::None, start);
        assert_eq!(panel.play(start, 0..100, 16), [(0, 0.)]);
    }
}
