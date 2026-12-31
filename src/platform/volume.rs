//! 全体の音量と、音を出すアプリごとの音量と、マイクの音量。マイクの音は読まない。
//!
//! 出力先が多いと、全部を調べるのに 200 ms を超えることがある。画面を止めないように、専用の
//! スレッドで読み、変える。

use std::{
    collections::HashMap,
    ffi::c_void,
    fmt, iter,
    path::Path,
    ptr,
    sync::{
        Arc,
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use log::Level;
use windows::{
    Win32::{
        Foundation::{ERROR_NOT_FOUND, PROPERTYKEY, S_OK},
        Media::Audio::{
            AUDIO_VOLUME_NOTIFICATION_DATA, AudioSessionDisconnectReason, AudioSessionState,
            AudioSessionStateActive, AudioSessionStateExpired, DEVICE_STATE, DEVICE_STATE_ACTIVE,
            EDataFlow, ERole,
            Endpoints::{
                IAudioEndpointVolume, IAudioEndpointVolumeCallback,
                IAudioEndpointVolumeCallback_Impl,
            },
            IAudioSessionControl, IAudioSessionControl2, IAudioSessionEvents,
            IAudioSessionEvents_Impl, IAudioSessionManager2, IAudioSessionNotification,
            IAudioSessionNotification_Impl, IMMDevice, IMMDeviceEnumerator, IMMNotificationClient,
            IMMNotificationClient_Impl, ISimpleAudioVolume, MMDeviceEnumerator, eCapture,
            eCommunications, eConsole, eMultimedia, eRender,
        },
        Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW},
        System::Com::{CLSCTX_ALL, CoCreateInstance},
    },
    core::{BOOL, GUID, HSTRING, Interface, PCWSTR, Ref, Result, implement, w},
};

use super::{
    apps,
    com::Apartment,
    process::{self, Process, text},
};

/// 変わったことを知らせる通知は、続けて届く。調べ直すまでに、これだけ待ってまとめる。
const SETTLE: Duration = Duration::from_millis(100);
const RETRY_DELAY: Duration = Duration::from_secs(5);
/// 一部の出力だけを読めないときに、続けてやり直す回数。いつも読めない出力があっても、調べ続けない。
const RETRIES: u32 = 3;

/// Skimado が変えたことの印。自分の変更は、通知を読み直さない。指で動かしている間に、少し前の
/// 値が画面に戻るのを防ぐ。
const OURS: GUID = GUID::from_u128(0x6d1f0c2e_7d0b_4a55_9c0e_3b8a51f2c7d4);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Volume {
    /// 0 から 1。
    pub level: f32,
    pub is_muted: bool,
}

/// 音を出すか、出したことのあるアプリ。
#[derive(Clone, PartialEq)]
pub struct App {
    /// 同じアプリなら、同じ文字。
    pub id: Arc<str>,
    pub name: Arc<str>,
    /// `icon::load` に渡すもの。
    pub icon: Arc<str>,
    pub volume: Volume,
    /// 今、音を出しているか。
    pub is_active: bool,
}

/// イベントはログに書かれる。使っているアプリを残さないように、名前と場所は出さない。
impl fmt::Debug for App {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_struct("App")
            .field("volume", &self.volume)
            .field("is_active", &self.is_active)
            .finish_non_exhaustive()
    }
}

/// 今の音量。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sound {
    /// 既定の出力の音量。出力先がなければ `None`。
    pub master: Option<Volume>,
    /// 既定のマイクの音量。マイクがなければ `None`。
    pub microphone: Option<Volume>,
    /// 名前の順。
    pub apps: Vec<App>,
}

/// 音量を変える相手。
#[derive(Clone, PartialEq, Eq)]
pub enum Line {
    Master,
    Microphone,
    /// `App::id`。
    App(Arc<str>),
}

/// `App` と同じ理由で、どのアプリかは出さない。
impl fmt::Debug for Line {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Self::Master => "Master",
            Self::Microphone => "Microphone",
            Self::App(_) => "App",
        })
    }
}

/// 専用のスレッドに届くもの。
enum Event {
    /// 出力先か、マイクか、アプリの一覧が変わった。
    Outputs,
    /// 音量か、音を出しているかどうかが変わった。
    Levels,
    SetLevel(Line, f32),
    SetMuted(Line, bool),
    Stop,
}

/// 音量を知らせて、変える。破棄すると、知らせるのをやめる。
pub struct Mixer(Sender<Event>);

impl Mixer {
    /// 始めたときの音量を1回、そのあとは変わるたびに知らせる。`on_change` は専用のスレッドで呼ぶ。
    ///
    /// `Mixer` から変えた音量は、うまくいけば知らせない。
    pub fn start(on_change: impl Fn(Sound) + Send + 'static) -> Result<Self> {
        let (events, received) = mpsc::channel();
        let sender = events.clone();
        thread::Builder::new()
            .name("volume".into())
            .spawn(move || run(&on_change, &sender, &received))?;
        Ok(Self(events))
    }

    /// 音量を 0 から 1 の `level` にする。消音していれば、解く。マイクの消音は、解かない。
    pub fn set_level(&self, line: Line, level: f32) {
        self.send(Event::SetLevel(line, level.clamp(0., 1.)));
    }

    pub fn set_muted(&self, line: Line, is_muted: bool) {
        self.send(Event::SetMuted(line, is_muted));
    }

