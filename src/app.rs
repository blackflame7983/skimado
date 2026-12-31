//! OS とトレイからのイベントを受け取り、ドックの配置、予約、画面に反映する。

use std::{
    env, mem,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use async_channel::{Receiver, RecvError, Sender};
use gpui::{AppContext as _, AsyncApp, DevicePixels, FutureExt as _, Task, WindowHandle};
use log::Level;

use crate::{
    action,
    config::{
        Change, Config, ConfigError, ConfigFile, Editor, KeyChord, Watch,
        trace::{self, Burst},
    },
    platform::{
        appbar::Reservation,
        brightness::Target,
        foreground::FrontWatch,
        fullscreen::{CoverHint, Layer},
        hotkey::Hotkey,
        language,
        media::{Media, NowPlaying, Remote},
        monitors, package, store,
        touch::TouchSample,
        tray::{self, TrayCommand},
        window_hook::DockWindow,
    },
    plugin::music::{self, Music},
    surface::{self, Monitor, PhysRect, Plan, Topology},
    ui::DockView,
    widgets::source::Source,
};

/// 更新があるかを確かめる間隔。
const UPDATE_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);

/// 更新の札を閉じてから、また出すまでの時間。その間も、トレイのメニューから入れられる。
const UPDATE_REST: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// 配置に失敗してから、やり直すまでの時間。
const RETRY_DELAY: Duration = Duration::from_secs(1);

#[derive(Debug)]
pub enum AppEvent {
    /// モニター構成、DPI、作業領域のどれかが変わった。
    LayoutInvalidated,
    /// 全画面のウィンドウが現れたか、なくなったかもしれない。
    CoverInvalidated(CoverHint),
    /// Store に、更新があるか。
    UpdateChecked(bool),
    /// 更新の札が押されて、閉じた。
    UpdateClosed,
    /// ドックの位置か重なり順が変わった。
    WindowPosChanged,
    /// ドックが活性化したか、非活性になった。
    ActivationChanged,
    /// Explorer が再起動し、予約が失われた。
    ReservationLost,
    /// 指がドックに触れたか、動いたか、離れた。
    Touch(TouchSample),
    /// タッチの機器が抜けたか、変わった。触れていた指の終わりは、届かないかもしれない。
    TouchDeviceChanged,
    /// トレイのメニューが選ばれた。
    Tray(TrayCommand),
    /// 設定ファイルが変わったので、読んだ。AI がたった今変えたのなら、その分も。
    ConfigLoaded(Result<Config, ConfigError>, Option<Burst>),
    /// 再生中の曲か、その状態が変わった。`None` は、再生中のアプリがない。
    Media(Option<(NowPlaying, Remote)>),
    /// 再生中の曲を補う追加機能から届いた。
    Music(music::Event),
    /// ダッシュボードを開くか、閉じる。
    ToggleDashboard,
    /// 設定画面を開くボタンか、まだ何も出せないタイルが押された。タイルなら、支度をするページ。
    OpenSettings(Option<Source>),
    /// 指で払って、閉じたダッシュボードを開き始めた（`true`）か、閉じるほうへ離した（`false`）。
    DashboardSwiped(bool),
    /// `Dock::write` が、設定ファイルに書いた。
    ConfigSaved(Result<Config, ConfigError>),
    /// AI の変更を元に戻すボタンが押された。
    UndoAssistant,
    /// 縁を引いて、厚さを変え始めた。線を描けるように、ウィンドウを広げる。
    EdgeHeld,
    /// 縁から離れた。厚さを変えないなら `None`。
    EdgeReleased(Option<u32>),
    /// 閉じるダッシュボードの板が、ドックの縁まで戻り終わった。
    DashboardClosed,
    /// ボタンで何かを開いてから、それが前面に出るまでの時間がたった。
    LaunchSettled,
}

/// あるべき姿。モニターが外れても変えないので、戻ると同じ姿になる。
#[derive(Debug)]
enum SurfaceMode {
    Dock,
    /// ドックを残したまま、モニターの残りにも表示する。
    Dashboard(FrontWatch),
}

