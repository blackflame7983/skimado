//! 再生中の曲と、再生の操作。
//!
//! 再生アプリが Windows に渡している情報（SMTC）を読む。応答しないアプリが1つあるだけで、Windows は
//! 一部の呼び出しを 10 秒待たせてから失敗にする。画面を止めないように、専用のスレッドで待つ。

use crate::text;

use std::{
    cell::Cell,
    convert::Infallible,
    fmt, fs,
    future::poll_fn,
    path::Path,
    pin::pin,
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    task::{Context, Poll, Wake, Waker},
    thread::{self, Thread},
    time::{Duration, SystemTime},
};

use log::Level;
use windows::{
    Foundation::{TimeSpan, TypedEventHandler},
    Graphics::Imaging::{
        BitmapAlphaMode, BitmapDecoder, BitmapInterpolationMode, BitmapPixelFormat,
        BitmapTransform, ColorManagementMode, ExifOrientationMode,
    },
    Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackControls as Controls,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
    },
    Storage::Streams::{DataWriter, IRandomAccessStream, InMemoryRandomAccessStream},
    Win32::Foundation::{E_FAIL, ERROR_NOT_READY, STG_E_MEDIUMFULL},
    core::{Error, Interface as _, Result, RuntimeType},
};

use super::{apps, icon::Icon};

/// 絵の一辺の上限。物理ピクセル。ドックの厚さの既定が 240 なので、これより大きくは描かない。
const ARTWORK_SIZE: u32 = 256;

const RETRY_DELAY: Duration = Duration::from_secs(1);

/// これより長いものは、終わりのない放送とみなす。
const LONGEST: Duration = Duration::from_secs(24 * 60 * 60);
/// `windows` の時刻の始まり（1601 年）から、1970 年までの、100 ナノ秒の数。
const EPOCH: i64 = 116_444_736_000_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaCommand {
    Previous,
    /// 再生と一時停止を切り替える。
    Toggle,
    Next,
}

#[derive(Clone, PartialEq, Eq)]
pub struct NowPlaying {
    /// アプリの AppUserModelId。
    pub app_id: String,
    /// アプリのアイコンを読むために、`icon::load` に渡すもの。見つからなければ `None`。
    pub icon: Option<Arc<str>>,
    /// アプリが渡していなければ、空。歌手も同じ。
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub can_previous: bool,
    pub can_toggle: bool,
    pub can_next: bool,
    /// 一辺が `ARTWORK_SIZE` までの絵。縦横比は、元のまま。
    pub artwork: Option<Arc<Icon>>,
    /// 長さを渡さないアプリと、終わりのない放送では `None`。
    pub timeline: Option<Timeline>,
}

/// 曲の長さと、`updated` のときの位置。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timeline {
    pub length: Duration,
    position: Duration,
    updated: SystemTime,
    /// 1秒に進む長さ。止まっていれば 0。
    speed: Duration,
    /// 位置を変えられるか。
    pub can_seek: bool,
    /// アプリが渡したままの、位置と時刻。
    told: [i64; 2],
}

impl Timeline {
    /// `now` の位置。アプリは、たまにしか位置を知らせないので、進んだ分を足す。
    pub fn position(&self, now: SystemTime) -> Duration {
        let passed = now.duration_since(self.updated).unwrap_or_default();
        let moved = self.speed.as_secs_f64() * passed.min(LONGEST).as_secs_f64();
        (self.position + Duration::from_secs_f64(moved)).min(self.length)
    }

    /// 前に読んだ `last` から、アプリが位置を知らせ直していなければ、`now` の位置から続ける。
    ///
    /// 一時停止と再開だけを知らせるアプリがある。前の知らせから数え直すと、止めたときに戻り、再開した
    /// ときに、止めていた分だけ飛ぶ。
    fn following(self, last: Option<Self>, now: SystemTime) -> Self {
        match last.filter(|last| (last.told, last.length) == (self.told, self.length)) {
            Some(last) if last.speed == self.speed => Self {
                can_seek: self.can_seek,
                ..last
            },
            Some(last) => self.moved_to(last.position(now), now),
            None => self,
        }
    }

    /// 1秒に進む長さ。
    pub fn speed(&self) -> Duration {
        self.speed
    }

    /// `at` に、`position` へ移ったもの。
    pub fn moved_to(self, position: Duration, at: SystemTime) -> Self {
        Self {
            position,
            updated: at,
            ..self
        }
    }

    #[cfg(test)]
    pub fn new(length: u64, position: u64, updated: SystemTime, is_playing: bool) -> Self {
        Self {
            length: Duration::from_secs(length),
            position: Duration::from_secs(position),
            updated,
            speed: Duration::from_secs(is_playing.into()),
            can_seek: true,
            told: [0; 2],
        }
    }
}

/// イベントはログに書かれる。何を聴いているかを残さないように、曲の情報は出さない。
impl fmt::Debug for NowPlaying {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_struct("NowPlaying")
            .field("app_id", &self.app_id)
            .field("playing", &self.playing)
            .field("can_previous", &self.can_previous)
            .field("can_toggle", &self.can_toggle)
            .field("can_next", &self.can_next)
            .finish_non_exhaustive()
    }
}

/// 知らせたセッションへの、操作の送り先。`Media` を破棄したあとも使える。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remote(Session);