    fn send(&self, event: Event) {
        // 失敗するのは、パニックしてスレッドがもうないときだけ。報告は、パニックフックに任せる。
        let _ = self.0.send(event);
    }
}

impl Drop for Mixer {
    fn drop(&mut self) {
        self.send(Event::Stop);
    }
}

/// 専用のスレッドの本体。`Stop` が届くまで動く。
fn run(on_change: &impl Fn(Sound), events: &Sender<Event>, received: &Receiver<Event>) {
    let _com = match Apartment::enter_shared() {
        Ok(com) => com,
        Err(error) => return log::error!("音量を読めません: {error}"),
    };
    let mut programs = Programs::default();
    // 画面が出しているはずの音量。わからなければ `None`。
    let mut shown = None;
    // 失敗が続く間は、最初の1回だけをふだんのログに残す。
    let mut level = Level::Warn;
    let mut retries = 0;
    loop {
        let started = Instant::now();
        let board = match Board::open(events, &mut programs) {
            Ok(board) => board,
            Err(error) => {
                log::log!(level, "音量を読めないので、あとでやり直します: {error}");
                level = Level::Debug;
                match pass(received, RETRY_DELAY) {
                    Passed::Stopped => return,
                    // 変えられなかったので、画面は、変わったつもりのまま。
                    Passed::Dropped => shown = None,
                    Passed::Quietly => {}
                }
                continue;
            }
        };
        level = Level::Warn;
        log::debug!(
            "音の出力 {} 台と、音の口 {} 個を調べました（{} ミリ秒）",
            board.outputs.len(),
            board.sessions().count(),
            started.elapsed().as_millis()
        );
        // 調べ直す時刻。続けて届いた知らせは、1回にまとめる。読めない出力があれば、何度かやり直す。
        let is_partial = board.has_failed && retries < RETRIES;
        retries = if is_partial { retries + 1 } else { 0 };
        let mut renew_at = is_partial.then(|| Instant::now() + RETRY_DELAY);
        // 画面に知らせる時刻。
        let mut show_at = Some(Instant::now());
        // 調べている間に頼まれた変更を、読む前に済ませる。逆にすると、変える前の値が画面に戻る。
        let mut arrived = newest(received.try_iter());
        loop {
            for event in arrived {
                let done = match event {
                    Event::Stop => return,
                    Event::Outputs => {
                        let at = Instant::now() + SETTLE;
                        renew_at = Some(renew_at.map_or(at, |last| last.min(at)));
                        continue;
                    }
                    Event::Levels => {
                        show_at = Some(Instant::now());
                        continue;
                    }
                    Event::SetLevel(line, level) => board.set_level(&line, level),
                    Event::SetMuted(line, is_muted) => board.set_muted(&line, is_muted),
                };
                // 画面はもう変わっているので、落ち着いてから1回だけ、実際の音量を知らせる。自分の変更は
                // 通知を受けないので、知らせないと、ほかが元に戻したことに気づけない。
                shown = None;
                show_at = Some(Instant::now() + SETTLE);
                if let Err(error) = done {
                    log::warn!("音量を変えられません: {error}");
                }
            }
            if show_at.is_some_and(|at| at <= Instant::now()) {
                show_at = None;
                let sound = board.sound();
                if shown.as_ref() != Some(&sound) {
                    on_change(sound.clone());
                    shown = Some(sound);
                }
            }
            if renew_at.is_some_and(|at| at <= Instant::now()) {
                break;
            }
            let next = [renew_at, show_at].into_iter().flatten().min();
            let first = match next {
                None => received.recv().map_err(|_| RecvTimeoutError::Disconnected),
                Some(at) => received.recv_timeout(at.saturating_duration_since(Instant::now())),
            };
            arrived = match first {
                Ok(first) => newest(iter::once(first).chain(received.try_iter())),
                Err(RecvTimeoutError::Timeout) => Vec::new(),
                Err(RecvTimeoutError::Disconnected) => return,
            };
        }
    }
}

/// `pass` の間に届いたもの。
enum Passed {
    Quietly,
    /// 音量を変えるよう頼まれたが、捨てた。
    Dropped,
    Stopped,
}

/// `time` の間、届いたものを捨てて待つ。
fn pass(received: &Receiver<Event>, time: Duration) -> Passed {
    let end = Instant::now() + time;
    let mut passed = Passed::Quietly;
    loop {
        match received.recv_timeout(end.saturating_duration_since(Instant::now())) {
            Ok(Event::Stop) | Err(RecvTimeoutError::Disconnected) => return Passed::Stopped,
            Ok(Event::SetLevel(..) | Event::SetMuted(..)) => passed = Passed::Dropped,
            Ok(Event::Outputs | Event::Levels) => {}
            Err(RecvTimeoutError::Timeout) => return passed,
        }
    }
}

/// たまっていた知らせのうち、同じ相手の音量は、最後のものだけを残す。
fn newest(events: impl Iterator<Item = Event>) -> Vec<Event> {
    let mut kept: Vec<Event> = Vec::new();
    for event in events {
        if let Event::SetLevel(line, _) = &event {
            // 間に消音があれば、順番が意味を持つ。
            let last = kept.last();
            if matches!(last, Some(Event::SetLevel(last, _)) if last == line) {
                kept.pop();
            }
        }
        kept.push(event);
    }
    kept
}