/// 実際の姿。「予約はあるが表示先がない」は表現できない。
enum Applied {
    /// 予約なし、非表示。
    Detached,
    Attached {
        request: Plan,
        granted: PhysRect,
        reservation: Reservation,
        /// ダッシュボードは、いつも最前面に出す。開いてから閉じ終わるまでは `None`。
        layer: Option<Layer>,
    },
}

/// 適用タスク。`App` を借用していないフォアグラウンドタスクで動かす。
///
/// `by_user` は、自動起動ではなく、利用者が起動したか。
pub async fn run(
    config_path: Result<PathBuf, ConfigError>,
    by_user: bool,
    window: DockWindow,
    view: WindowHandle<DockView>,
    (events, received): (Sender<AppEvent>, Receiver<AppEvent>),
    cx: &mut AsyncApp,
) {
    // 配置は設定で決まるので、読み終えるまで表示しない。
    let (file, loaded) = load_config(&config_path, cx).await;
    let mut dock = Dock {
        _updates: watch_updates(config_path.as_deref().ok(), events.clone(), cx),
        config_path,
        watch: None,
        config: Config::default(),
        mode: SurfaceMode::Dock,
        is_resizing: false,
        saving: Task::ready(()),
        media: None,
        music: Music::new(events.clone()),
        hotkey: None,
        update_closed: None,
        events,
        window,
        view,
        applied: Applied::Detached,
        retry_at: None,
    };
    dock.show_config(loaded, cx);
    dock.watch_config(file, cx);
    dock.report_visibility(cx);
    // 出すモニターがないと、起動しても何も見えない。配置をやり直すときは、このあとで出る。
    if by_user && matches!(dock.applied, Applied::Detached) && dock.retry_at.is_none() {
        dock.open_settings(None, cx);
    }
    while let Ok(event) = next_event(&received, dock.retry_at, cx).await {
        log::debug!("{event:?}");
        match (event, &dock.applied) {
            // 失敗した配置の後始末も通知を呼ぶ。すぐに応じると、失敗する間ずっと回り続ける。
            (AppEvent::LayoutInvalidated, _)
                if dock.retry_at.is_some_and(|at| Instant::now() < at) => {}
            (AppEvent::LayoutInvalidated, _) => dock.refresh(cx),
            (AppEvent::CoverInvalidated(hint), _) => dock.restack(hint, cx),
            (AppEvent::ReservationLost, _) => {
                // TaskbarCreated は、メインモニターの倍率が変わったときにも届く。予約が残って
                // いると登録できないので、先に解放する。
                dock.detach(cx);
                dock.refresh(cx);
            }
            (AppEvent::Tray(TrayCommand::Settings), _) => dock.open_settings(None, cx),
            (AppEvent::Tray(TrayCommand::Update), _) => {
                dock.open_settings(Some(Source::Update), cx);
            }
            (AppEvent::UpdateChecked(is_found), _) => dock.tell_update(is_found, cx),
            (AppEvent::UpdateClosed, _) => dock.update_closed = Some(Instant::now()),
            (AppEvent::OpenSettings(source), _) => dock.open_settings(source, cx),
            (AppEvent::Tray(TrayCommand::Quit), _) => cx.update(|cx| cx.quit()),
            (AppEvent::Tray(TrayCommand::RefreshCalendars), _) => {
                // 失敗するのは、終了中でウィンドウがないときだけ。
                let _ = view.update(cx, |view, _, cx| view.refresh_calendars(cx));
            }
            (AppEvent::ConfigLoaded(loaded, burst), _) => {
                dock.show_config(loaded, cx);
                // 失敗するのは、終了中でウィンドウがないときだけ。
                let _ = view.update(cx, |view, _, cx| view.announce(burst, cx));
            }
            // 見張りが同じものを読み直しても、もう変わらない。
            (AppEvent::ConfigSaved(Ok(config)), _) => dock.show_config(Ok(config), cx),
            (AppEvent::UndoAssistant, _) => dock.write(|path| trace::undo(&path, true), cx),
            (AppEvent::ConfigSaved(Err(error)), _) => {
                log::warn!("設定を書けません: {error}");
                // 失敗するのは、終了中でウィンドウがないときだけ。
                let _ = view.update(cx, |view, _, cx| view.fail(error.to_string(), cx));
            }
            (AppEvent::Media(now), _) => {
                let shown = dock.music.play(now, &dock.config, cx);
                dock.show_music(shown, cx);
            }
            (AppEvent::Music(event), _) => {
                let shown = dock.music.receive(event, cx);
                dock.show_music(shown, cx);
            }
            (AppEvent::WindowPosChanged, Applied::Attached { reservation, .. }) => {
                reservation.window_pos_changed();
            }
            (AppEvent::ActivationChanged, Applied::Attached { reservation, .. }) => {
                reservation.activation_changed();
            }
            (AppEvent::ToggleDashboard, Applied::Attached { .. }) => dock.toggle_dashboard(cx),
            // 隠れるときに中断した指からも届くので、配置していなくても受ける。
            (AppEvent::DashboardSwiped(open), _) if open != dock.is_open() => {
                dock.toggle_dashboard(cx);
            }
            (AppEvent::DashboardSwiped(_), _) => {}
            (AppEvent::EdgeHeld, Applied::Attached { .. }) => {
                dock.is_resizing = true;
                dock.settle(cx);
            }
            // 隠れるときに中断した指からも届くので、配置していなくても受ける。
            (AppEvent::EdgeReleased(thickness), _) => dock.finish_resizing(thickness, cx),
            (AppEvent::TouchDeviceChanged, _) => {
                // 失敗するのは、終了中でウィンドウがないときだけ。
                let _ = view.update(cx, DockView::cancel_touch);
            }
            // 届くまでの間にまた開いていれば、開いた姿のまま変わらない。
            (AppEvent::DashboardClosed, Applied::Attached { .. }) => dock.settle(cx),
            (AppEvent::LaunchSettled, Applied::Attached { .. }) => {
                if let SurfaceMode::Dashboard(front) = &mut dock.mode {
                    // 前面のブラウザに新しいタブが開いただけなら、前面は変わらない。
                    front.forget();
                }
                dock.reveal_foreground(cx);
            }
            (AppEvent::Touch(sample), Applied::Attached { .. }) => {
                // 失敗するのは、終了中でウィンドウがないときだけ。
                let _ = view.update(cx, |view, window, cx| {
                    let touch = sample.to_event(window.scale_factor());
                    view.touch(touch, sample.primary, window, cx);
                });
            }
            (_, Applied::Detached) => {}
        }
        dock.report_visibility(cx);
    }
}