impl Remote {
    /// アプリが応答しないと 10 秒ほど戻らないので、バックグラウンドのスレッドから呼ぶ。
    pub fn send(&self, command: MediaCommand) -> Result<()> {
        let refused = || Error::new(E_FAIL, text::platform::media_refused());
        // 使えない操作も、閉じたセッションへの操作も、Windows は成功したと答える。
        if !command.is_enabled(&self.0.GetPlaybackInfo()?.Controls()?)? {
            return Err(refused());
        }
        let sent = match command {
            MediaCommand::Previous => self.0.TrySkipPreviousAsync(),
            MediaCommand::Toggle => self.0.TryTogglePlayPauseAsync(),
            MediaCommand::Next => self.0.TrySkipNextAsync(),
        }?
        .join()?;
        if sent { Ok(()) } else { Err(refused()) }
    }

    /// 曲の始めから数えた `position` へ移す。`send` と同じく、10 秒ほど戻らないことがある。
    pub fn seek(&self, position: Duration) -> Result<()> {
        let start = self.0.GetTimelineProperties()?.StartTime()?.Duration;
        let position = start + TimeSpan::from(position).Duration;
        match self.0.TryChangePlaybackPositionAsync(position)?.join()? {
            true => Ok(()),
            false => Err(Error::new(E_FAIL, text::platform::media_refused())),
        }
    }
}

impl MediaCommand {
    fn is_enabled(self, controls: &Controls) -> Result<bool> {
        match self {
            Self::Previous => controls.IsPreviousEnabled(),
            Self::Toggle => controls.IsPlayPauseToggleEnabled(),
            Self::Next => controls.IsNextEnabled(),
        }
    }
}

/// 専用のスレッドに届く通知。中身は運ばず、受け取った側が今の状態を読み直す。
#[derive(Debug, Clone, Copy)]
enum Event {
    /// 今のセッションか、セッションの一覧が変わった。
    Sessions,
    /// 見ているセッションの、曲か再生の状態が変わった。
    Changed,
    /// 見ているセッションの、再生位置だけが変わった。
    Moved,
    /// 待っている処理が進んだ。
    Woken,
    Stop,
}

/// 次に読み直すもの。後ろのものほど広い。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Stale {
    Nothing,
    Timeline,
    Everything,
}

/// 再生中の曲を知らせる。破棄すると、知らせるのをやめる。
pub struct Media {
    events: Sender<Event>,
    /// 破棄したか。`on_change` を呼ぶ間もロックし、破棄と入れ違いに呼ばれるのを防ぐ。
    stopped: Arc<Mutex<bool>>,
}

impl Media {
    /// Windows が選んだ、今のセッションを知らせる。なければ `None`。
    ///
    /// 始めたときの状態を1回、そのあとは変わるたびに知らせる。`on_change` は専用のスレッドで呼ばれ、
    /// `Media` を破棄したあとは呼ばれない。破棄は、呼んでいる途中の `on_change` が戻るのを待つので、
    /// その中で、破棄する側のスレッドを待ってはいけない。
    pub fn start(
        on_change: impl Fn(Option<(NowPlaying, Remote)>) + Send + 'static,
    ) -> Result<Self> {
        Self::start_with(|manager| optional(manager.GetCurrentSession()), on_change)
    }

    /// `select` が選ぶセッションを知らせる。
    fn start_with(
        select: impl Fn(&Manager) -> Result<Option<Session>> + Send + 'static,
        on_change: impl Fn(Option<(NowPlaying, Remote)>) + Send + 'static,
    ) -> Result<Self> {
        let (events, received) = mpsc::channel();
        let stopped = Arc::new(Mutex::new(false));
        thread::Builder::new().name("media".into()).spawn({
            let (events, stopped) = (events.clone(), stopped.clone());
            let on_change = move |now| {
                let stopped = stopped.lock().unwrap_or_else(PoisonError::into_inner);
                if !*stopped {
                    on_change(now);
                }
            };
            move || run(&select, &on_change, &events, &received)
        })?;
        Ok(Self { events, stopped })
    }
}

impl Drop for Media {
    fn drop(&mut self) {
        *self.stopped.lock().unwrap_or_else(PoisonError::into_inner) = true;
        // 失敗するのは、パニックしてスレッドがもうないときだけ。報告は、パニックフックに任せる。
        // スレッドの終わりは待たない。応答しないアプリがあると、通知の登録を外すだけで 10 秒かかる。
        let _ = self.events.send(Event::Stop);
    }
}

/// 待っている処理が進んだことを、専用のスレッドに知らせる。
struct Wakeup(Sender<Event>);

impl Wake for Wakeup {
    fn wake(self: Arc<Self>) {
        // 失敗するのは、スレッドが終わったときだけ。
        let _ = self.0.send(Event::Woken);
    }
}

/// 専用のスレッドの本体。`Stop` が届くまで動く。
///
/// COM は初期化せず、`windows` クレートに任せて MTA のままにする。STA にすると、ウィンドウの
/// メッセージを処理しない限り、絵を読む処理が終わらない。
fn run(
    select: &impl Fn(&Manager) -> Result<Option<Session>>,
    on_change: &impl Fn(Option<(NowPlaying, Remote)>),
    events: &Sender<Event>,
    received: &Receiver<Event>,
) {
    let waker = Waker::from(Arc::new(Wakeup(events.clone())));
    let mut cx = Context::from_waker(&waker);
    let Some((manager, _subscriptions)) = connect(events, received, &mut cx) else {
        return;
    };
    let mut shown = None;
    let mut show = |now: Option<(NowPlaying, Remote)>| {
        if shown.as_ref() != Some(&now) {
            on_change(now.clone());
            shown = Some(now);
        }
    };
    // 再生を始めたり止めたりしただけでも、セッションを選び直す知らせが届くので、ここで持つ。
    let line = Cell::new(None);
    loop {
        let session = select(&manager).unwrap_or_else(|error| {
            log::warn!("再生中のアプリがわかりません: {error}");
            None
        });
        let changed = Cell::new(Stale::Everything);
        // セッションを選び直すと、途中の読み取りもここで破棄される。遅れて終わっても、届く先がない。
        let mut watching = pin!(watch(session, (&changed, &line), events, &mut show));
        loop {
            let Poll::Pending = watching.as_mut().poll(&mut cx);
            match received.recv() {
                Ok(Event::Sessions) => break,
                Ok(Event::Changed) => changed.set(Stale::Everything),
                Ok(Event::Moved) => changed.set(changed.get().max(Stale::Timeline)),
                Ok(Event::Woken) => {}
                Ok(Event::Stop) | Err(_) => return,
            }
        }
    }
}