/// 調べた時点の、出力先とアプリ。通知の登録も持ち、破棄すると外す。
struct Board {
    master: Option<Endpoint>,
    /// 通話用とふつう用の、既定のマイク。同じものなら、2つとも同じものを指す。
    microphones: Vec<Endpoint>,
    outputs: Vec<Output>,
    /// 読めない出力があったか。出力先が1台もないときは含まない。
    has_failed: bool,
    _watch: OutputWatching,
}

/// 出力かマイクの、全体の音量。
struct Endpoint {
    volume: IAudioEndpointVolume,
    callback: IAudioEndpointVolumeCallback,
}

struct Output {
    manager: IAudioSessionManager2,
    callback: IAudioSessionNotification,
    sessions: Vec<Session>,
}

/// アプリの、音の口。1つのアプリがいくつも持つことがある。
struct Session {
    program: Program,
    control: IAudioSessionControl,
    volume: ISimpleAudioVolume,
    callback: IAudioSessionEvents,
}

impl Board {
    fn open(events: &Sender<Event>, programs: &mut Programs) -> Result<Self> {
        // SAFETY: 引数は定数だけ。COM は `run` が初期化している。
        let devices: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }?;
        // 調べる前に登録する。逆にすると、その間の変化を見逃す。
        let watch = OutputWatching::new(devices.clone(), events)?;
        let mut has_failed = false;
        // SAFETY: ポインターを渡さない。
        let default = unsafe { devices.GetDefaultAudioEndpoint(eRender, eMultimedia) };
        let master = default
            .and_then(|device| Endpoint::open(&device, events))
            .inspect_err(|error| {
                // 出力先が1台もなければ、必ずこの誤りになる。
                has_failed = error.code() != ERROR_NOT_FOUND.to_hresult();
                log::debug!("既定の出力を読めません: {error}");
            })
            .ok();
        // 片方だけを読めたことにすると、もう片方が入っていても、オフに見える。
        let microphones = [eCommunications, eConsole]
            .into_iter()
            .map(|role| {
                // SAFETY: ポインターを渡さない。
                let device = unsafe { devices.GetDefaultAudioEndpoint(eCapture, role) }?;
                Endpoint::open(&device, events)
            })
            .collect::<Result<Vec<_>>>()
            .inspect_err(|error| {
                has_failed |= error.code() != ERROR_NOT_FOUND.to_hresult();
                log::debug!("既定のマイクを読めません: {error}");
            })
            .unwrap_or_default();
        // SAFETY: 引数は定数だけ。
        let active = unsafe { devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) }?;
        // SAFETY: ポインターを渡さない。
        let count = unsafe { active.GetCount() }?;
        programs.start();
        let outputs = (0..count)
            .filter_map(|index| {
                // SAFETY: ポインターを渡さない。
                unsafe { active.Item(index) }
                    .and_then(|device| Output::open(&device, events, programs))
                    .inspect_err(|error| {
                        has_failed = true;
                        log::debug!("出力 {index} を調べられません: {error}");
                    })
                    .ok()
            })
            .collect();
        Ok(Self {
            master,
            microphones,
            outputs,
            has_failed,
            _watch: watch,
        })
    }

    fn sessions(&self) -> impl Iterator<Item = &Session> {
        self.outputs.iter().flat_map(|output| &output.sessions)
    }

    fn sound(&self) -> Sound {
        let mut apps: Vec<App> = Vec::new();
        for session in self.sessions() {
            // 読めないのは、アプリが終わったところ。
            let Ok(Some((volume, is_active))) = session.read() else {
                continue;
            };
            let program = &session.program;
            match apps.iter_mut().find(|app| app.id == program.id) {
                Some(app) => {
                    app.volume = together(app.volume, volume);
                    app.is_active |= is_active;
                }
                None => apps.push(App {
                    id: program.id.clone(),
                    name: program.name.clone(),
                    icon: program.icon.clone(),
                    volume,
                    is_active,
                }),
            }
        }
        apps.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
        Sound {
            master: self.master.as_ref().and_then(|master| master.read().ok()),
            microphone: self.microphone(),
            apps,
        }
    }

    /// 既定のマイクを合わせた音量。片方でも読めなければ `None`。
    fn microphone(&self) -> Option<Volume> {
        let all: Result<Vec<_>> = self.microphones.iter().map(Endpoint::read).collect();
        all.ok()?.into_iter().reduce(together)
    }

    /// `line` の、出力かマイク。アプリなら空。
    fn endpoints(&self, line: &Line) -> &[Endpoint] {
        match line {
            Line::Master => self.master.as_slice(),
            Line::Microphone => &self.microphones,
            Line::App(_) => &[],
        }
    }

    fn set_level(&self, line: &Line, level: f32) -> Result<()> {
        let endpoints = self.endpoints(line);
        // どれかが失敗しても、残りを変える。
        endpoints
            .iter()
            // SAFETY: 渡す GUID は定数。
            .map(|Endpoint { volume, .. }| unsafe {
                volume.SetMasterVolumeLevelScalar(level, &OURS)
            })
            .fold(Ok(()), Result::and)?;
        // なぞっている間に、ほかのアプリがマイクをオフにしたのかもしれない。解くのは、押したときだけ。
        if *line != Line::Microphone {
            for endpoint in endpoints {
                endpoint.set_muted(false)?;
            }
        }
        self.each(line, |volume| {
            // SAFETY: 渡す GUID は定数。
            unsafe {
                volume.SetMasterVolume(level, &OURS)?;
                volume.SetMute(false, &OURS)
            }
        })
    }

    fn set_muted(&self, line: &Line, is_muted: bool) -> Result<()> {
        // どれかが失敗しても、残りを変える。
        self.endpoints(line)
            .iter()
            .map(|endpoint| endpoint.set_muted(is_muted))
            .fold(Ok(()), Result::and)?;
        self.each(line, |volume| {
            // SAFETY: 渡す GUID は定数。
            unsafe { volume.SetMute(is_muted, &OURS) }
        })
    }

    /// `line` の音の口を、全部変える。どれかが失敗しても残りを変えて、最初の誤りを返す。アプリでなければ何もしない。
    fn each(&self, line: &Line, change: impl Fn(&ISimpleAudioVolume) -> Result<()>) -> Result<()> {
        self.sessions()
            .filter(|session| matches!(line, Line::App(id) if *id == session.program.id))
            .map(|session| change(&session.volume))
            .fold(Ok(()), Result::and)
    }
}

