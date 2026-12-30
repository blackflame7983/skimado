//! Amazon Music が Windows に渡さない曲名、歌手、ジャケットを補う、Skimado の追加機能。
//!
//! 曲名と歌手は、曲が変わったときに出る通知から、ジャケットは、その通知のために Amazon Music が置く
//! 画像ファイルから取る。どちらも読むだけで、Amazon Music には触らず、外へは何も送らない。
//!
//! 引数の `check` を付けると、通知を読む許可を求め、足りないものがあれば、その理由だけを出して終わる。
//! 引数が数なら、今の曲に変わった時刻とみなす。1970 年からのミリ秒で渡す。

#![cfg_attr(not(test), windows_subsystem = "windows")]

mod artwork;
mod player;
mod song;
mod toasts;

use std::{
    env,
    error::Error,
    process::{self, ExitCode},
    sync::mpsc::{self, Receiver, RecvTimeoutError},
    thread,
    time::{Duration, Instant, SystemTime},
};

use skimado_plugin::{Message, Problem, Track};

use crate::{
    artwork::Picture,
    player::{Event, Player, Players},
    song::{Moment, Song},
    toasts::{Heard, Toasts},
};

/// Amazon Music が閉じてから、終わるまでの時間。開き直したときに、続けて使う。
const LINGER: Duration = Duration::from_secs(10);
/// 曲が変わってから、通知を待つ時間。たいていは 0.5 秒までに届く。
const PATIENCE: Duration = Duration::from_millis(2500);
/// 足りないのが絵だけのときに、待つ時間。絵は、曲名より先に置かれる。
const PICTURE_PATIENCE: Duration = Duration::from_millis(500);
/// そろったあとも、見直す時間。続けて飛ばした曲の分が、遅れて届くことがある。
const DOUBT: Duration = Duration::from_millis(1500);
/// 通知と絵を見る間隔。
const STEP: Duration = Duration::from_millis(100);
/// これより短い間に続けて届いた変化は、同じ曲のものとみなす。
const BURST: Duration = Duration::from_millis(300);

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn main() -> ExitCode {
    let argument = env::args().nth(1);
    let result = if argument.as_deref() == Some("check") {
        toasts::ask_access()
    } else {
        thread::spawn(|| {
            // 頼まれることはない。
            skimado_plugin::listen(|_| {});
            process::exit(0);
        });
        let changed_at = argument
            .and_then(|argument| argument.parse().ok())
            .map(|millis| SystemTime::UNIX_EPOCH + Duration::from_millis(millis));
        run(changed_at)
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            // 失敗するのは、ドックがもう読んでいないときだけ。
            let _ = Message::Problem(problem(&*error)).send();
            ExitCode::FAILURE
        }
    }
}

