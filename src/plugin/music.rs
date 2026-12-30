//! 再生中の曲を補う追加機能の、起動と受け取り。

use std::{
    fmt,
    sync::Arc,
    thread,
    time::{Duration, Instant, SystemTime},
};

use async_channel::Sender;
use gpui::{AsyncApp, Task};
use skimado_plugin::{Message, Track, is_amazon_music};

use super::{
    command,
    fill::{Extra, Fill, Show},
    process::{self, Running},
    reason,
};
use crate::{
    app::AppEvent,
    config::{Config, Plugin},
    platform::media::{NowPlaying, Remote, read_picture},
    text,
};

/// 曲が変わってから、追加機能を待つ時間。過ぎたら、アプリが知らせたまま出す。
const PATIENCE: Duration = Duration::from_secs(1);
/// 落ちた追加機能を、次に起動するまでの時間。
const RETRY_DELAY: Duration = Duration::from_secs(30);

/// 絵を読めないときに、やり直す回数と間隔。アプリが、まだ書いている途中のことがある。
const RETRIES: u32 = 4;
const RETRY_GAP: Duration = Duration::from_millis(150);

type Now = Option<(NowPlaying, Remote)>;

/// 追加機能から届いたこと。`run` は、何回目に起動したものか。
pub enum Event {
    Heard {
        run: u64,
        extra: Option<Extra>,
    },
    Ended {
        run: u64,
        problem: Option<String>,
    },
    /// `PATIENCE` を過ぎた。
    TimedOut,
}

/// ログに書かれるので、曲の情報は出さない。
impl fmt::Debug for Event {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Heard { run, extra } => write!(f, "Heard({run}, {extra:?})"),
            Self::Ended { run, problem } => write!(f, "Ended({run}, {problem:?})"),
            Self::TimedOut => f.write_str("TimedOut"),
        }
    }
}

/// 出す曲と、それを補う追加機能。
pub struct Music {
    events: Sender<AppEvent>,
    fill: Fill<Remote>,
    running: Option<Running>,
    /// 最後に起動したものが、何回目か。
    run: u64,
    /// 今の曲に変わった時刻。変わるところを見ていなければ `None`。
    changed_at: Option<SystemTime>,
    /// 落ちたあと、次に起動してよい時刻。
    retry_at: Option<Instant>,
    /// 待つのをやめるタイマー。待っている間だけある。
    waiting: Option<Task<()>>,
}

impl Music {
    pub fn new(events: Sender<AppEvent>) -> Self {
        Self {
            events,
            fill: Fill::default(),
            running: None,
            run: 0,
            changed_at: None,
            retry_at: None,
            waiting: None,
        }
    }

    /// アプリから `now` が届いた。返るのは、画面に出すもの。今のままでよければ `None`。
    pub fn play(&mut self, now: Now, config: &Config, cx: &AsyncApp) -> Option<Now> {
        let song = |now: &NowPlaying| (now.app_id.clone(), now.title.clone(), now.artist.clone());
        let next = now.as_ref().map(|(now, _)| now);
        match (self.fill.now().map(song), next.map(song)) {
            (Some(last), Some(next)) if last == next => {}
            (Some(last), Some(next)) if last.0 == next.0 => {
                self.changed_at = Some(SystemTime::now());
            }
            _ => self.changed_at = None,
        }
        let is_served = self.serve(next, config);
        let show = self.fill.play(now, is_served);
        self.settle(show, cx)
    }

    /// 設定が変わった。
    pub fn follow(&mut self, config: &Config, cx: &AsyncApp) -> Option<Now> {
        if config.plugins.contains(&Plugin::AmazonMusic) && config.has_media() {
            let now = self.fill.now().cloned();
            self.serve(now.as_ref(), config);
            return None;
        }
        self.retry_at = None;
        self.running.take()?;
        // 止めたものから遅れて届いても、受け取らない。
        self.run += 1;
        let show = self.fill.stop();
        self.settle(show, cx)
    }