/// 1つのアプリの2つの音の口か、2つのマイクを合わせた音量。どちらかが聞こえていれば、消音ではない。
fn together(a: Volume, b: Volume) -> Volume {
    match (a.is_muted, b.is_muted) {
        (true, false) => b,
        (false, true) => a,
        _ => Volume {
            level: a.level.max(b.level),
            ..a
        },
    }
}

impl Endpoint {
    fn open(device: &IMMDevice, events: &Sender<Event>) -> Result<Self> {
        let callback = EndpointCallback(events.clone()).into();
        // SAFETY: 登録したものは、Drop で外すまで Self が持つ。
        unsafe {
            let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
            volume.RegisterControlChangeNotify(&callback)?;
            Ok(Self { volume, callback })
        }
    }

    fn read(&self) -> Result<Volume> {
        // SAFETY: ポインターを渡さない。
        unsafe {
            Ok(Volume {
                level: self.volume.GetMasterVolumeLevelScalar()?,
                is_muted: self.volume.GetMute()?.as_bool(),
            })
        }
    }

    fn set_muted(&self, is_muted: bool) -> Result<()> {
        // SAFETY: 渡す GUID は定数。
        unsafe {
            if self.volume.GetMute()?.as_bool() != is_muted {
                self.volume.SetMute(is_muted, &OURS)?;
            }
        }
        Ok(())
    }
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        // SAFETY: open で登録したものを、1回だけ外す。
        let _ = unsafe { self.volume.UnregisterControlChangeNotify(&self.callback) };
    }
}

impl Output {
    fn open(device: &IMMDevice, events: &Sender<Event>, programs: &mut Programs) -> Result<Self> {
        let callback = NewSessionCallback(events.clone()).into();
        // SAFETY: 登録したものは、Drop で外すまで Self が持つ。
        let (mut output, list) = unsafe {
            let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
            manager.RegisterSessionNotification(&callback)?;
            let output = Self {
                manager,
                callback,
                sessions: Vec::new(),
            };
            // 一覧を1回読まないと、新しい口の通知が届かない。
            let list = output.manager.GetSessionEnumerator()?;
            (output, list)
        };
        // SAFETY: ポインターを渡さない。
        for index in 0..unsafe { list.GetCount() }? {
            // SAFETY: 同上。
            let session = unsafe { list.GetSession(index) }
                .and_then(|control| Session::open(control, events, programs));
            match session {
                Ok(session) => output.sessions.extend(session),
                // アプリが終わったところ。
                Err(error) => log::debug!("音の口を調べられません: {error}"),
            }
        }
        Ok(output)
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        // SAFETY: open で登録したものを、1回だけ外す。
        let _ = unsafe { self.manager.UnregisterSessionNotification(&self.callback) };
    }
}

impl Session {
    /// アプリのものでなければ `None`。
    fn open(
        control: IAudioSessionControl,
        events: &Sender<Event>,
        programs: &mut Programs,
    ) -> Result<Option<Self>> {
        let detail: IAudioSessionControl2 = control.cast()?;
        // SAFETY: ポインターを渡さない。
        let process = unsafe {
            if control.GetState()? == AudioSessionStateExpired
                || detail.IsSystemSoundsSession() == S_OK
            {
                return Ok(None);
            }
            detail.GetProcessId()?
        };
        // タイマーの音は、出さない。鳴るたびに、ほかのアプリの行が動くため。
        if process == std::process::id() && !cfg!(test) {
            return Ok(None);
        }
        let Some(program) = programs.find(process) else {
            return Ok(None);
        };
        let volume = control.cast()?;
        let callback = SessionCallback(events.clone()).into();
        // SAFETY: 登録したものは、Drop で外すまで Self が持つ。
        unsafe { control.RegisterAudioSessionNotification(&callback) }?;
        Ok(Some(Self {
            program,
            control,
            volume,
            callback,
        }))
    }