/// 次のイベントを待つ。`retry_at` を過ぎたら、届いていなくても配置をやり直させる。
async fn next_event(
    events: &Receiver<AppEvent>,
    retry_at: Option<Instant>,
    cx: &AsyncApp,
) -> Result<AppEvent, RecvError> {
    let Some(at) = retry_at else {
        return events.recv().await;
    };
    let wait = at.saturating_duration_since(Instant::now());
    events
        .recv()
        .with_timeout(wait, cx.background_executor())
        .await
        .unwrap_or(Ok(AppEvent::LayoutInvalidated))
}

/// Store から入れたものなら、更新があるかを、起動したときと、`UPDATE_INTERVAL` ごとに確かめる。
fn watch_updates(config: Option<&Path>, events: Sender<AppEvent>, cx: &AsyncApp) -> Task<()> {
    if package::family().is_none() {
        return Task::ready(());
    }
    if let Some(config) = config
        && let Err(error) = store::restart_after_update(config)
    {
        log::warn!("更新のあとで起動し直すように頼めません: {error}");
    }
    let executor = cx.background_executor().clone();
    cx.background_spawn(async move {
        loop {
            match store::find() {
                // 受け手がなくなるのは、終了するときだけ。
                Ok(found) => {
                    let _ = events.try_send(AppEvent::UpdateChecked(found.is_some()));
                }
                // つながっていないことも多い。次に確かめる。
                Err(error) => log::info!("更新を確かめられません: {error}"),
            }
            executor.timer(UPDATE_INTERVAL).await;
        }
    })
}