/// Windows の窓口につなぐ。できなければ、あとでやり直す。`Stop` が届いたら `None`。
fn connect(
    events: &Sender<Event>,
    received: &Receiver<Event>,
    cx: &mut Context,
) -> Option<(Manager, [Subscription; 2])> {
    // 失敗が続く間は、最初の1回だけをふだんのログに残す。
    let mut level = Level::Warn;
    loop {
        let mut opening = pin!(open(events));
        let error = loop {
            match opening.as_mut().poll(cx) {
                Poll::Ready(Ok(opened)) => return Some(opened),
                Poll::Ready(Err(error)) => break error,
                Poll::Pending => {}
            }
            if let Ok(Event::Stop) | Err(_) = received.recv() {
                return None;
            }
        };
        log::log!(
            level,
            "再生の情報を読めないので、あとでやり直します: {error}"
        );
        level = Level::Debug;
        if let Ok(Event::Stop) | Err(RecvTimeoutError::Disconnected) =
            received.recv_timeout(RETRY_DELAY)
        {
            return None;
        }
    }
}

async fn open(events: &Sender<Event>) -> Result<(Manager, [Subscription; 2])> {
    let manager = Manager::RequestAsync()?.await?;
    let current = manager.CurrentSessionChanged(&forward(events, Event::Sessions))?;
    let current = Subscription::new(&manager, current, Manager::RemoveCurrentSessionChanged);
    // 最後の1つが閉じたときにも選び直すように、一覧の変化も受け取る。
    let list = manager.SessionsChanged(&forward(events, Event::Sessions))?;
    let list = Subscription::new(&manager, list, Manager::RemoveSessionsChanged);
    Ok((manager, [current, list]))
}

/// セッションの内容を読んで `show` に渡し、変わるたびに繰り返す。
///
/// 読み終えるまで次を読まないので、続けて届いた通知は、1回の読み取りにまとまる。
async fn watch(
    session: Option<Session>,
    (changed, line): (&Cell<Stale>, &Cell<Option<Timeline>>),
    events: &Sender<Event>,
    show: &mut impl FnMut(Option<(NowPlaying, Remote)>),
) -> Infallible {
    // 読む前に登録する。逆にすると、その間の変化を見逃す。
    let _subscriptions = session.as_ref().map(|session| {
        subscribe(session, events)
            .inspect_err(|error| log::warn!("再生の変化を受け取れません: {error}"))
    });
    // アプリは、セッションが続く間は変わらない。
    let icon = session.as_ref().and_then(|session| {
        let id = session.SourceAppUserModelId().ok()?.to_string();
        apps::icon_source(&id).map(Arc::from)
    });
    let mut last: Option<(NowPlaying, Remote)> = None;
    loop {
        let stale = changed.replace(Stale::Nothing);
        last = match (&session, last) {
            // 位置は何度も届くので、曲と絵は読み直さない。
            (Some(session), Some((now, remote))) if stale == Stale::Timeline => {
                let timeline = read_timeline(session, line.get());
                Some((NowPlaying { timeline, ..now }, remote))
            }
            (Some(session), _) => read(session, icon.clone(), line.get())
                .await
                .inspect_err(|error| log::warn!("再生の状態を読めません: {error}"))
                .ok()
                .map(|now| (now, Remote(session.clone()))),
            (None, _) => None,
        };
        line.set(last.as_ref().and_then(|(now, _)| now.timeline));
        show(last.clone());
        // run が、通知のたびに進めるので、起こしてもらう必要はない。
        poll_fn(|_| match changed.get() {
            Stale::Nothing => Poll::Pending,
            Stale::Timeline | Stale::Everything => Poll::Ready(()),
        })
        .await;
    }
}

fn subscribe(session: &Session, events: &Sender<Event>) -> Result<[Subscription; 3]> {
    let track = session.MediaPropertiesChanged(&forward(events, Event::Changed))?;
    let track = Subscription::new(session, track, Session::RemoveMediaPropertiesChanged);
    let playback = session.PlaybackInfoChanged(&forward(events, Event::Changed))?;
    let playback = Subscription::new(session, playback, Session::RemovePlaybackInfoChanged);
    let moved = session.TimelinePropertiesChanged(&forward(events, Event::Moved))?;
    let moved = Subscription::new(session, moved, Session::RemoveTimelinePropertiesChanged);
    Ok([track, playback, moved])
}

/// 通知の登録。破棄すると外す。
struct Subscription(Box<dyn Fn() -> Result<()>>);

impl Subscription {
    fn new<T: Clone + 'static>(source: &T, token: i64, remove: fn(&T, i64) -> Result<()>) -> Self {
        let source = source.clone();
        Self(Box::new(move || remove(&source, token)))
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        if let Err(error) = (self.0)() {
            log::warn!("再生の通知の登録を外せません: {error}");
        }
    }
}