    /// 音量と、音を出しているか。終わった口なら `None`。
    fn read(&self) -> Result<Option<(Volume, bool)>> {
        // SAFETY: ポインターを渡さない。
        unsafe {
            let state = self.control.GetState()?;
            let volume = Volume {
                level: self.volume.GetMasterVolume()?,
                is_muted: self.volume.GetMute()?.as_bool(),
            };
            let is_active = state == AudioSessionStateActive;
            Ok((state != AudioSessionStateExpired).then_some((volume, is_active)))
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: open で登録したものを、1回だけ外す。
        let _ = unsafe {
            self.control
                .UnregisterAudioSessionNotification(&self.callback)
        };
    }
}

/// 出力先とマイクの変化の、通知の登録。
struct OutputWatching {
    devices: IMMDeviceEnumerator,
    callback: IMMNotificationClient,
}

impl OutputWatching {
    fn new(devices: IMMDeviceEnumerator, events: &Sender<Event>) -> Result<Self> {
        let callback = OutputCallback(events.clone()).into();
        // SAFETY: 登録したものは、Drop で外すまで Self が持つ。
        unsafe { devices.RegisterEndpointNotificationCallback(&callback) }?;
        Ok(Self { devices, callback })
    }
}

impl Drop for OutputWatching {
    fn drop(&mut self) {
        // SAFETY: new で登録したものを、1回だけ外す。
        let _ = unsafe {
            self.devices
                .UnregisterEndpointNotificationCallback(&self.callback)
        };
    }
}

/// 通知は Windows のスレッドで届く。待たせてはいけないので、専用のスレッドに送るだけにする。
///
/// 失敗するのは、登録を外すのと入れ違いに届いたときだけ。
fn tell(events: &Sender<Event>, event: Event) -> Result<()> {
    let _ = events.send(event);
    Ok(())
}

/// `context` が、自分の変更の印か。
///
/// # Safety
///
/// `context` は、null か、読める GUID を指す。
unsafe fn is_ours(context: *const GUID) -> bool {
    // SAFETY: 呼び出し側が約束する。
    let context = unsafe { context.as_ref() };
    context == Some(&OURS)
}

#[implement(IMMNotificationClient)]
struct OutputCallback(Sender<Event>);

impl IMMNotificationClient_Impl for OutputCallback_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        tell(&self.0, Event::Outputs)
    }

    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        tell(&self.0, Event::Outputs)
    }

    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        tell(&self.0, Event::Outputs)
    }

    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _: &PCWSTR) -> Result<()> {
        let used = [
            (eRender, eMultimedia),
            (eCapture, eCommunications),
            (eCapture, eConsole),
        ];
        match used.contains(&(flow, role)) {
            true => tell(&self.0, Event::Outputs),
            false => Ok(()),
        }
    }

    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

#[implement(IAudioEndpointVolumeCallback)]
struct EndpointCallback(Sender<Event>);

impl IAudioEndpointVolumeCallback_Impl for EndpointCallback_Impl {
    fn OnNotify(&self, change: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        // SAFETY: 呼ばれている間は、Windows の渡した値を指す。
        let is_ours = unsafe { is_ours(&raw const (*change).guidEventContext) };
        match is_ours {
            true => Ok(()),
            false => tell(&self.0, Event::Levels),
        }
    }
}

#[implement(IAudioSessionNotification)]
struct NewSessionCallback(Sender<Event>);

impl IAudioSessionNotification_Impl for NewSessionCallback_Impl {
    fn OnSessionCreated(&self, _: Ref<IAudioSessionControl>) -> Result<()> {
        tell(&self.0, Event::Outputs)
    }
}

#[implement(IAudioSessionEvents)]
struct SessionCallback(Sender<Event>);

impl IAudioSessionEvents_Impl for SessionCallback_Impl {
    fn OnDisplayNameChanged(&self, _: &PCWSTR, _: *const GUID) -> Result<()> {
        Ok(())
    }

    fn OnIconPathChanged(&self, _: &PCWSTR, _: *const GUID) -> Result<()> {
        Ok(())
    }

    fn OnSimpleVolumeChanged(&self, _: f32, _: BOOL, context: *const GUID) -> Result<()> {
        // SAFETY: Windows が渡すのは、null か、変えた側の印。
        match unsafe { is_ours(context) } {
            true => Ok(()),
            false => tell(&self.0, Event::Levels),
        }
    }

    fn OnChannelVolumeChanged(&self, _: u32, _: *const f32, _: u32, _: *const GUID) -> Result<()> {
        Ok(())
    }

    fn OnGroupingParamChanged(&self, _: *const GUID, _: *const GUID) -> Result<()> {
        Ok(())
    }

    fn OnStateChanged(&self, state: AudioSessionState) -> Result<()> {
        let event = match state == AudioSessionStateExpired {
            true => Event::Outputs,
            false => Event::Levels,
        };
        tell(&self.0, event)
    }

    fn OnSessionDisconnected(&self, _: AudioSessionDisconnectReason) -> Result<()> {
        tell(&self.0, Event::Outputs)
    }
}

/// 音を出しているプログラムの、見せ方。
#[derive(Clone)]
struct Program {
    id: Arc<str>,
    name: Arc<str>,
    icon: Arc<str>,
}

/// 調べたプログラム。名前はファイルから読むので、覚えておく。
#[derive(Default)]
struct Programs {
    /// 鍵は、実行ファイルかストアアプリの ID。
    known: HashMap<String, Program>,
    /// プロセスの番号と、その実行ファイルの名前と親。必要になったら調べる。
    processes: Option<HashMap<u32, (String, u32)>>,
}