/// 起動したときの設定を読む。ファイルの場所が決まらなければ、`ConfigFile` はない。
fn load_config(
    path: &Result<PathBuf, ConfigError>,
    cx: &AsyncApp,
) -> Task<(Option<ConfigFile>, Result<Config, ConfigError>)> {
    let path = path.clone();
    cx.background_spawn(async move {
        match path {
            Ok(path) => {
                let mut file = ConfigFile::new(path);
                let loaded = file.load_or_create();
                (Some(file), loaded)
            }
            Err(error) => (None, Err(error)),
        }
    })
}

/// 設定画面を開く、実行ファイルと引数。
fn settings_command(
    config: Result<PathBuf, ConfigError>,
    source: Option<Source>,
) -> gpui::Result<(String, Vec<String>)> {
    let config = config?.to_string_lossy().into_owned();
    let exe = env::current_exe()?.to_string_lossy().into_owned();
    let page = source
        .into_iter()
        .flat_map(|source| ["--page", source.key()]);
    let args = ["--settings"].into_iter().chain(page);
    let args = args.chain(["--config", &config]).map(str::to_owned);
    Ok((exe, args.collect()))
}

struct Dock {
    config_path: Result<PathBuf, ConfigError>,
    /// 設定ファイルの見張り。破棄すると止まる。
    watch: Option<Task<Option<Watch>>>,
    /// 最後に読めた設定。一度も読めていなければ、既定の値。
    config: Config,
    mode: SurfaceMode,
    /// 縁を引いて、厚さを変えているか。
    is_resizing: bool,
    /// 最後に頼んだ、設定ファイルへの書き込み。
    saving: Task<()>,
    /// 設定に `media` があるときだけ動かす。
    media: Option<Media>,
    music: Music,
    /// 設定にあって、登録できたときだけある。
    hotkey: Option<(KeyChord, Hotkey)>,
    /// 更新の札が、最後に閉じられた時刻。
    update_closed: Option<Instant>,
    _updates: Task<()>,
    events: Sender<AppEvent>,
    window: DockWindow,
    view: WindowHandle<DockView>,
    applied: Applied,
    /// 最後の配置に失敗していたら、やり直す時刻。
    retry_at: Option<Instant>,
}

impl Dock {
    /// 設定画面を、別のプロセスとして開く。もう開いていれば、それが手前に出て、`source` へ移る。
    fn open_settings(&self, source: Option<Source>, cx: &mut AsyncApp) {
        match settings_command(self.config_path.clone(), source) {
            // 失敗したら、`action::launch` がログに書く。
            Ok((exe, args)) => cx
                .update(|cx| action::launch(exe, args, self.events.clone(), cx))
                .detach(),
            Err(error) => log::error!("設定画面を開けません: {error:#}"),
        }
    }

    /// 更新があれば、トレイのメニューと、ドックの札で知らせる。
    fn tell_update(&mut self, is_found: bool, cx: &mut AsyncApp) {
        tray::offer_update(is_found);
        let is_resting = |closed: Instant| closed.elapsed() < UPDATE_REST;
        if is_found && self.update_closed.is_some_and(is_resting) {
            return;
        }
        self.update_closed = None;
        // 失敗するのは、終了中でウィンドウがないときだけ。
        let _ = self
            .view
            .update(cx, |view, _, cx| view.offer_update(is_found, cx));
    }

    /// `file` が変わるたびに、`ConfigLoaded` を受け取る。
    fn watch_config(&mut self, file: Option<ConfigFile>, cx: &AsyncApp) {
        self.watch = file.map(|file| {
            let events = self.events.clone();
            cx.background_spawn(async move {
                let path = file.path().to_owned();
                file.watch(move |loaded| {
                    let burst = trace::just_now(&path);
                    // 受け手がなくなるのは、終了するときだけ。
                    let _ = events.try_send(AppEvent::ConfigLoaded(loaded, burst));
                })
                .inspect_err(|error| log::error!("設定を読み直すスレッドを作れません: {error}"))
                .ok()
            })
        });
    }