/// 通知が届いたら `event` を送る。Windows のスレッドプールで動く。
fn forward<S, A>(events: &Sender<Event>, event: Event) -> TypedEventHandler<S, A>
where
    S: RuntimeType + 'static,
    A: RuntimeType + 'static,
{
    let events = events.clone();
    TypedEventHandler::new(move |_, _| {
        // 失敗するのは、登録を外すのと入れ違いに届いたときだけ。
        let _ = events.send(event);
        Ok(())
    })
}

/// `last` は、前に読んだ位置。
async fn read(
    session: &Session,
    icon: Option<Arc<str>>,
    last: Option<Timeline>,
) -> Result<NowPlaying> {
    let playback = session.GetPlaybackInfo()?;
    let controls = playback.Controls()?;
    let mut now = NowPlaying {
        app_id: session.SourceAppUserModelId()?.to_string(),
        icon,
        title: String::new(),
        artist: String::new(),
        playing: playback.PlaybackStatus()? == PlaybackStatus::Playing,
        can_previous: MediaCommand::Previous.is_enabled(&controls)?,
        can_toggle: MediaCommand::Toggle.is_enabled(&controls)?,
        can_next: MediaCommand::Next.is_enabled(&controls)?,
        artwork: None,
        timeline: read_timeline(session, last),
    };
    // 曲がわからなくても操作はできるので、読めたところまでを使う。
    if let Err(error) = read_track(session, &mut now).await {
        log::warn!("{} の曲か絵を読めません: {error}", now.app_id);
    }
    Ok(now)
}

/// 今の長さと位置。読めなければ、渡さないアプリと同じにする。
fn read_timeline(session: &Session, last: Option<Timeline>) -> Option<Timeline> {
    let read = || -> Result<_> {
        let line = session.GetTimelineProperties()?;
        let playback = session.GetPlaybackInfo()?;
        let rate = match playback.PlaybackStatus()? {
            PlaybackStatus::Playing => {
                optional(playback.PlaybackRate())?.map_or(Ok(1.), |rate| rate.Value())?
            }
            _ => 0.,
        };
        Ok(timeline(
            [line.StartTime()?, line.EndTime()?, line.Position()?].map(|time| time.Duration),
            line.LastUpdatedTime()?.UniversalTime,
            rate,
            playback.Controls()?.IsPlaybackPositionEnabled()?,
        ))
    };
    read()
        .inspect_err(|error| log::debug!("再生位置を読めません: {error}"))
        .ok()
        .flatten()
        .map(|line| line.following(last, SystemTime::now()))
}

/// `start`、`end`、`position` と `updated` は、100 ナノ秒の数。
fn timeline(
    [start, end, position]: [i64; 3],
    updated: i64,
    rate: f64,
    can_seek: bool,
) -> Option<Timeline> {
    let span = |ticks: i64| Duration::from_nanos(ticks.max(0).unsigned_abs().saturating_mul(100));
    let length = span(end.saturating_sub(start));
    if length.is_zero() || length > LONGEST {
        return None;
    }
    let speed = Duration::try_from_secs_f64(rate).unwrap_or_default();
    Some(Timeline {
        length,
        position: span(position.saturating_sub(start)).min(length),
        // 時刻を渡さないアプリでは、今の位置とみなす。
        updated: match updated.saturating_sub(EPOCH) {
            ..=0 => SystemTime::now(),
            since => SystemTime::UNIX_EPOCH + span(since),
        },
        speed: speed.min(Duration::from_secs(16)),
        can_seek,
        told: [position, updated],
    })
}

/// `TryGetMediaPropertiesAsync` が返すのは、その時点の写しなので、題名と絵は必ず同じ曲のものになる。
async fn read_track(session: &Session, now: &mut NowPlaying) -> Result<()> {
    let mut track = session.TryGetMediaPropertiesAsync()?.await;
    // アプリの変更と重なると、まれにこの誤りになる。すぐに読み直せば読める。
    if matches!(&track, Err(error) if error.code() == STG_E_MEDIUMFULL) {
        track = session.TryGetMediaPropertiesAsync()?.await;
    }
    let track = match track {
        // アプリが、まだ曲を渡していない。
        Err(error) if error.code() == ERROR_NOT_READY.to_hresult() => return Ok(()),
        track => track?,
    };
    now.title = track.Title()?.to_string();
    now.artist = track.Artist()?.to_string();
    if let Some(picture) = optional(track.Thumbnail())? {
        let stream = picture.OpenReadAsync()?.await?;
        now.artwork = Some(Arc::new(decode(&stream.cast()?).await?));
    }
    Ok(())
}

/// `path` の絵。`NowPlaying` の絵と同じ大きさにする。読み終えるまで戻らない。
pub fn read_picture(path: &Path) -> Result<Icon> {
    let stream = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&stream)?;
    writer.WriteBytes(&fs::read(path)?)?;
    writer.StoreAsync()?.join()?;
    stream.Seek(0)?;
    block_on(decode(&stream.cast()?))
}

/// 今のスレッドで、`work` が終わるまで待つ。
pub fn block_on<T>(work: impl Future<Output = T>) -> T {
    struct Unpark(Thread);
    impl Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Waker::from(Arc::new(Unpark(thread::current())));
    let mut work = pin!(work);
    loop {
        if let Poll::Ready(output) = work.as_mut().poll(&mut Context::from_waker(&waker)) {
            return output;
        }
        thread::park();
    }
}