impl Programs {
    /// 調べ始める。プロセスの番号は使い回されるので、前に調べたものは捨てる。
    fn start(&mut self) {
        self.processes = None;
    }

    fn find(&mut self, process: u32) -> Option<Program> {
        let process = self.host(process);
        let id = Process::open(process)?;
        let key = id.source()?;
        if let Some(program) = self.known.get(&key) {
            return Some(program.clone());
        }
        let name = match id.app_id() {
            Some(_) => apps::name_here(&key).ok(),
            None => description(&key),
        };
        let name = name.filter(|name| !name.trim().is_empty()).or_else(|| {
            let stem = Path::new(&key).file_stem()?;
            Some(stem.to_string_lossy().into_owned())
        })?;
        let program = Program {
            id: key.to_lowercase().into(),
            name: name.trim().into(),
            icon: key.as_str().into(),
        };
        self.known.insert(key, program.clone());
        Some(program)
    }

    /// WebView2 の音は、どのアプリでも同じ実行ファイルが出す。それを使っているアプリの番号を返す。
    fn host(&mut self, process: u32) -> u32 {
        const WEB_VIEW: &str = "msedgewebview2.exe";
        // ふつうのアプリでは、全部のプロセスを調べない。
        let is_web_view = Process::open(process)
            .and_then(|process| process.path())
            .is_some_and(|path| path.to_lowercase().ends_with(WEB_VIEW));
        if !is_web_view {
            return process;
        }
        let processes = self.processes.get_or_insert_with(process::all);
        host_of(processes, process, WEB_VIEW)
    }
}

/// `process` の親をたどり、実行ファイルの名前が `name` でなくなったところ。なければ、元の番号。
fn host_of(processes: &HashMap<u32, (String, u32)>, process: u32, name: &str) -> u32 {
    let mut at = process;
    // 番号が使い回されると、親が輪になることがある。
    for _ in 0..8 {
        match processes.get(&at) {
            Some((exe, parent)) if exe.eq_ignore_ascii_case(name) => at = *parent,
            Some(_) => return at,
            None => break,
        }
    }
    process
}

/// 実行ファイルに書かれた、プログラムの名前。
fn description(path: &str) -> Option<String> {
    let path = HSTRING::from(path);
    // SAFETY: 渡す文字列は、呼び出しのあとまで生きている。
    let length = unsafe { GetFileVersionInfoSizeW(&path, None) };
    if length == 0 {
        return None;
    }
    let mut block = vec![0_u8; length as usize];
    // SAFETY: 書き込み先は、length の大きさ。
    unsafe { GetFileVersionInfoW(&path, None, length, block.as_mut_ptr().cast()) }.ok()?;
    // 値の始まりから block の終わりまでと、書かれた長さ。
    let query = |name: PCWSTR| {
        let (mut value, mut length) = (ptr::null_mut::<c_void>(), 0);
        // SAFETY: block は、GetFileVersionInfoW が書いたもの。
        let found = unsafe { VerQueryValueW(block.as_ptr().cast(), name, &mut value, &mut length) };
        let start = value.addr().checked_sub(block.as_ptr().addr())?;
        let rest = block.get(start..)?;
        (found.as_bool() && length > 0).then_some((rest, length as usize))
    };
    // 長さは、実行ファイルに書かれたもの。壊れていても、block の外は読まない。
    let (languages, bytes) = query(w!(r"\VarFileInfo\Translation"))?;
    let languages = &languages[..bytes.min(languages.len())];
    languages
        .as_chunks::<4>()
        .0
        .iter()
        .find_map(|&[a, b, c, d]| {
            let [language, code] = [[a, b], [c, d]].map(u16::from_le_bytes);
            let name = HSTRING::from(format!(
                r"\StringFileInfo\{language:04x}{code:04x}\FileDescription"
            ));
            let (value, length) = query(PCWSTR(name.as_ptr()))?;
            let letters = value.as_chunks::<2>().0.iter().take(length);
            let letters: Vec<_> = letters.map(|&letter| u16::from_le_bytes(letter)).collect();
            let name = text(&letters);
            (!name.trim().is_empty()).then_some(name)
        })
}

#[cfg(test)]
mod tests {
    use windows::Win32::Media::Audio::{AUDCLNT_SHAREMODE_SHARED, IAudioClient};

    use super::*;

    fn app(id: &str) -> Line {
        Line::App(id.into())
    }

    /// 残ったものを、短く書いたもの。
    fn kept(events: Vec<Event>) -> Vec<String> {
        let name = |line: &Line| match line {
            Line::Master => "全体".to_owned(),
            Line::Microphone => "マイク".to_owned(),
            Line::App(id) => id.to_string(),
        };
        newest(events.into_iter())
            .iter()
            .map(|event| match event {
                Event::SetLevel(line, level) => format!("{} {level}", name(line)),
                Event::SetMuted(line, is_muted) => format!("{} {is_muted}", name(line)),
                Event::Outputs => "出力".into(),
                Event::Levels => "音量".into(),
                Event::Stop => "終わり".into(),
            })
            .collect()
    }

    #[test]
    fn name_of_a_program_is_read_from_its_file() {
        let windows = std::env::var("SystemRoot").unwrap();
        let name = description(&format!(r"{windows}\explorer.exe")).unwrap();
        assert!(!name.trim().is_empty() && !name.contains('\0'), "{name:?}");
        assert_eq!(description(&format!(r"{windows}\win.ini")), None);
    }