    /// 読んだ設定のうち、前と違うところを反映する。読めなければ、前の画面と配置のまま誤りを表示する。
    fn show_config(&mut self, loaded: Result<Config, ConfigError>, cx: &mut AsyncApp) {
        let mut is_placed = matches!(self.applied, Applied::Attached { .. });
        let error = match loaded {
            Ok(config) => {
                is_placed &= config.is_placed_like(&self.config);
                language::follow(config.language);
                self.config = config;
                if self.config.dashboard.is_none() {
                    self.mode = SurfaceMode::Dock;
                }
                self.follow_media();
                let shown = self.music.follow(&self.config, cx);
                self.show_music(shown, cx);
                // 失敗するのは、終了中でウィンドウがないときだけ。
                let _ = self.view.update(cx, |view, window, cx| {
                    view.show(&self.config, window, cx);
                });
                self.follow_hotkey().err()
            }
            Err(error) => {
                log::error!("設定を読めません: {error}");
                Some(error.to_string())
            }
        };
        let _ = self
            .view
            .update(cx, |view, _, cx| view.set_error(error, cx));
        if !is_placed {
            self.refresh(cx);
        } else if let Ok(topology) = monitors::topology() {
            // マス目や間隔だけが変わっても、選べる厚さは変わる。
            self.report_thickness(&topology, cx);
        }
    }

    /// 縁を引いて変えられる厚さを、画面に知らせる。
    fn report_thickness(&self, topology: &Topology, cx: &mut AsyncApp) {
        let Ok(monitor) = surface::select(topology, &self.config.monitor) else {
            return;
        };
        let limits = surface::thickness_range(&self.config, monitor);
        // 設定がモニターの半分より厚ければ、半分で表示している。
        let shown = self.config.dock.thickness.min(*limits.end());
        // 失敗するのは、終了中でウィンドウがないときだけ。
        let _ = self
            .view
            .update(cx, |view, _, _| view.set_thickness(shown, limits));
    }

    /// 設定に合わせて、ホットキーを登録する。失敗したときの `Err` は、利用者に見せる文。
    fn follow_hotkey(&mut self) -> Result<(), String> {
        let dashboard = self.config.dashboard.as_ref();
        let wanted = dashboard.and_then(|dashboard| dashboard.hotkey);
        if self.hotkey.as_ref().map(|(chord, _)| *chord) == wanted {
            return Ok(());
        }
        self.hotkey = None;
        self.hotkey = wanted
            .map(|chord| Ok((chord, Hotkey::register(&self.window, &chord)?)))
            .transpose()
            .inspect_err(|error: &String| log::error!("{error}"))?;
        Ok(())
    }

    /// 設定に合わせて、再生中の曲を受け取り始めるか、やめる。
    fn follow_media(&mut self) {
        let events = self.events.clone();
        let send = move |now| {
            // 受け手がなくなるのは、終了するときだけ。
            let _ = events.try_send(AppEvent::Media(now));
        };
        match (self.config.has_media(), &self.media) {
            (true, None) => {
                self.media = Media::start(send)
                    .inspect_err(|error| log::error!("再生中の曲を受け取れません: {error}"))
                    .ok();
            }
            (false, Some(_)) => {
                // やめる前の知らせは、もうチャネルに入っている。最後に、曲を消す。
                self.media = None;
                send(None);
            }
            _ => {}
        }
    }

    /// 出す曲を変える。`None` なら、今のまま。
    fn show_music(&self, shown: Option<Option<(NowPlaying, Remote)>>, cx: &mut AsyncApp) {
        if let Some(now) = shown {
            // 失敗するのは、終了中でウィンドウがないときだけ。
            let _ = self.view.update(cx, |view, _, cx| view.play(now, cx));
        }
    }

    /// 配置を反映する。できなければ、今の姿のまま、やり直す時刻を決める。
    ///
    /// モニターを抜き差しする間は、情報の取得も予約も一時的に失敗しうる。
    fn refresh(&mut self, cx: &mut AsyncApp) {
        self.retry_at = self.apply(cx).err().map(|error| {
            // 毎秒やり直すので、失敗が続く間は、最初の1回だけをふだんのログに残す。
            let level = match self.retry_at {
                None => Level::Warn,
                Some(_) => Level::Debug,
            };
            log::log!(
                level,
                "ドックを配置できないので、あとでやり直します: {error:#}"
            );
            Instant::now() + RETRY_DELAY
        });
    }