async fn decode(stream: &IRandomAccessStream) -> Result<Icon> {
    let decoder = BitmapDecoder::CreateAsync(stream)?.await?;
    let (width, height) = fit(decoder.PixelWidth()?, decoder.PixelHeight()?);
    let transform = BitmapTransform::new()?;
    transform.SetScaledWidth(width)?;
    transform.SetScaledHeight(height)?;
    transform.SetInterpolationMode(BitmapInterpolationMode::Fant)?;
    let pixels = decoder
        .GetPixelDataTransformedAsync(
            BitmapPixelFormat::Bgra8,
            BitmapAlphaMode::Straight,
            &transform,
            // 向きを直すと縦と横が入れ替わり、上で決めた大きさと合わなくなる。
            ExifOrientationMode::IgnoreExifOrientation,
            ColorManagementMode::ColorManageToSRgb,
        )?
        .await?;
    Ok(Icon {
        width,
        height,
        bgra: pixels.DetachPixelData()?.to_vec(),
    })
}

/// 縦横比を保って、長い方の辺を `ARTWORK_SIZE` までに縮める。拡大はしない。
fn fit(width: u32, height: u32) -> (u32, u32) {
    let longest = width.max(height);
    if longest <= ARTWORK_SIZE {
        return (width, height);
    }
    let shrink = |side: u32| {
        let side = u64::from(side) * u64::from(ARTWORK_SIZE) / u64::from(longest);
        side.max(1) as u32
    };
    (shrink(width), shrink(height))
}

/// WinRT は、「ない」を成功のコードと null で返す。`windows` クレートは、それを `Err` にする。
fn optional<T>(result: Result<T>) -> Result<Option<T>> {
    match result {
        Err(error) if error.code().is_ok() => Ok(None),
        result => result.map(Some),
    }
}

#[cfg(test)]
mod tests {
    use std::{sync::MutexGuard, thread::JoinHandle, time::Instant};

    use windows::{
        Graphics::Imaging::BitmapEncoder,
        Media::{
            MediaPlaybackStatus, MediaPlaybackType,
            PlaybackPositionChangeRequestedEventArgs as Requested, SystemMediaTransportControls,
            SystemMediaTransportControlsButton as Button,
            SystemMediaTransportControlsButtonPressedEventArgs as Pressed,
            SystemMediaTransportControlsTimelineProperties as Line,
        },
        Storage::Streams::RandomAccessStreamReference,
        Win32::{
            Foundation::{LPARAM, WPARAM},
            System::{Threading::GetCurrentThreadId, WinRT::ISystemMediaTransportControlsInterop},
            UI::{
                Shell::SetCurrentProcessExplicitAppUserModelID,
                WindowsAndMessaging::{
                    CreateWindowExW, DestroyWindow, DispatchMessageW, GetMessageW, MSG,
                    PostThreadMessageW, WINDOW_EX_STYLE, WM_QUIT, WS_POPUP,
                },
            },
        },
        core::{HSTRING, Ref, factory, h, w},
    };

    use super::*;

    const APP_ID: &str = "Skimado.MediaTest";
    const WAIT: Duration = Duration::from_secs(3);

    type Shown = Option<(NowPlaying, Remote)>;

    /// ほかの試験のセッションが見えないように、1つずつ動かす。セッションを出す試験は、始めに呼ぶ。
    fn alone() -> MutexGuard<'static, ()> {
        static ALONE: Mutex<()> = Mutex::new(());
        ALONE.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// 試験用の再生アプリ。音は出さない。破棄すると、セッションが消える。
    struct Player {
        controls: SystemMediaTransportControls,
        pressed: Receiver<Button>,
        thread_id: u32,
        thread: Option<JoinHandle<()>>,
    }

    impl Player {
        /// 一時停止した状態で出す。再生中にすると、利用者が音楽を聴いていても、メディアキーの行き先が
        /// このアプリに変わる。
        fn open() -> Self {
            // SAFETY: 渡す文字列は、呼び出しのあとまで生きている。
            unsafe { SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(APP_ID)) }.unwrap();
            let (opened, window) = mpsc::channel();
            let thread = thread::spawn(move || run_window(&opened));
            let (controls, thread_id) = window.recv().unwrap();
            let (press, pressed) = mpsc::channel();
            controls
                .ButtonPressed(&TypedEventHandler::new(move |_, args: Ref<Pressed>| {
                    let _ = press.send(args.ok()?.Button()?);
                    Ok(())
                }))
                .unwrap();
            controls.SetIsPlayEnabled(true).unwrap();
            controls.SetIsPauseEnabled(true).unwrap();
            controls.SetIsPreviousEnabled(true).unwrap();
            controls.SetIsNextEnabled(true).unwrap();
            controls
                .SetPlaybackStatus(MediaPlaybackStatus::Paused)
                .unwrap();
            controls.SetIsEnabled(true).unwrap();
            Self {
                controls,
                pressed,
                thread_id,
                thread: Some(thread),
            }
        }

        fn show(&self, title: &str, picture: Option<&RandomAccessStreamReference>) {
            let display = self.controls.DisplayUpdater().unwrap();
            display.SetType(MediaPlaybackType::Music).unwrap();
            let music = display.MusicProperties().unwrap();
            music.SetTitle(&HSTRING::from(title)).unwrap();
            music.SetArtist(h!("試験の歌手")).unwrap();
            display.SetThumbnail(picture).unwrap();
            display.Update().unwrap();
        }

