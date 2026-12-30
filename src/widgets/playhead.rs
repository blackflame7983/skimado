//! 再生位置と、なぞって変える操作。

use std::time::{Duration, SystemTime};

use crate::platform::media::Timeline;

/// なぞって決めた、再生位置。
#[derive(Debug, Clone, Copy, PartialEq)]
enum Seek {
    /// なぞっている。始めの位置と、今の位置。
    Held { from: Duration, to: Duration },
    /// 離して、アプリに送った。アプリが動くまでは、動いたものとして出す。
    Sent { line: Timeline, at: SystemTime },
}

/// 送った位置へアプリが動くのを、待つ時間。過ぎたら、アプリの知らせた位置に戻す。
pub const SEEKING: Duration = Duration::from_secs(3);
/// アプリの知らせた位置が、送った位置と同じとみなす差。
const NEAR: Duration = Duration::from_secs(2);

/// 今の再生位置と、それをなぞる操作。
#[derive(Debug, Clone, Default)]
pub struct Playhead {
    line: Option<Timeline>,
    seek: Option<Seek>,
}

impl Playhead {
    /// アプリが `line` を知らせた。`is_same` は、前と同じ曲か。
    pub fn follow(&mut self, line: Option<Timeline>, is_same: bool, time: SystemTime) {
        self.line = line;
        self.seek = self.seek.filter(|seek| match (seek, line) {
            (_, Some(line)) if !is_same || !line.can_seek => false,
            (Seek::Held { .. }, Some(_)) => true,
            // 送る前に出た知らせも、遅れて届く。
            (Seek::Sent { line: sent, .. }, Some(line)) => {
                let [sent, told] = [sent, &line].map(|line| line.position(time));
                sent.abs_diff(told) > NEAR
            }
            (_, None) => false,
        });
    }

    /// `time` に出す、位置と長さ。
    pub fn at(&self, time: SystemTime) -> Option<(Duration, Duration)> {
        let line = self.line?;
        let position = match self.seek {
            Some(Seek::Held { to, .. }) => to,
            Some(Seek::Sent { line: sent, at }) if is_waiting(at, time) => sent.position(time),
            Some(Seek::Sent { .. }) | None => line.position(time),
        };
        Some((position, line.length))
    }

    /// 位置の秒が、次に変わるまでの時間。止まっているか、なぞっていれば `None`。
    pub fn next_second(&self, time: SystemTime) -> Option<Duration> {
        let speed = self.line?.speed().as_secs_f64();
        let (position, length) = self.at(time)?;
        if self.is_held() || speed <= 0. || position >= length {
            return None;
        }
        let rest = 1. - f64::from(position.subsec_nanos()) / 1e9;
        // 計算の端数で、変わる直前に起きないようにする。速くても、1秒に2回まで。
        Some(Duration::from_secs_f64((rest / speed + 0.01).max(0.5)))
    }

    /// なぞって、位置を変えられるか。
    pub fn can_seek(&self) -> bool {
        self.line.is_some_and(|line| line.can_seek)
    }

    pub fn is_held(&self) -> bool {
        matches!(self.seek, Some(Seek::Held { .. }))
    }

    /// なぞり始めてから、バーの長さの `share` だけ右へ動いた。
    ///
    /// 触れた位置には飛ばない。飛ぶと、ページを払ったつもりの指で、曲が変な所へ行く。
    pub fn drag(&mut self, share: f32, time: SystemTime) {
        let Some((position, length)) = self.at(time).filter(|_| self.can_seek()) else {
            return;
        };
        let from = match self.seek {
            Some(Seek::Held { from, .. }) => from,
            _ => position,
        };
        let to = from.as_secs_f64() + f64::from(share) * length.as_secs_f64();
        let to = Duration::from_secs_f64(to.clamp(0., length.as_secs_f64()));
        self.seek = Some(Seek::Held { from, to });
    }

    /// なぞるのをやめて、元の位置に戻す。なぞっていなければ `false`。
    pub fn let_go(&mut self) -> bool {
        let is_held = self.is_held();
        if is_held {
            self.seek = None;
        }
        is_held
    }

