//! 曲が変わったときに Amazon Music が出す通知。1行目が曲名、2行目が歌手、3行目がアルバム名。
//!
//! 通知の一覧を読むと、100 件で 5 秒ほどかかる。番号を決めて1件だけ読むなら、0.1 秒もかからない。
//! 番号は、どのアプリの通知でも、出た順に1つずつ増える【実測】。公開された決まりではないので、
//! たどれなければ一覧を読む。

use std::{
    error::Error,
    fmt,
    time::{Duration, SystemTime},
};

use windows::{
    Foundation::DateTime,
    UI::Notifications::{
        KnownNotificationBindings,
        Management::{UserNotificationListener as Listener, UserNotificationListenerAccessStatus},
        NotificationKinds, UserNotification,
    },
    core::Result,
};

use crate::song::{Moment, Song};

/// 消された通知の番号は、飛ばして読む。続けてこれだけなければ、まだ出ていないとみなす。
const GAP: u32 = 5;

/// 通知を読む許可がない。
#[derive(Debug)]
pub struct Denied;

impl fmt::Display for Denied {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("通知を読む許可がありません")
    }
}

impl Error for Denied {}

pub struct Toasts {
    listener: Listener,
    /// 最後に見た通知の番号。初めは、一覧を読むまでわからない。
    last: u32,
}

/// 通知を読む許可を求める。もう決まっていれば、画面は出ない。
pub fn ask_access() -> crate::Result<()> {
    let access = Listener::Current()?.RequestAccessAsync()?.join()?;
    allowed(access)
}

fn allowed(access: UserNotificationListenerAccessStatus) -> crate::Result<()> {
    match access == UserNotificationListenerAccessStatus::Allowed {
        true => Ok(()),
        false => Err(Denied.into()),
    }
}

/// 通知に書かれていた曲と、出た時刻。
#[derive(Clone)]
pub struct Heard {
    pub song: Song,
    pub at: SystemTime,
}

impl Toasts {
    /// 許可がなければ、`Err`。
    pub fn open() -> crate::Result<Self> {
        let listener = Listener::Current()?;
        allowed(listener.GetAccessStatus()?)?;
        Ok(Self { listener, last: 0 })
    }

    /// 前に見た通知より後ろから、`moment` に変わった `song` の通知を探す。いくつもあれば、最後のもの。
    pub fn follow(&mut self, song: &Song, moment: Moment) -> Option<Heard> {
        // 番号がまだわからない。
        if self.last == 0 {
            return self.search(song, moment);
        }
        let mut found = None;
        while let Some(toast) = after(&mut self.last, |id| self.listener.GetNotification(id).ok()) {
            found = about(&toast, song, |at| moment.covers(at)).or(found);
        }
        found
    }

    /// `follow` と同じものを、残っている一覧から探す。遅いので、何度も呼ばない。
    pub fn search(&mut self, song: &Song, moment: Moment) -> Option<Heard> {
        let toasts = self.list().ok()?;
        let found = |toast| about(toast, song, |at| moment.covers(at));
        toasts.iter().rev().find_map(found)
    }

    /// 曲名が `song` と同じ通知を、残っている一覧から探す。いくつもあれば、最後のもの。
    pub fn search_title(&mut self, song: &Song) -> Option<Heard> {
        // 曲名がなくても、次の通知の番号がわかるように、一覧は読む。
        let toasts = self.list().ok()?;
        toasts
            .iter()
            .filter(|_| !song.title.is_empty())
            .rev()
            .find_map(|toast| about(toast, song, |_| true))
    }

    /// 残っている通知。古い順。
    fn list(&mut self) -> Result<Vec<UserNotification>> {
        let toasts = self
            .listener
            .GetNotificationsAsync(NotificationKinds::Toast)?
            .join()?;
        let mut toasts: Vec<_> = toasts
            .into_iter()
            .filter_map(|toast| Some((toast.Id().ok()?, toast)))
            .collect();
        toasts.sort_by_key(|(id, _)| *id);
        self.last = toasts.last().map_or(self.last, |(id, _)| *id);
        Ok(toasts.into_iter().map(|(_, toast)| toast).collect())
    }
}

/// `last` の次の通知。見つかれば、`last` をその番号に進める。
fn after<T>(last: &mut u32, read: impl Fn(u32) -> Option<T>) -> Option<T> {
    (1..=GAP).find_map(|step| {
        let id = last.checked_add(step)?;
        let toast = read(id)?;
        *last = id;
        Some(toast)
    })
}

/// `song` の通知なら、書かれている曲。`is_in_time` は、出た時刻が合うか。
///
/// 時刻の合わない通知と、ほかのアプリのものとわかる通知は、文を読まない。Amazon Music の通知は、
/// どのアプリのものかを Windows が答えられない【実測】。
fn about(
    toast: &UserNotification,
    song: &Song,
    is_in_time: impl Fn(SystemTime) -> bool,
) -> Option<Heard> {
    let at = time(toast.CreationTime().ok()?)?;
    if !is_in_time(at) || is_from_another_app(toast) {
        return None;
    }
    let [title, artist, _album] = <[String; 3]>::try_from(lines(toast).ok()?).ok()?;
    let heard = Song { title, artist };
    (heard.is_complete() && song.agrees_with(&heard)).then_some(Heard { song: heard, at })
}

fn is_from_another_app(toast: &UserNotification) -> bool {
    let app = toast.AppInfo().and_then(|app| app.AppUserModelId());
    app.is_ok_and(|app_id| !skimado_plugin::is_amazon_music(&app_id.to_string()))
}

fn lines(toast: &UserNotification) -> Result<Vec<String>> {
    toast
        .Notification()?
        .Visual()?
        .GetBinding(&KnownNotificationBindings::ToastGeneric()?)?
        .GetTextElements()?
        .into_iter()
        .map(|line| Ok(line.Text()?.to_string()))
        .collect()
}

/// WinRT の時刻は、1601 年からの 100 ナノ秒の数。
fn time(at: DateTime) -> Option<SystemTime> {
    const UNIX_EPOCH: i64 = 116_444_736_000_000_000;
    let ticks = u64::try_from(at.UniversalTime - UNIX_EPOCH).ok()?;
    let since =
        Duration::from_secs(ticks / 10_000_000) + Duration::from_nanos(ticks % 10_000_000 * 100);
    SystemTime::UNIX_EPOCH.checked_add(since)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removed_toasts_are_skipped_but_a_long_gap_is_the_end() {
        let read = |toasts: &'static [u32]| move |id| toasts.contains(&id).then_some(id);
        let mut last = 10;
        let mut found = Vec::new();
        while let Some(id) = after(&mut last, read(&[11, 12, 17, 23])) {
            found.push(id);
        }
        assert_eq!((found, last), (vec![11, 12, 17], 17));
        let mut last = u32::MAX;
        assert_eq!(after(&mut last, Some), None);
    }

    #[test]
    fn winrt_time_becomes_system_time() {
        let at = |ticks| {
            time(DateTime {
                UniversalTime: ticks,
            })
        };
        let expected = SystemTime::UNIX_EPOCH + Duration::from_millis(1_766_361_600_500);
        assert_eq!(at(134_108_352_005_000_000), Some(expected));
        assert_eq!(at(0), None);
    }
}