    /// 今のモニター構成に合わせ、前回と違うところだけを反映する。
    fn apply(&mut self, cx: &mut AsyncApp) -> gpui::Result<()> {
        let topology = monitors::topology()?;
        log::debug!("{topology:?}");
        let request = surface::plan(&topology, &self.config);
        let (edge, rect, screen, monitor) = match &request {
            Plan::Keep => {
                log::info!("モニターの名前を取得できないので、ドックをこのままにします");
                return self.place();
            }
            Plan::Hidden(reason) => {
                log::info!("ドックを隠して待ちます: {reason}");
                self.detach(cx);
                return Ok(());
            }
            Plan::Dock {
                edge,
                rect,
                screen,
                monitor,
            } => (*edge, *rect, *screen, *monitor),
        };
        match &mut self.applied {
            Applied::Detached => {
                let reservation = Reservation::new(&self.window)?;
                let granted = reservation.set(edge, reservation.query(edge, rect));
                self.applied = Applied::Attached {
                    request,
                    granted,
                    reservation,
                    layer: None,
                };
            }
            Applied::Attached {
                request: last,
                granted,
                reservation,
                ..
            } => {
                // 希望の矩形と granted を比べると、同じ辺にタスクバーがある間ずっと違い、
                // 自分の変更が自分への通知を呼び続ける。
                let allowed = reservation.query(edge, rect);
                if *last != request || *granted != allowed {
                    *granted = reservation.set(edge, allowed);
                    *last = request;
                }
            }
        }
        if let Applied::Attached { granted, .. } = &self.applied {
            let thickness = DevicePixels(granted.depth(edge));
            self.view.update(cx, |view, window, cx| {
                view.set_strip(edge, thickness, window, cx);
                view.set_place(Some((screen, *granted)), cx);
                let target = |(monitor, name): (&Monitor, String)| Target {
                    monitor: monitor.id,
                    name: name.into(),
                    is_hdr: monitor.is_hdr,
                };
                let targets = topology.named(monitor).into_iter().map(target);
                view.set_targets(targets.collect(), cx);
            })?;
        }
        self.report_thickness(&topology, cx);
        self.place()
    }

    /// 予約した帯と `mode` に合わせて、ウィンドウを置く。
    ///
    /// ダッシュボードがあれば、閉じている間もその大きさで置き、見える範囲をドックの帯に絞る。
    /// 開閉のたびに大きさを変えると、描画と移動が同時に反映されず、帯が一瞬消えることがある。
    fn place(&mut self) -> gpui::Result<()> {
        let Applied::Attached { granted, layer, .. } = &mut self.applied else {
            return Ok(());
        };
        let rect = if self.config.dashboard.is_some() || self.is_resizing {
            let (_, work_area) = monitors::areas_at(*granted)?;
            surface::dashboard(*granted, work_area)
        } else {
            *granted
        };
        match self.mode {
            SurfaceMode::Dock if !self.is_resizing => {
                let layer = layer.get_or_insert(Layer::Topmost);
                layer.update(*granted)?;
                self.window.show_at(rect, *granted, layer)?;
            }
            SurfaceMode::Dock | SurfaceMode::Dashboard(_) => {
                *layer = None;
                self.window.show_at(rect, rect, &Layer::Topmost)?;
            }
        }
        Ok(())
    }

    /// `place` する。できなければ、配置ごとやり直す。
    fn settle(&mut self, cx: &mut AsyncApp) {
        if let Err(error) = self.place() {
            log::debug!("{:?} に切り替えられません: {error}", self.mode);
            self.refresh(cx);
        }
    }

    /// 縁から離れたので、ウィンドウをドックの帯に戻す。`thickness` があれば、設定に書く。
    ///
    /// 厚さを変えるのは、書けたあと。先に変えると、書けなかったときに、画面と設定が食い違う。
    fn finish_resizing(&mut self, thickness: Option<u32>, cx: &mut AsyncApp) {
        self.is_resizing = false;
        self.settle(cx);
        if let Some(thickness) = thickness {
            let change = Change::Thickness(thickness);
            self.write(move |path| Editor::new(path).apply(&change), cx);
        }
    }

