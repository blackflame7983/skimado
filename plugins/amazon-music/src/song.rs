//! 曲名と歌手と、それが変わった時刻。

use std::time::{Duration, SystemTime};

/// わからない項目は、空のまま。
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Song {
    pub title: String,
    pub artist: String,
}

impl Song {
    pub fn is_empty(&self) -> bool {
        self.title.is_empty() && self.artist.is_empty()
    }

    pub fn is_complete(&self) -> bool {
        !self.title.is_empty() && !self.artist.is_empty()
    }

    /// `other` と、食い違う項目がないか。どちらも空の項目は、見ない。
    pub fn agrees_with(&self, other: &Self) -> bool {
        let agrees = |a: &str, b: &str| a.is_empty() || b.is_empty() || a == b;
        agrees(&self.title, &other.title) && agrees(&self.artist, &other.artist)
    }

    /// 空の項目を、`other` で埋める。
    pub fn filled_with(&self, other: &Self) -> Self {
        let pick = |own: &String, other: &String| match own.is_empty() {
            true => other.clone(),
            false => own.clone(),
        };
        Self {
            title: pick(&self.title, &other.title),
            artist: pick(&self.artist, &other.artist),
        }
    }
}

/// 曲の変化で起きたことの、時刻の範囲。
///
/// 通知と絵は、変化の少し前に出ることがある。【実測】では、0.5 秒前から 0.1 秒後まで。
#[derive(Clone, Copy)]
pub struct Moment {
    pub at: SystemTime,
    since: SystemTime,
}

impl Moment {
    const EARLY: Duration = Duration::from_secs(1);
    const LATE: Duration = Duration::from_secs(3);

    /// `last` は、その前の曲の変化。それに近いものは、前の曲の分とみなす。
    pub fn new(at: SystemTime, last: Option<SystemTime>) -> Self {
        let gap = last.and_then(|last| at.duration_since(last).ok());
        let early = gap.map_or(Self::EARLY, |gap| Self::EARLY.min(gap / 2));
        Self {
            at,
            since: at - early,
        }
    }

    pub fn covers(&self, time: SystemTime) -> bool {
        self.since <= time && time <= self.at + Self::LATE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn song(title: &str, artist: &str) -> Song {
        Song {
            title: title.into(),
            artist: artist.into(),
        }
    }

    #[test]
    fn only_the_missing_parts_are_filled() {
        let toast = song("通知の曲", "通知の歌手");
        for (given, expected) in [
            (song("曲", ""), song("曲", "通知の歌手")),
            (song("", ""), toast.clone()),
            (song("曲", "歌手"), song("曲", "歌手")),
        ] {
            assert!(given.filled_with(&toast) == expected, "{}", given.title);
        }
    }

    #[test]
    fn songs_differ_only_in_what_both_tell() {
        let toast = song("曲", "歌手");
        for (given, expected) in [
            (song("曲", ""), true),
            (song("", "歌手"), true),
            (song("", ""), true),
            (song("別の曲", ""), false),
            (song("曲", "別の歌手"), false),
        ] {
            assert_eq!(given.agrees_with(&toast), expected, "{}", given.title);
        }
    }

    #[test]
    fn what_belongs_to_the_last_song_is_not_covered() {
        let start = SystemTime::UNIX_EPOCH + Duration::from_secs(1000);
        let at = |millis| start + Duration::from_millis(millis);
        for (last, changed, time, expected) in [
            (None, 10_000, 9_500, true),
            (None, 10_000, 8_900, false),
            (None, 10_000, 12_900, true),
            (None, 10_000, 13_100, false),
            (Some(1_000), 10_000, 9_500, true),
            // 続けて飛ばした。
            (Some(9_400), 10_000, 9_600, false),
            (Some(9_400), 10_000, 9_800, true),
        ] {
            let moment = Moment::new(at(changed), last.map(at));
            assert_eq!(moment.covers(at(time)), expected, "{last:?} {time}");
        }
        // 時計が戻っても、逆さまの範囲にならない。
        assert!(Moment::new(at(5_000), Some(at(9_000))).covers(at(5_000)));
    }
}