    #[test]
    fn only_the_newest_level_of_a_drag_is_sent() {
        use Event::{Levels, SetLevel, SetMuted};
        let drag = vec![
            SetLevel(Line::Master, 0.1),
            SetLevel(Line::Master, 0.2),
            SetLevel(app("a"), 0.3),
            SetLevel(app("a"), 0.4),
            SetLevel(app("b"), 0.5),
        ];
        assert_eq!(kept(drag), ["全体 0.2", "a 0.4", "b 0.5"]);
        // 消音の前と後では、意味が違う。
        let muted = vec![
            SetLevel(app("a"), 0.1),
            SetMuted(app("a"), true),
            SetLevel(app("a"), 0.2),
            Levels,
        ];
        assert_eq!(kept(muted), ["a 0.1", "a true", "a 0.2", "音量"]);
    }

    #[test]
    fn app_is_muted_only_when_all_of_its_sounds_are() {
        let volume = |level, is_muted| Volume { level, is_muted };
        for (a, b, expected) in [
            (volume(0.2, false), volume(0.8, false), volume(0.8, false)),
            (volume(0.2, false), volume(0.8, true), volume(0.2, false)),
            (volume(0.2, true), volume(0.8, true), volume(0.8, true)),
        ] {
            assert_eq!(together(a, b), expected);
            assert_eq!(together(b, a), expected);
        }
    }

    #[test]
    fn web_view_is_named_after_the_app_that_uses_it() {
        let process = |id, name: &str, parent| (id, (name.to_owned(), parent));
        let all = HashMap::from([
            process(10, "Host.exe", 1),
            process(20, "msedgewebview2.exe", 10),
            process(30, "MSEDGEWEBVIEW2.EXE", 20),
            process(40, "msedgewebview2.exe", 999),
            process(50, "msedgewebview2.exe", 60),
            process(60, "msedgewebview2.exe", 50),
        ]);
        let host = |process| host_of(&all, process, "msedgewebview2.exe");
        assert_eq!(host(30), 10);
        assert_eq!(host(10), 10);
        assert_eq!(host(40), 40, "親がもう終わっている");
        assert_eq!(host(50), 50, "親が輪になっている");
    }

    #[test]
    fn debug_hides_which_app_is_used() {
        let app = App {
            id: "secret-id".into(),
            name: "secret-name".into(),
            icon: "secret-icon".into(),
            volume: Volume {
                level: 0.5,
                is_muted: false,
            },
            is_active: true,
        };
        let line = Line::App(app.id.clone());
        let sound = Sound {
            master: None,
            microphone: None,
            apps: vec![app],
        };
        let text = format!("{sound:?} {line:?}");
        assert!(text.contains("0.5") && !text.contains("secret"), "{text}");
    }

    #[test]
    fn program_is_named_as_its_file_says() {
        let root = std::env::var("SystemRoot").unwrap();
        let name = description(&format!(r"{root}\explorer.exe"));
        assert!(name.is_some_and(|name| !name.is_empty()));
        assert_eq!(description(r"C:\Skimado-no-such-dir\app.exe"), None);
    }

    /// 音量のスレッドは MTA で、アプリの一覧は STA で読む。
    #[test]
    fn store_app_has_the_same_name_as_in_the_list_of_apps() {
        let apps = apps::list().unwrap();
        let store = apps.iter().find(|app| app.target.contains('!'));
        let store = store.expect("Windows に入っているストアアプリ");
        let _com = Apartment::enter_shared().unwrap();
        assert_eq!(apps::name_here(&store.target).unwrap(), store.name);
    }