    /// なぞっていた指が離れた。アプリに送る位置を返す。
    pub fn drop_at(&mut self, time: SystemTime) -> Option<Duration> {
        let Some(Seek::Held { to, .. }) = self.seek else {
            return None;
        };
        let line = self.line?.moved_to(to, time);
        self.seek = Some(Seek::Sent { line, at: time });
        Some(to)
    }
}

/// `1:05` か `1:02:05`。
pub fn clock(time: Duration) -> String {
    let seconds = time.as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match hours {
        0 => format!("{minutes}:{seconds:02}"),
        _ => format!("{hours}:{minutes:02}:{seconds:02}"),
    }
}

/// `at` に送ったアプリの返事を、`time` にまだ待っているか。
fn is_waiting(at: SystemTime, time: SystemTime) -> bool {
    time.duration_since(at).is_ok_and(|passed| passed < SEEKING)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seconds(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    fn at(time: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + seconds(time)
    }

    /// 200 秒の曲の、`position` 秒目。0 秒の時刻に届いた。
    fn playhead(position: u64, is_playing: bool) -> Playhead {
        let mut playhead = Playhead::default();
        let line = Timeline::new(200, position, at(0), is_playing);
        playhead.follow(Some(line), true, at(0));
        playhead
    }

    fn position(playhead: &Playhead, time: u64) -> u64 {
        playhead.at(at(time)).unwrap().0.as_secs()
    }

    #[test]
    fn drag_moves_from_where_it_was_and_stops_at_the_ends() {
        let mut playhead = playhead(50, true);
        playhead.drag(0.1, at(10));
        assert_eq!(position(&playhead, 10), 80);
        // なぞっている間は、曲が進んでも動かない。
        playhead.drag(0.2, at(15));
        assert_eq!(position(&playhead, 15), 100);
        assert_eq!(playhead.next_second(at(15)), None);
        playhead.drag(5., at(15));
        assert_eq!(position(&playhead, 15), 200);
        playhead.drag(-5., at(15));
        assert_eq!(position(&playhead, 15), 0);
        assert!(playhead.let_go() && !playhead.let_go());
        assert_eq!(position(&playhead, 15), 65);
    }

    #[test]
    fn sent_position_stays_until_the_app_moves_or_time_runs_out() {
        let sent = || {
            let mut playhead = playhead(50, true);
            playhead.drag(0.25, at(0));
            assert_eq!(playhead.drop_at(at(0)), Some(seconds(100)));
            assert_eq!(playhead.drop_at(at(0)), None);
            playhead
        };
        let mut moved = sent();
        assert_eq!(position(&moved, 1), 101);
        // 送る前の位置が、遅れて届いた。
        let old = Timeline::new(200, 51, at(1), true);
        moved.follow(Some(old), true, at(1));
        assert_eq!(position(&moved, 2), 102);
        let new = Timeline::new(200, 101, at(1), true);
        moved.follow(Some(new), true, at(2));
        assert_eq!(moved.seek, None);

        let ignored = sent();
        assert_eq!(position(&ignored, SEEKING.as_secs()), 53, "動かないアプリ");
    }

    #[test]
    fn another_song_takes_the_drag_away() {
        let mut playhead = playhead(50, true);
        playhead.drag(0.25, at(0));
        playhead.follow(Some(Timeline::new(90, 0, at(1), true)), false, at(1));
        assert!(!playhead.is_held());
        playhead.drag(0.5, at(1));
        playhead.follow(None, true, at(1));
        assert!(!playhead.is_held() && playhead.at(at(1)).is_none());
        playhead.drag(0.5, at(1));
        assert!(!playhead.is_held(), "長さがわからない");
    }

    #[test]
    fn redraws_once_a_second_only_while_it_moves() {
        let next = playhead(50, true).next_second(at(0)).unwrap();
        assert!(next > seconds(1) && next < Duration::from_millis(1100));
        assert_eq!(playhead(50, false).next_second(at(0)), None);
        assert_eq!(playhead(200, true).next_second(at(0)), None, "終わり");
    }

    #[test]
    fn times_are_written_like_a_clock() {
        let times = [0, 65, 3599, 3725].map(|time| clock(seconds(time)));
        assert_eq!(times, ["0:00", "1:05", "59:59", "1:02:05"]);
    }
}