    /// 追加機能から届いた。
    pub fn receive(&mut self, event: Event, cx: &AsyncApp) -> Option<Now> {
        let show = match event {
            Event::Heard { run, extra } if run == self.run => self.fill.hear(extra),
            Event::Ended { run, problem } if run == self.run => {
                self.running = None;
                if let Some(problem) = problem {
                    log::warn!("{problem}");
                    self.retry_at = Some(Instant::now() + RETRY_DELAY);
                }
                self.fill.stop()
            }
            Event::TimedOut => self.fill.give_up(),
            // 止めたものから、遅れて届いた。
            Event::Heard { .. } | Event::Ended { .. } => return None,
        };
        self.settle(show, cx)
    }

    /// `now` のアプリの分を補う追加機能を、要れば起動する。動いていれば `true`。
    ///
    /// ほかのアプリに切り替わっても、止めない。アプリが閉じれば、自分で終わる。
    fn serve(&mut self, now: Option<&NowPlaying>, config: &Config) -> bool {
        let is_wanted = config.plugins.contains(&Plugin::AmazonMusic)
            && now.is_some_and(|now| is_amazon_music(&now.app_id));
        if !is_wanted {
            return false;
        }
        let is_early = self.retry_at.is_some_and(|at| Instant::now() < at);
        if self.running.is_none() && !is_early {
            self.retry_at = None;
            self.start();
        }
        self.running.is_some()
    }

    fn start(&mut self) {
        self.run += 1;
        let (run, events) = (self.run, self.events.clone());
        let changed_at = self.changed_at;
        let started = command(Plugin::AmazonMusic).and_then(|mut command| {
            let changed_at =
                changed_at.and_then(|at| at.duration_since(SystemTime::UNIX_EPOCH).ok());
            command.args(changed_at.map(|at| at.as_millis().to_string()));
            Running::start(command, move |event| {
                let event = match event {
                    process::Event::Said(Message::Track(track)) => Event::Heard {
                        run,
                        extra: track.map(read),
                    },
                    process::Event::Said(Message::Problem(problem)) => {
                        return log::warn!("Amazon Music の追加機能: {problem:?}");
                    }
                    // 頼んでいない。
                    process::Event::Said(Message::Agents(_) | Message::Usage(_)) => return,
                    process::Event::Ended(ended) => Event::Ended {
                        run,
                        problem: match ended {
                            Ok(status) if status.success() => None,
                            Ok(status) => Some(text::plugin::music_stopped(status)),
                            Err(error) => Some(reason(error)),
                        },
                    },
                };
                // 受け手がなくなるのは、終了するときだけ。
                let _ = events.try_send(AppEvent::Music(event));
            })
        });
        self.running = started
            .inspect_err(|error| log::error!("追加機能のスレッドを作れません: {error}"))
            .ok();
    }

    fn settle(&mut self, show: Show<Remote>, cx: &AsyncApp) -> Option<Now> {
        match show {
            Show::Now(now) => {
                self.waiting = None;
                Some(now)
            }
            Show::Wait => {
                // 続けて変わっても、延ばさない。
                self.waiting.get_or_insert_with(|| {
                    let events = self.events.clone();
                    cx.spawn(async move |cx| {
                        cx.background_executor().timer(PATIENCE).await;
                        // 受け手がなくなるのは、終了するときだけ。
                        let _ = events.try_send(AppEvent::Music(Event::TimedOut));
                    })
                });
                None
            }
        }
    }
}

/// 読めるまで、少し待ってやり直す。
fn retry<T, E>(mut read: impl FnMut() -> Result<T, E>) -> Result<T, E> {
    for _ in 0..RETRIES {
        if let Ok(found) = read() {
            return Ok(found);
        }
        thread::sleep(RETRY_GAP);
    }
    read()
}

/// 絵のファイルを読む。追加機能のスレッドで動く。
fn read(track: Track) -> Extra {
    let artwork = track.artwork.and_then(|path| {
        retry(|| read_picture(&path))
            .inspect_err(|error| log::warn!("追加機能の絵を読めません: {error}"))
            .ok()
    });
    Extra {
        app_id: track.app_id,
        title: track.title,
        artist: track.artist,
        artwork: artwork.map(Arc::new),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_being_written_is_read_again() {
        let mut left = 2;
        let read = || {
            let is_ready = left == 0;
            left -= i32::from(!is_ready);
            is_ready.then_some("絵").ok_or("途中")
        };
        assert_eq!(retry(read), Ok("絵"));
        assert_eq!(retry(|| Err::<(), _>("壊れている")), Err("壊れている"));
    }
}