    /// 既定のマイクの消音と音量を変えて、すぐに元へ戻す。通話中には動かさない。
    ///
    /// 実行: `cargo test microphone_is -- --ignored`
    #[test]
    #[ignore = "マイクが要る。1秒ほど、本物のマイクの消音と音量が変わる"]
    fn microphone_is_muted_and_followed() {
        /// 途中で落ちても、元の消音と音量に戻す。
        struct Restore(Vec<(IAudioEndpointVolume, BOOL, f32)>);
        impl Drop for Restore {
            fn drop(&mut self) {
                for (volume, was_muted, level) in &self.0 {
                    // SAFETY: 印のない変更には、null を渡す。
                    unsafe {
                        let _ = volume.SetMasterVolumeLevelScalar(*level, ptr::null());
                        let _ = volume.SetMute(was_muted.as_bool(), ptr::null());
                    }
                }
            }
        }
        let _com = Apartment::enter_shared().unwrap();
        let open = |role| {
            // SAFETY: 引数は定数だけ。
            unsafe {
                let devices: IMMDeviceEnumerator =
                    CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).unwrap();
                let device = devices.GetDefaultAudioEndpoint(eCapture, role).unwrap();
                let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None).unwrap();
                let was_muted = volume.GetMute().unwrap();
                let level = volume.GetMasterVolumeLevelScalar().unwrap();
                (volume, was_muted, level)
            }
        };
        let all = Restore([eCommunications, eConsole].map(open).into());
        let (sender, received) = mpsc::channel();
        let mixer = Mixer::start(move |sound: Sound| {
            let _ = sender.send(sound);
        })
        .unwrap();
        let wait = |what: &str, is_muted: bool| {
            let started = Instant::now();
            loop {
                let left = Duration::from_secs(5).saturating_sub(started.elapsed());
                let sound: Sound = received.recv_timeout(left).expect(what);
                if sound.microphone.expect("マイク").is_muted == is_muted {
                    println!("{what}: {} ms", started.elapsed().as_millis());
                    return;
                }
            }
        };
        let was_muted = all.0.iter().all(|(_, was_muted, _)| was_muted.as_bool());
        wait("見つかる", was_muted);
        mixer.set_muted(Line::Microphone, !was_muted);
        wait("自分の変更", !was_muted);
        for (volume, ..) in &all.0 {
            // SAFETY: ポインターを渡さない。
            assert_eq!(unsafe { volume.GetMute() }.unwrap().as_bool(), !was_muted);
            // ほかのアプリが変えたときと同じ。
            // SAFETY: 印のない変更には、null を渡す。
            unsafe { volume.SetMute(was_muted, ptr::null()) }.unwrap();
        }
        wait("ほかからの変更", was_muted);
        // 音量を変えても、オフのまま。音量は、どちらのマイクにも効く。
        mixer.set_muted(Line::Microphone, true);
        mixer.set_level(Line::Microphone, 0.5);
        wait("オフのまま", true);
        thread::sleep(SETTLE * 3);
        for (volume, ..) in &all.0 {
            // SAFETY: ポインターを渡さない。
            let (is_muted, level) = unsafe {
                let is_muted = volume.GetMute().unwrap().as_bool();
                (is_muted, volume.GetMasterVolumeLevelScalar().unwrap())
            };
            assert!(is_muted && (level - 0.5).abs() < 0.02, "{is_muted} {level}");
        }
    }

    /// 自分のプロセスが開いた、音を出さない口だけを変える。
    ///
    /// 実行: `cargo test volume -- --ignored`
    #[test]
    #[ignore = "音の出力先が要る"]
    fn own_sound_is_found_changed_and_followed() {
        let _com = Apartment::enter_shared().unwrap();
        // SAFETY: 形式は GetMixFormat が返したもの。口は、このテストが終わるまで生きている。
        let (_client, own) = unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).unwrap();
            let device = devices
                .GetDefaultAudioEndpoint(eRender, eMultimedia)
                .unwrap();
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None).unwrap();
            let format = client.GetMixFormat().unwrap();
            client
                .Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 0, 0, format, None)
                .unwrap();
            let own: ISimpleAudioVolume = client.GetService().unwrap();
            own.SetMasterVolume(1., ptr::null()).unwrap();
            (client, own)
        };
        let exe = std::env::current_exe().unwrap();
        let id = exe.to_string_lossy().to_lowercase();
        let (sender, received) = mpsc::channel();
        let mixer = Mixer::start(move |sound: Sound| {
            let _ = sender.send(sound);
        })
        .unwrap();
        // ほかのアプリの変化も届くので、条件に合うまで待つ。
        let wait = |what: &str, is_expected: &dyn Fn(Volume) -> bool| {
            let started = Instant::now();
            loop {
                let left = Duration::from_secs(5).saturating_sub(started.elapsed());
                let sound: Sound = received.recv_timeout(left).expect(what);
                let app = sound.apps.iter().find(|app| *app.id == *id);
                if app.is_some_and(|app| is_expected(app.volume)) {
                    println!("{what}: {} ms", started.elapsed().as_millis());
                    return;
                }
            }
        };
        wait("見つかる", &|volume| volume.level == 1.);
        // SAFETY: ポインターを渡さない。
        let level = || unsafe { own.GetMasterVolume() }.unwrap();
        // SAFETY: 同上。
        let is_muted = || unsafe { own.GetMute() }.unwrap().as_bool();
        let settle = |is_done: &dyn Fn() -> bool| {
            let started = Instant::now();
            while !is_done() {
                assert!(started.elapsed() < Duration::from_secs(2));
                thread::sleep(Duration::from_millis(1));
            }
        };
        mixer.set_muted(Line::App(id.as_str().into()), true);
        settle(&is_muted);
        // 自分の変更も、落ち着いてから1回知らせる。ほかが元に戻しても、画面に残らない。
        wait("自分の消音", &|volume| volume.is_muted);
        // SAFETY: 印のない変更には、null を渡す。
        unsafe { own.SetMute(false, ptr::null()) }.unwrap();
        wait("ほかが消音を解いた", &|volume| !volume.is_muted);
        mixer.set_muted(Line::App(id.as_str().into()), true);
        settle(&is_muted);
        for step in 1..=50 {
            mixer.set_level(Line::App(id.as_str().into()), step as f32 / 100.);
        }
        settle(&|| level() == 0.5 && !is_muted());
        // ほかのアプリが変えたときと同じ。
        // SAFETY: 印のない変更には、null を渡す。
        unsafe { own.SetMasterVolume(0.25, ptr::null()) }.unwrap();
        wait("ほかからの変更が届く", &|volume| {
            volume.level == 0.25
        });
        // SAFETY: 同上。
        unsafe { own.SetMasterVolume(1., ptr::null()) }.unwrap();
        wait("元に戻る", &|volume| volume.level == 1.);
        drop(mixer);
        // スレッドが終わると、知らせる側がなくなる。
        while received.recv_timeout(Duration::from_secs(5)) != Err(RecvTimeoutError::Disconnected) {
        }
    }
}