/// ドックに伝える理由。
fn problem(error: &(dyn Error + 'static)) -> Problem {
    match error.is::<toasts::Denied>() {
        true => Problem::Denied,
        false => Problem::Other(error.to_string()),
    }
}

/// 1つの曲について、わかっていること。
struct Playing {
    /// 曲が変わった時刻。見始める前のことで、わからなければ `None`。
    moment: Option<Moment>,
    /// 見始めた時刻。
    started: Instant,
    /// アプリが渡した曲。
    given: Song,
    heard: Option<Heard>,
    /// 最後にドックに送ったもの。
    sent: Option<(Song, Option<Picture>)>,
    /// これ以上は調べない。
    is_settled: bool,
}

impl Playing {
    fn new(moment: Option<Moment>, given: Song) -> Self {
        Self {
            moment,
            started: Instant::now(),
            given,
            heard: None,
            sent: None,
            is_settled: false,
        }
    }

    /// `at` に届いた変化が、この曲のことか。
    fn includes(&self, at: SystemTime, given: &Song) -> bool {
        let is_burst = self.moment.is_some_and(|moment| {
            let gap = at.duration_since(moment.at).unwrap_or_default();
            gap < BURST
        });
        // 曲名のない知らせは、同じ歌手の次の曲かもしれない。
        is_burst || (!given.title.is_empty() && *given == self.given)
    }

    /// 送るもの。`picture` は、最後に置かれた絵。
    fn best(&self, picture: Option<Picture>) -> (Song, Option<Picture>) {
        // いつ変わった曲かわからなければ、その曲の通知が出た時刻と比べる。
        let moment = self
            .moment
            .or_else(|| Some(Moment::new(self.heard.as_ref()?.at, None)));
        let picture = picture
            .filter(|picture| moment.is_some_and(|moment| moment.covers(picture.changed_at)));
        let heard = self.heard.as_ref().filter(|heard| {
            self.given.agrees_with(&heard.song)
                // 曲名も歌手も空なら、時刻しか手がかりがない。絵も変わったときだけ使う。
                && !(self.given.is_empty() && picture.is_none())
        });
        let song = match heard {
            Some(heard) => self.given.filled_with(&heard.song),
            None => self.given.clone(),
        };
        (song, picture)
    }

    fn send(&mut self, app_id: &str, best: (Song, Option<Picture>)) -> Result<()> {
        if self.sent.as_ref() == Some(&best) {
            return Ok(());
        }
        let (song, picture) = best.clone();
        self.sent = Some(best);
        Message::Track(Some(Track {
            app_id: app_id.to_owned(),
            title: song.title,
            artist: song.artist,
            artwork: picture.map(|picture| picture.path),
        }))
        .send()?;
        Ok(())
    }
}

/// Amazon Music が閉じるまで、曲が変わるたびに補う。
fn run(mut changed_at: Option<SystemTime>) -> Result<()> {
    let (events, received) = mpsc::channel();
    let players = Players::open(events)?;
    let mut toasts = None;
    // 許可がないことは、1回だけ伝える。
    let mut is_told = false;
    let mut player;
    let mut playing: Option<Playing> = None;
    loop {
        // 前のものは、次のものを見始めてから手放す。逆にすると、その間の変化を見逃す。
        player = players.find()?;
        let Some(player) = &player else {
            (playing, changed_at) = (None, None);
            match received.recv_timeout(LINGER) {
                Ok(_) => continue,
                Err(_) => return Ok(()),
            }
        };
        loop {
            // 許可は、あとから与えられることもある。
            if toasts.is_none() {
                match Toasts::open() {
                    Ok(opened) => toasts = Some(opened),
                    Err(error) if !is_told => {
                        is_told = true;
                        Message::Problem(problem(&*error)).send()?;
                    }
                    Err(_) => {}
                }
            }
            let current = match &mut playing {
                Some(playing) => playing,
                None => playing.insert(Playing::new(
                    changed_at.take().map(|at| Moment::new(at, None)),
                    player.song()?,
                )),
            };
            let event = match fill(player, current, toasts.as_mut(), &received)? {
                Some(event) => event,
                None => received.recv()?,
            };
            match event {
                Event::Players => break,
                Event::Changed(at) => {
                    let given = player.song()?;
                    if current.includes(at, &given) {
                        continue;
                    }
                    Message::Track(None).send()?;
                    let last = current.moment.map(|moment| moment.at);
                    playing = Some(Playing::new(Some(Moment::new(at, last)), given));
                }
            }
        }
    }
}

/// `playing` の足りないところを、そろうまで補って送る。途中で何かが届いたら、それを返す。
fn fill(
    player: &Player,
    playing: &mut Playing,
    mut toasts: Option<&mut Toasts>,
    received: &Receiver<Event>,
) -> Result<Option<Event>> {
    while !playing.is_settled {
        playing.given = player.song()?;
        // 途中から見始めたときは、絵が今の曲のものかを、通知の時刻で確かめる。
        if let Some(toasts) = &mut toasts
            && (playing.moment.is_none() || !playing.given.is_complete())
        {
            let heard = match playing.moment {
                Some(moment) => toasts.follow(&playing.given, moment),
                None => toasts.search_title(&playing.given),
            };
            playing.heard = heard.or(playing.heard.take());
        }
        let best = playing.best(Picture::newest(&player.app_id));
        let (song, picture) = &best;
        let can_wait_for_toasts = toasts.is_some() && !song.is_complete();
        let patience = match (can_wait_for_toasts, picture) {
            (true, _) => PATIENCE,
            (false, None) => PICTURE_PATIENCE,
            (false, Some(_)) => Duration::ZERO,
        };
        let elapsed = playing.started.elapsed();
        let is_late = playing.moment.is_none() || elapsed >= patience.max(DOUBT);
        // 番号をたどれなくなっていることがある。絵が変わっていれば、通知も出ているので、一覧から探す。
        if is_late
            && can_wait_for_toasts
            && picture.is_some()
            && let (Some(toasts), Some(moment)) = (&mut toasts, playing.moment)
        {
            playing.heard = toasts.search(&playing.given, moment);
            let best = playing.best(Picture::newest(&player.app_id));
            playing.send(&player.app_id, best)?;
        } else if is_late || elapsed >= patience {
            playing.send(&player.app_id, best)?;
        }
        playing.is_settled = is_late;
        match received.recv_timeout(STEP) {
            Ok(event) => return Ok(Some(event)),
            Err(RecvTimeoutError::Timeout) => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: Duration = Duration::from_secs(1000);

    fn at(millis: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + START + Duration::from_millis(millis)
    }

    fn song(title: &str, artist: &str) -> Song {
        Song {
            title: title.into(),
            artist: artist.into(),
        }
    }

    fn picture(millis: u64) -> Option<Picture> {
        Some(Picture {
            path: "a.jpg".into(),
            changed_at: at(millis),
        })
    }

    fn heard(title: &str, artist: &str, millis: u64) -> Option<Heard> {
        Some(Heard {
            song: song(title, artist),
            at: at(millis),
        })
    }

    /// 送るものを `曲/歌手/絵があるか` で書く。
    fn best(playing: &Playing, newest: Option<Picture>) -> String {
        let (song, picture) = playing.best(newest);
        format!("{}/{}/{}", song.title, song.artist, picture.is_some())
    }

    fn changed(given: Song, millis: u64, last: Option<u64>) -> Playing {
        Playing::new(Some(Moment::new(at(millis), last.map(at))), given)
    }

    #[test]
    fn missing_parts_come_from_the_toast_and_the_picture() {
        let mut playing = changed(song("", "歌手"), 10_000, None);
        assert_eq!(best(&playing, picture(9_900)), "/歌手/true");
        playing.heard = heard("曲", "歌手", 10_000);
        assert_eq!(best(&playing, picture(9_900)), "曲/歌手/true");
        assert_eq!(best(&playing, picture(5_000)), "曲/歌手/false", "前の絵");
        playing.given = song("", "別の歌手");
        assert_eq!(best(&playing, picture(9_900)), "/別の歌手/true");
    }

    /// 曲名も歌手もなければ、ほかのアプリの通知かもしれない。
    #[test]
    fn toast_alone_does_not_name_a_song_without_any_words() {
        let mut playing = changed(song("", ""), 10_000, None);
        playing.heard = heard("曲", "歌手", 10_000);
        assert_eq!(best(&playing, picture(5_000)), "//false");
        assert_eq!(best(&playing, picture(9_900)), "曲/歌手/true");
    }

    #[test]
    fn picture_of_the_song_skipped_just_before_is_not_used() {
        let playing = changed(song("曲", "歌手"), 10_000, Some(9_400));
        assert_eq!(best(&playing, picture(9_300)), "曲/歌手/false");
        assert_eq!(best(&playing, picture(9_900)), "曲/歌手/true");
    }

    #[test]
    fn song_already_playing_is_matched_by_its_toast() {
        let mut playing = Playing::new(None, song("曲", ""));
        assert_eq!(best(&playing, picture(5_000)), "曲//false");
        playing.heard = heard("曲", "歌手", 5_000);
        assert_eq!(best(&playing, picture(5_000)), "曲/歌手/true");
        assert_eq!(
            best(&playing, picture(60_000)),
            "曲/歌手/false",
            "次の曲の絵"
        );
    }

    #[test]
    fn repeated_news_of_the_same_song_changes_nothing() {
        let playing = changed(song("曲", ""), 10_000, None);
        for (given, millis, expected) in [
            (song("曲", ""), 60_000, true),
            (song("曲2", ""), 10_200, true),
            (song("曲2", ""), 60_000, false),
            (song("曲", "歌手"), 60_000, false),
        ] {
            let found = playing.includes(at(millis), &given);
            assert_eq!(found, expected, "{} {millis}", given.title);
        }
        // 同じ歌手の、次の曲かもしれない。
        let playing = changed(song("", "歌手"), 10_000, None);
        assert!(!playing.includes(at(60_000), &song("", "歌手")));
    }
}
