//! アプリが知らせた曲に、追加機能が補ったものを重ねる。

use std::{fmt, mem, sync::Arc};

use crate::platform::{icon::Icon, media::NowPlaying};

/// 追加機能が補った曲。わからない項目は空。
#[derive(Clone, PartialEq)]
pub struct Extra {
    pub app_id: String,
    pub title: String,
    pub artist: String,
    pub artwork: Option<Arc<Icon>>,
}

/// イベントはログに書かれる。何を聴いているかを残さない。
impl fmt::Debug for Extra {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_struct("Extra")
            .field("app_id", &self.app_id)
            .field("has_artwork", &self.artwork.is_some())
            .finish_non_exhaustive()
    }
}

impl Extra {
    /// `now` の空の項目を埋める。別の曲なら `None`。
    fn fill(&self, now: &NowPlaying) -> Option<NowPlaying> {
        let agrees = |a: &str, b: &str| a.is_empty() || b.is_empty() || a == b;
        let is_same = self.app_id == now.app_id
            && agrees(&self.title, &now.title)
            && agrees(&self.artist, &now.artist);
        let pick = |own: &String, extra: &String| match own.is_empty() {
            true => extra.clone(),
            false => own.clone(),
        };
        is_same.then(|| NowPlaying {
            title: pick(&now.title, &self.title),
            artist: pick(&now.artist, &self.artist),
            artwork: now.artwork.clone().or_else(|| self.artwork.clone()),
            ..now.clone()
        })
    }
}

/// 次に画面に出すもの。
#[derive(Debug, PartialEq)]
pub enum Show<R> {
    /// これに変える。
    Now(Option<(NowPlaying, R)>),
    /// 追加機能が補うまで、今のままにする。
    Wait,
}

/// 出す曲を決める。`R` は、曲と一緒に運ぶ、操作の送り先。
///
/// 曲が変わると、アプリの知らせのほうが先に届く。すぐに出すと、足りない表示を挟んでちらつくので、
/// 追加機能が動いていれば、少し待つ。その間は、同じアプリの、前の曲が出ている。
pub struct Fill<R> {
    /// アプリが知らせたまま。
    now: Option<(NowPlaying, R)>,
    extra: Option<Extra>,
    /// `extra` を、もう画面に出したか。
    is_used: bool,
    /// 今のアプリの分を補う追加機能が動いているか。
    is_served: bool,
    /// 曲が変わって、追加機能を待っているか。
    is_waiting: bool,
}

impl<R> Default for Fill<R> {
    fn default() -> Self {
        Self {
            now: None,
            extra: None,
            is_used: false,
            is_served: false,
            is_waiting: false,
        }
    }
}

impl<R: Clone> Fill<R> {
    pub fn now(&self) -> Option<&NowPlaying> {
        self.now.as_ref().map(|(now, _)| now)
    }

    /// アプリから `now` が届いた。`is_served` は、このアプリの分を補う追加機能が動いているか。
    pub fn play(&mut self, now: Option<(NowPlaying, R)>, is_served: bool) -> Show<R> {
        let last = mem::replace(&mut self.now, now);
        let last = last.as_ref().map(|(last, _)| last);
        let is_same_app = last.map(|last| &last.app_id) == self.now().map(|now| &now.app_id);
        let song = |now: &NowPlaying| (now.title.clone(), now.artist.clone());
        let is_changed = last.map(song) != self.now().map(song);
        self.is_served = is_served;
        if !is_same_app {
            self.is_waiting = false;
        } else if is_changed {
            self.is_waiting = is_served;
            // 前の曲の分。まだ出していなければ、次の曲の分が先に届いている。
            if self.is_used {
                self.extra = None;
            }
        }
        self.show()
    }

    /// 追加機能から届いた。`None` は、曲が変わって、まだわからない。
    pub fn hear(&mut self, extra: Option<Extra>) -> Show<R> {
        self.is_waiting = self.is_served && extra.is_none();
        self.extra = extra;
        self.is_used = false;
        self.show()
    }

    /// 待つのをやめる。
    pub fn give_up(&mut self) -> Show<R> {
        self.is_waiting = false;
        self.show()
    }

    /// 追加機能が止まった。
    pub fn stop(&mut self) -> Show<R> {
        self.extra = None;
        self.give_up()
    }