        /// 秒で渡す。
        fn set_timeline(&self, length: u64, position: u64) {
            let line = Line::new().unwrap();
            let span = |seconds| TimeSpan::from(Duration::from_secs(seconds));
            line.SetEndTime(span(length)).unwrap();
            line.SetMaxSeekTime(span(length)).unwrap();
            line.SetPosition(span(position)).unwrap();
            self.controls.UpdateTimelineProperties(&line).unwrap();
        }

        fn set_playing(&self, playing: bool) {
            let status = match playing {
                true => MediaPlaybackStatus::Playing,
                false => MediaPlaybackStatus::Paused,
            };
            self.controls.SetPlaybackStatus(status).unwrap();
        }
    }

    impl Drop for Player {
        fn drop(&mut self) {
            let _ = self.controls.SetIsEnabled(false);
            // SAFETY: ポインターを渡さない。失敗するのは、スレッドがもうないときだけ。
            let _ = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
            let _ = self.thread.take().map(JoinHandle::join);
        }
    }

    /// 操作の受け口になるウィンドウを、表示せずに持ち続ける。
    ///
    /// `GetForWindow` は、メッセージ専用のウィンドウを受け付けない。ふつうのウィンドウには一斉通知が
    /// 届くので、ほかのアプリを待たせないように、メッセージを処理し続ける。
    fn run_window(opened: &Sender<(SystemMediaTransportControls, u32)>) {
        // SAFETY: クラス名は NUL で終わる定数。ウィンドウもメッセージも、このスレッドだけが使う。
        unsafe {
            let window = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("Static"),
                None,
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let interop =
                factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()
                    .unwrap();
            let controls = interop.GetForWindow(window).unwrap();
            opened.send((controls, GetCurrentThreadId())).unwrap();
            let mut message = MSG::default();
            while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                DispatchMessageW(&message);
            }
            let _ = DestroyWindow(window);
        }
    }

    /// 製品と同じ経路で、`Player` のセッションだけを見る。利用者のアプリには触らない。
    fn watch_player() -> (Media, Receiver<Shown>) {
        let (shown, received) = mpsc::channel();
        let select = |manager: &Manager| {
            let mut sessions = manager.GetSessions()?.into_iter();
            Ok(sessions.find(|session| {
                session
                    .SourceAppUserModelId()
                    .is_ok_and(|app_id| app_id == APP_ID)
            }))
        };
        let media = Media::start_with(select, move |now| {
            let _ = shown.send(now);
        });
        (media.unwrap(), received)
    }

    /// 条件に合う知らせが届くまで待つ。
    fn wait(
        received: &Receiver<Shown>,
        what: &str,
        wanted: impl Fn(&NowPlaying) -> bool,
    ) -> (NowPlaying, Remote) {
        let start = Instant::now();
        loop {
            let left = WAIT.saturating_sub(start.elapsed());
            match received.recv_timeout(left) {
                Ok(Some((now, remote))) if wanted(&now) => return (now, remote),
                Ok(_) => {}
                Err(_) => panic!("{what}が届かない"),
            }
        }
    }

    /// 1画素ずつ `color` で塗った PNG。
    fn picture(
        width: u32,
        height: u32,
        color: impl Fn(u32, u32) -> [u8; 4],
    ) -> RandomAccessStreamReference {
        let bgra: Vec<u8> = (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .flat_map(|(x, y)| color(x, y))
            .collect();
        let stream = InMemoryRandomAccessStream::new().unwrap();
        let png = BitmapEncoder::PngEncoderId().unwrap();
        let encoder = BitmapEncoder::CreateAsync(png, &stream).unwrap();
        let encoder = encoder.join().unwrap();
        encoder
            .SetPixelData(
                BitmapPixelFormat::Bgra8,
                BitmapAlphaMode::Straight,
                width,
                height,
                96.,
                96.,
                &bgra,
            )
            .unwrap();
        encoder.FlushAsync().unwrap().join().unwrap();
        RandomAccessStreamReference::CreateFromStream(&stream).unwrap()
    }

    fn first_pixel(now: &NowPlaying) -> Option<[u8; 4]> {
        now.artwork
            .as_ref()
            .map(|icon| icon.bgra[..4].try_into().unwrap())
    }

    fn decoded(picture: RandomAccessStreamReference) -> Result<Icon> {
        let stream = picture.OpenReadAsync()?.join()?;
        block_on(decode(&stream.cast()?))
    }

    #[test]
    fn picture_keeps_its_colors_transparency_and_orientation() {
        let [top, bottom] = [[10, 20, 200, 255], [200, 100, 50, 128]];
        let icon = decoded(picture(4, 2, |_, y| [top, bottom][y as usize])).unwrap();
        assert_eq!((icon.width, icon.height), (4, 2));
        assert_eq!(
            icon.bgra,
            [[top; 4], [bottom; 4]].as_flattened().as_flattened()
        );
    }

    #[test]
    fn large_picture_is_shrunk_without_distortion() {
        let icon = decoded(picture(1000, 500, |_, _| [1, 2, 3, 255])).unwrap();
        assert_eq!((icon.width, icon.height), (256, 128));
        assert_eq!(icon.bgra, [1, 2, 3, 255].repeat(256 * 128));
    }

    #[test]
    fn picture_in_a_file_is_read() {
        let icon = read_picture(Path::new("assets/skimado.ico")).unwrap();
        assert!(icon.width > 0 && icon.width == icon.height);
        assert!(read_picture(Path::new("Cargo.toml")).is_err());
        assert!(read_picture(Path::new("assets/no-such-file")).is_err());
    }

    #[test]
    fn broken_picture_is_an_error() {
        let empty = InMemoryRandomAccessStream::new().unwrap();
        assert!(decoded(RandomAccessStreamReference::CreateFromStream(&empty).unwrap()).is_err());
    }

    #[test]
    fn picture_never_grows_or_vanishes() {
        assert_eq!(fit(64, 48), (64, 48));
        assert_eq!(fit(256, 256), (256, 256));
        assert_eq!(fit(600, 1200), (128, 256));
        assert_eq!(fit(5000, 3), (256, 1));
    }

    #[test]
    fn position_advances_from_the_last_report_until_the_end() {
        const SECOND: i64 = 10_000_000;
        let at = |seconds| SystemTime::UNIX_EPOCH + Duration::from_secs(seconds);
        let reported = EPOCH + 1000 * SECOND;
        // 100 秒の所から始まる、200 秒の曲の、30 秒目。
        let times = [100, 300, 130].map(|time| time * SECOND);
        for (rate, passed, expected) in [
            (1., 0, 30.),
            (1., 5, 35.),
            (1.5, 10, 45.),
            (0., 50, 30.),
            (1., 1000, 200.),
            // 壊れた速さ。
            (f64::NAN, 5, 30.),
            (-1., 5, 30.),
        ] {
            let line = timeline(times, reported, rate, true).unwrap();
            assert_eq!(line.length, Duration::from_secs(200));
            let position = line.position(at(1000 + passed)).as_secs_f64();
            assert_eq!(position, expected, "{rate} {passed}");
        }
        // PC の時計が戻った。
        let line = timeline(times, reported, 1., true).unwrap();
        assert_eq!(line.position(at(900)), Duration::from_secs(30));
    }

    /// 一時停止と再開を知らせても、位置を知らせ直さないアプリ。
    #[test]
    fn pause_and_resume_continue_from_where_the_bar_was() {
        const SECOND: i64 = 10_000_000;
        let at = |seconds| SystemTime::UNIX_EPOCH + Duration::from_secs(seconds);
        let told = |position, time, rate| {
            let times = [0, 200, position].map(|time| time * SECOND);
            timeline(times, EPOCH + time * SECOND, rate, true).unwrap()
        };
        let seconds = |line: Timeline, time| line.position(at(time)).as_secs();
        let playing = told(30, 1000, 1.);
        let paused = told(30, 1000, 0.).following(Some(playing), at(1010));
        assert_eq!([1010, 1050].map(|time| seconds(paused, time)), [40, 40]);
        let again = told(30, 1000, 0.).following(Some(paused), at(1050));
        assert_eq!(again, paused, "同じ知らせ");
        let resumed = told(30, 1000, 1.).following(Some(paused), at(1060));
        assert_eq!([1060, 1065].map(|time| seconds(resumed, time)), [40, 45]);
        // 知らせ直したら、それに従う。
        let moved = told(90, 1070, 1.).following(Some(resumed), at(1070));
        assert_eq!(seconds(moved, 1071), 91);
    }

    #[test]
    fn timeline_without_an_end_is_dropped() {
        for times in [[0, 0, 0], [0, 0, 50], [50, 10, 0], [0, i64::MAX, 0]] {
            assert_eq!(timeline(times, 0, 1., true), None, "{times:?}");
        }
        // 時刻を渡さないアプリでも、終わりまで飛ばない。
        let line = timeline([0, 1_000_000_000, 0], 0, 1., true).unwrap();
        assert!(line.position(SystemTime::now()) < Duration::from_secs(5));
    }

    #[test]
    fn log_shows_the_app_but_not_the_music() {
        let now = NowPlaying {
            app_id: "Some.App".into(),
            icon: Some(r"C:\秘密の場所\app.exe".into()),
            title: "秘密の曲".into(),
            artist: "秘密の歌手".into(),
            playing: true,
            can_previous: true,
            can_toggle: true,
            can_next: true,
            artwork: None,
            timeline: None,
        };
        let log = format!("{now:?}");
        assert!(log.contains("Some.App"));
        assert!(!log.contains("秘密"), "{log}");
    }

    /// 実行: `cargo test media -- --ignored`（試験用のセッションを数秒出す。音は出ない）
    #[test]
    #[ignore = "Windows の再生の一覧に、試験用のセッションを出す"]
    fn session_is_followed_and_controlled_until_it_closes() {
        let _alone = alone();
        let (media, received) = watch_player();
        // 前の試験のセッションは、少し遅れて消える。
        while received.recv_timeout(WAIT).expect("始めの状態").is_some() {}

        let player = Player::open();
        wait(&received, "曲のないセッション", |now| {
            now.title.is_empty()
        });
        let [red, blue] = [[0, 0, 255, 255], [255, 0, 0, 255]];
        player.show("曲1", Some(&picture(300, 300, |_, _| red)));
        let (first, remote) = wait(&received, "曲1と絵", |now| first_pixel(now) == Some(red));
        assert_eq!(
            (&*first.app_id, &*first.title, &*first.artist),
            (APP_ID, "曲1", "試験の歌手")
        );
        assert!(!first.playing && first.can_previous && first.can_toggle && first.can_next);

        // セッションがあるうちに始めたら、最初の知らせから内容がそろう。
        let (late, late_received) = watch_player();
        let (now, _) = late_received.recv_timeout(WAIT).unwrap().unwrap();
        assert!(now == first, "途中から始めた");
        drop(late);

        player.show("曲2", None);
        let (now, _) = wait(&received, "曲2", |now| now.title == "曲2");
        assert_eq!(first_pixel(&now), None, "前の曲の絵が残っている");
        player.show("曲3", Some(&picture(300, 300, |_, _| blue)));
        let (now, _) = wait(&received, "曲3と絵", |now| first_pixel(now).is_some());
        assert_eq!((&*now.title, first_pixel(&now)), ("曲3", Some(blue)));

        player.set_playing(true);
        wait(&received, "再生", |now| now.playing);
        remote.send(MediaCommand::Toggle).unwrap();
        assert_eq!(player.pressed.recv_timeout(WAIT), Ok(Button::Pause));
        player.set_playing(false);
        wait(&received, "一時停止", |now| !now.playing);
        for (command, button) in [
            (MediaCommand::Toggle, Button::Play),
            (MediaCommand::Previous, Button::Previous),
            (MediaCommand::Next, Button::Next),
        ] {
            remote.send(command).unwrap();
            assert_eq!(player.pressed.recv_timeout(WAIT), Ok(button), "{command:?}");
        }

        // 画面に出さない変化は、知らせない。
        player.controls.SetIsStopEnabled(true).unwrap();
        assert!(received.recv_timeout(Duration::from_millis(200)).is_err());

        player.controls.SetIsNextEnabled(false).unwrap();
        wait(&received, "次が使えない", |now| !now.can_next);
        assert!(remote.send(MediaCommand::Next).is_err());

        drop(player);
        let start = Instant::now();
        while received.recv_timeout(WAIT).unwrap().is_some() {
            assert!(start.elapsed() < WAIT, "セッションが消えない");
        }
        assert!(remote.send(MediaCommand::Toggle).is_err());

        drop(media);
        let player = Player::open();
        player.show("破棄のあと", None);
        // スレッドが終わると、送り手が消えて誤りになる。
        assert!(received.recv().is_err(), "破棄したのに知らせが届いた");
    }

    /// 実行: 上の試験と同じ。
    #[test]
    #[ignore = "Windows の再生の一覧に、試験用のセッションを出す"]
    fn position_is_followed_and_changed_without_reading_the_track_again() {
        let _alone = alone();
        let player = Player::open();
        let (request, requested) = mpsc::channel();
        player
            .controls
            .PlaybackPositionChangeRequested(&TypedEventHandler::new(
                move |_, args: Ref<Requested>| {
                    let _ = request.send(args.ok()?.RequestedPlaybackPosition()?);
                    Ok(())
                },
            ))
            .unwrap();
        player.show("曲", Some(&picture(300, 300, |_, _| [0, 0, 255, 255])));
        let (_media, received) = watch_player();
        let (first, _) = wait(&received, "曲と絵", |now| now.artwork.is_some());
        assert_eq!(first.timeline, None, "長さを渡していない");

        let seconds = Duration::from_secs;
        let position = |now: &NowPlaying| {
            let line = now.timeline?;
            Some((line.position(SystemTime::now()), line.length))
        };
        // 初めは、位置を変えられるようになった知らせも届くので、曲も読み直す。
        player.set_timeline(200, 50);
        let at = |position| Some((seconds(position), seconds(200)));
        let is_first = |now: &NowPlaying| position(now) == at(50);
        let (first, _) = wait(&received, "位置", is_first);
        thread::sleep(Duration::from_millis(300));
        let last = received.try_iter().flatten().last();
        let first = last.map_or(first, |(now, _)| now);
        player.set_timeline(200, 60);
        let (now, remote) = wait(&received, "次の位置", |now| position(now) == at(60));
        let [before, after] = [&first, &now].map(|now| now.artwork.as_ref().unwrap());
        assert!(Arc::ptr_eq(before, after), "絵を読み直した");
        assert!(now.timeline.unwrap().can_seek);

        remote.seek(seconds(120)).unwrap();
        let asked = requested.recv_timeout(WAIT).unwrap();
        assert_eq!(Duration::from(asked), seconds(120));

        // 状態だけが変わっても、バーは戻らない。
        player.set_playing(true);
        wait(&received, "再生", |now| now.playing);
        thread::sleep(Duration::from_millis(600));
        player.set_playing(false);
        let (now, _) = wait(&received, "一時停止", |now| !now.playing);
        assert!(position(&now).unwrap().0 >= Duration::from_millis(60_500));

        player.set_timeline(0, 0);
        wait(&received, "長さのない曲", |now| {
            now.timeline.is_none()
        });
    }

    /// 実行: 上の試験と同じ。
    #[test]
    #[ignore = "Windows の再生の一覧に、試験用のセッションを出す"]
    fn rapid_changes_settle_on_the_last_one_and_never_mix() {
        let _alone = alone();
        let color = |track: u8| [track * 10, 0, 255 - track * 10, 255];
        let pictures: Vec<_> = (0..20)
            .map(|track| picture(300, 300, |_, _| color(track)))
            .collect();
        let player = Player::open();
        let (_media, received) = watch_player();
        for (track, picture) in pictures.iter().enumerate() {
            player.show(&track.to_string(), Some(picture));
        }
        let unmixed = |now: &NowPlaying| {
            let track = now.title.parse().ok();
            first_pixel(now).is_none_or(|pixel| track.map(color) == Some(pixel))
        };
        let (last, _) = wait(&received, "最後の曲と絵", |now| {
            assert!(unmixed(now), "別の曲の絵が付いた");
            now.title == "19" && now.artwork.is_some()
        });
        // 遅れて終わった読み取りが、あとから上書きしない。ほかのアプリのセッションが増減すると、同じ
        // 内容がもう一度届く。
        thread::sleep(Duration::from_millis(300));
        let settled = received
            .try_iter()
            .all(|shown| shown.is_some_and(|(now, _)| now == last));
        assert!(settled, "最後の状態から動いた");
    }
}
