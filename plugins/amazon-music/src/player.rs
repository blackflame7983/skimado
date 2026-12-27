//! Amazon Music が Windows に渡している、再生の情報（SMTC）。

use std::{sync::mpsc::Sender, time::SystemTime};

use skimado_plugin::is_amazon_music;
use windows::{
    Foundation::TypedEventHandler,
    Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager as Manager,
    },
    core::Result,
};

use crate::song::Song;

pub enum Event {
    /// 再生しているアプリが、増えたか減った。
    Players,
    /// この時刻に、Amazon Music の曲が変わった。
    Changed(SystemTime),
}

/// 再生しているアプリの一覧。
pub struct Players {
    manager: Manager,
    events: Sender<Event>,
}

impl Players {
    /// 一覧の変化を `events` に知らせる。知らせは、このプロセスが終わるまで続く。
    pub fn open(events: Sender<Event>) -> Result<Self> {
        let manager = Manager::RequestAsync()?.join()?;
        let sender = events.clone();
        manager.SessionsChanged(&TypedEventHandler::new(move |_, _| {
            // 失敗するのは、終わるときだけ。
            let _ = sender.send(Event::Players);
            Ok(())
        }))?;
        Ok(Self { manager, events })
    }

    /// 動いている Amazon Music。曲が変わると、`events` に知らせる。
    pub fn find(&self) -> Result<Option<Player>> {
        for session in self.manager.GetSessions()? {
            // 調べる間に閉じたアプリは、飛ばす。
            let Ok(app_id) = session.SourceAppUserModelId() else {
                continue;
            };
            let app_id = app_id.to_string();
            if is_amazon_music(&app_id) {
                return Player::watch(session, app_id, self.events.clone()).map(Some);
            }
        }
        Ok(None)
    }
}

/// Amazon Music のセッション。破棄すると、知らせるのをやめる。
pub struct Player {
    session: Session,
    token: i64,
    pub app_id: String,
}

impl Player {
    fn watch(session: Session, app_id: String, events: Sender<Event>) -> Result<Self> {
        let token = session.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
            // 失敗するのは、終わるときだけ。
            let _ = events.send(Event::Changed(SystemTime::now()));
            Ok(())
        }))?;
        Ok(Self {
            session,
            token,
            app_id,
        })
    }

    /// 渡された曲名と歌手。片方か両方が、空のことがある。
    pub fn song(&self) -> Result<Song> {
        // 曲をまだ渡していないときと、閉じている途中は、失敗する。
        let Ok(track) = self
            .session
            .TryGetMediaPropertiesAsync()
            .and_then(|track| track.join())
        else {
            return Ok(Song::default());
        };
        Ok(Song {
            title: track.Title()?.to_string(),
            artist: track.Artist()?.to_string(),
        })
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        // 失敗するのは、アプリがもう閉じたときだけ。
        let _ = self.session.RemoveMediaPropertiesChanged(self.token);
    }
}