    fn show(&mut self) -> Show<R> {
        let Some((now, remote)) = &self.now else {
            return Show::Now(None);
        };
        let filled = self.extra.as_ref().and_then(|extra| extra.fill(now));
        match filled {
            Some(filled) => {
                self.is_used = true;
                Show::Now(Some((filled, remote.clone())))
            }
            None if self.is_waiting => Show::Wait,
            None => Show::Now(Some((now.clone(), remote.clone()))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const APP: &str = "Some.App";

    fn now(title: &str, artist: &str) -> Option<(NowPlaying, ())> {
        let now = NowPlaying {
            app_id: APP.into(),
            icon: None,
            title: title.into(),
            artist: artist.into(),
            playing: true,
            can_previous: true,
            can_toggle: true,
            can_next: true,
            artwork: None,
            timeline: None,
        };
        Some((now, ()))
    }

    fn extra(title: &str, artist: &str, color: u8) -> Option<Extra> {
        Some(Extra {
            app_id: APP.into(),
            title: title.into(),
            artist: artist.into(),
            artwork: (color > 0).then(|| {
                Arc::new(Icon {
                    width: 1,
                    height: 1,
                    bgra: vec![color; 4],
                })
            }),
        })
    }

    /// 出したものを `曲/歌手/絵の色` で書く。待っていれば `待つ`。
    fn text(show: Show<()>) -> String {
        match show {
            Show::Wait => "待つ".into(),
            Show::Now(None) => "なし".into(),
            Show::Now(Some((now, ()))) => {
                let color = now.artwork.map_or(0, |artwork| artwork.bgra[0]);
                format!("{}/{}/{color}", now.title, now.artist)
            }
        }
    }

    #[test]
    fn partial_song_is_held_back_until_it_is_filled() {
        let mut fill = Fill::default();
        // 出している曲がなければ、わかる分だけでも、すぐに出す。
        assert_eq!(text(fill.play(now("", "歌手"), true)), "/歌手/0");
        assert_eq!(text(fill.hear(extra("曲", "歌手", 1))), "曲/歌手/1");
        // 次の曲。追加機能の知らせが先に届いても、同じになる。
        assert_eq!(text(fill.hear(None)), "待つ");
        assert_eq!(text(fill.play(now("曲2", ""), true)), "待つ");
        assert_eq!(text(fill.hear(extra("曲2", "歌手2", 2))), "曲2/歌手2/2");
        // 前の曲の分は、次の曲に重ねない。
        assert_eq!(text(fill.play(now("", "歌手3"), true)), "待つ");
        assert_eq!(text(fill.hear(extra("曲3", "歌手3", 3))), "曲3/歌手3/3");
        // 両方が空のまま、次の曲に変わる。アプリの知らせだけではわからない。
        assert_eq!(text(fill.play(now("", ""), true)), "待つ");
        assert_eq!(text(fill.hear(None)), "待つ");
        assert_eq!(text(fill.hear(extra("曲4", "歌手4", 4))), "曲4/歌手4/4");
        assert_eq!(text(fill.hear(None)), "待つ");
        assert_eq!(text(fill.hear(extra("曲5", "歌手5", 5))), "曲5/歌手5/5");
        // 次の曲の分が、アプリの知らせより先に届く。
        assert_eq!(text(fill.hear(extra("曲6", "歌手6", 6))), "曲6/歌手6/6");
    }

    /// 追加機能が固まっても、前の曲が残り続けない。
    #[test]
    fn last_song_does_not_stay_when_the_plugin_is_silent() {
        for (title, artist) in [("", ""), ("", "歌手")] {
            let mut fill = Fill::default();
            fill.play(now("曲", ""), true);
            assert_eq!(text(fill.hear(extra("曲", "歌手", 1))), "曲/歌手/1");
            assert_eq!(text(fill.play(now(title, artist), true)), "待つ");
            assert_eq!(text(fill.give_up()), format!("{title}/{artist}/0"));
        }
    }

    #[test]
    fn filled_song_is_still_filled_after_another_app() {
        let mut fill = Fill::default();
        fill.play(now("曲", ""), true);
        fill.hear(extra("曲", "歌手", 1));
        let mut other = now("曲", "");
        if let Some((other, ())) = &mut other {
            other.app_id = "Other.App".into();
        }
        assert_eq!(text(fill.play(other, false)), "曲//0");
        assert_eq!(text(fill.play(now("曲", ""), true)), "曲/歌手/1");
        assert_eq!(text(fill.play(None, false)), "なし");
        assert_eq!(text(fill.play(now("曲", ""), true)), "曲/歌手/1");
        // ほかのアプリを出している間に、曲が変わった。
        assert_eq!(text(fill.play(None, false)), "なし");
        assert_eq!(text(fill.hear(None)), "なし");
        assert_eq!(text(fill.play(now("", ""), true)), "//0");
    }

    #[test]
    fn what_the_app_told_is_shown_when_nothing_is_filled() {
        let mut fill = Fill::default();
        fill.play(now("前の曲", "歌手"), true);
        assert_eq!(text(fill.play(now("曲", ""), true)), "待つ");
        assert_eq!(text(fill.give_up()), "曲//0");
        // 遅れて届いても使う。
        assert_eq!(text(fill.hear(extra("曲", "歌手", 0))), "曲/歌手/0");
        assert_eq!(text(fill.stop()), "曲//0");
        assert_eq!(text(fill.play(now("曲2", ""), false)), "曲2//0");
        assert_eq!(text(fill.play(None, true)), "なし");
    }

    /// 待つ間に出ているものを押すと、前のアプリを操作してしまう。
    #[test]
    fn another_app_is_shown_without_waiting() {
        let mut fill = Fill::default();
        fill.play(now("曲", "歌手"), true);
        let mut other = now("曲2", "");
        if let Some((other, ())) = &mut other {
            other.app_id = "Other.App".into();
        }
        assert_eq!(text(fill.play(other, true)), "曲2//0");
    }

    #[test]
    fn state_changes_of_the_same_song_are_shown_at_once() {
        let mut fill = Fill::default();
        fill.play(now("曲", ""), true);
        fill.give_up();
        let mut paused = now("曲", "");
        if let Some((now, ())) = &mut paused {
            now.playing = false;
        }
        let Show::Now(Some((shown, ()))) = fill.play(paused, true) else {
            panic!("一時停止が出ない");
        };
        assert!(!shown.playing);
    }

    #[test]
    fn another_app_and_what_the_app_told_are_left_as_they_are() {
        let mut fill = Fill::default();
        fill.play(now("曲", "歌手"), true);
        assert_eq!(text(fill.hear(extra("曲", "", 1))), "曲/歌手/1");
        let mut other = extra("曲", "歌手", 2);
        if let Some(other) = &mut other {
            other.app_id = "Other.App".into();
        }
        assert_eq!(text(fill.hear(other)), "曲/歌手/0");
    }

    #[test]
    fn debug_hides_the_music() {
        let text = format!("{:?}", extra("秘密の曲", "秘密の歌手", 1));
        assert!(text.contains(APP) && !text.contains("秘密"), "{text}");
    }
}