    /// 設定ファイルを書き換える `act` の結果を、`ConfigSaved` で受け取る。続けて頼むと、順に書く。
    fn write(
        &mut self,
        act: impl FnOnce(PathBuf) -> Result<Config, ConfigError> + Send + 'static,
        cx: &AsyncApp,
    ) {
        let (path, events) = (self.config_path.clone(), self.events.clone());
        let last = mem::replace(&mut self.saving, Task::ready(()));
        self.saving = cx.background_spawn(async move {
            last.await;
            let saved = path.and_then(act);
            // 受け手がなくなるのは、終了するときだけ。
            let _ = events.try_send(AppEvent::ConfigSaved(saved));
        });
    }

    /// ドックが画面に出ているかを、画面に知らせる。出ていない間は、値を読まない。
    fn report_visibility(&self, cx: &mut AsyncApp) {
        let is_visible = match &self.applied {
            Applied::Detached => false,
            Applied::Attached { layer, .. } => !matches!(layer, Some(Layer::Behind(_))),
        };
        // 失敗するのは、終了中でウィンドウがないときだけ。
        let _ = self
            .view
            .update(cx, |view, _, cx| view.set_visible(is_visible, cx));
    }

    fn is_open(&self) -> bool {
        matches!(self.mode, SurfaceMode::Dashboard(_))
    }

    fn toggle_dashboard(&mut self, cx: &mut AsyncApp) {
        // 設定からなくなる前に送られた知らせが、あとから届くことがある。
        if self.config.dashboard.is_none() {
            return;
        }
        self.mode = match self.mode {
            SurfaceMode::Dock => SurfaceMode::Dashboard(FrontWatch::start()),
            SurfaceMode::Dashboard(_) => SurfaceMode::Dock,
        };
        let open = self.is_open();
        // 失敗するのは、終了中でウィンドウがないときだけ。
        let _ = self.view.update(cx, |view, window, cx| {
            view.set_open(open, window, cx);
        });
        // 閉じるときは、板が戻り終わってから絞る。
        if open {
            self.settle(cx);
        }
    }

    /// 利用者がダッシュボードの下のウィンドウへ移っていたら、閉じる。
    ///
    /// 隠したままにすると、キー入力の先が見えない。
    fn reveal_foreground(&mut self, cx: &mut AsyncApp) {
        let SurfaceMode::Dashboard(front) = &mut self.mode else {
            return;
        };
        match front.moved_beneath(&self.window) {
            Ok(true) => {
                log::info!("隠れたウィンドウが前面になったので、ダッシュボードを閉じます");
                self.toggle_dashboard(cx);
            }
            Ok(false) => {}
            // 調べる間に、前面のウィンドウが消えた。
            Err(error) => log::debug!("前面のウィンドウを調べられません: {error}"),
        }
    }

    /// 全画面のウィンドウがあればその後ろへ、なければ最前面へ、ドックを置き直す。
    fn restack(&mut self, hint: CoverHint, cx: &mut AsyncApp) {
        let Applied::Attached { granted, layer, .. } = &mut self.applied else {
            return;
        };
        let Some(layer) = layer else {
            if let CoverHint::Foreground = hint {
                self.reveal_foreground(cx);
            }
            return;
        };
        let restacked = layer
            .update(*granted)
            .and_then(|()| self.window.restack(layer));
        match restacked {
            Ok(()) => log::debug!("重なり順（{hint:?}）: {layer:?}"),
            Err(error) => {
                // 調べたあとで相手が消えると、失敗する。配置ごとやり直す。
                log::debug!("重なり順を変えられません（{hint:?}）: {error}");
                self.refresh(cx);
            }
        }
    }

    /// ドックを隠し、予約を解放する。
    fn detach(&mut self, cx: &mut AsyncApp) {
        if matches!(self.applied, Applied::Detached) {
            return;
        }
        // 隠れたあとは、指の終わりが届くとは限らない。失敗するのは、ウィンドウがないときだけ。
        let _ = self.view.update(cx, |view, window, cx| {
            view.cancel_touch(window, cx);
            view.set_place(None, cx);
        });
        self.window.hide();
        self.applied = Applied::Detached;
    }
}
