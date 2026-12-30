//! 見るだけのウィジェットが使う値。使うタイルが見えている間だけ、読み続ける。

use std::{
    collections::HashMap,
    mem,
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use gpui::{AppContext as _, Context, Task, ease_out_quint};

use super::{
    schedule::{self, Calendars, Schedule, Step},
    timer::{Command, Timer},
    volume::{self, Slide},
};
use crate::{
    config::{Calendar, Metric, Plugin},
    date::Date,
    platform::{
        alarm::Alarm,
        apps,
        brightness::{Dimmer, Report, Screen, Target},
        clock::{self, LocalTime},
        system::{Meter, Reading},
        volume::{Line, Mixer, Sound, Volume},
    },
    plugin::{
        agents::{self, Agent, Board, Feed, Usage, Wants},
        process::Running,
    },
    surface::MonitorId,
};

/// 読み始めてから、最初の値を読むまでの時間。使用率は、この間の値になる。
const FIRST: Duration = Duration::from_millis(250);
const INTERVAL: Duration = Duration::from_secs(1);

/// 棒が、届いた値の長さに変わるまでの時間。次の値が届くまでに、必ず止まる。
const GLIDE: Duration = Duration::from_millis(500);
/// タイマーの音を鳴らし続ける時間。
const RINGING: Duration = Duration::from_secs(30);
/// タイマーのボタンが入れ替わってから、次の操作を受けるまでの時間。2回続けて触れた指が、入れ替わった
/// ボタンを押すのを防ぐ。
const SETTLE: Duration = Duration::from_millis(300);
/// 追加機能がこれより長く動いたあとで落ちたら、続けて落ちたとはみなさない。
const STEADY: Duration = Duration::from_secs(10 * 60);
/// 残りがこれより短ければ、棒を止める。長さが 900 px の棒で、1 px に満たない。
///
/// 終わりのほうは、見えないほど遅い。描き続けると、負荷が倍になる。
const SETTLED: f32 = 0.1;

/// 今の値。
#[derive(Debug, Clone, Default)]
pub struct Values {
    /// 使うタイルが見えていれば、必ずある。秒を出すタイルが見えていなければ、秒は 0 のまま。
    pub time: Option<LocalTime>,
    /// 予定。読めていなければ空。隠れても、前に読めたものは残る。
    pub schedule: Schedule,
    /// 音量。アプリは、画面に並べる順。隠れても、前に読めたものは残る。
    pub sound: Sound,
    /// 明るさを変えられるモニター。まだ読んでいなければ `None`。隠れても、前に読めたものは残る。
    pub screens: Option<Vec<Screen>>,
    pub timer: Timer,
    /// AI エージェント。画面に並べる順。隠れても、前に読めたものは残る。
    pub agents: Arc<[Agent]>,
    pub agents_feed: Feed,
    /// AI の製品の使用量。
    pub usage: Arc<[Usage]>,
    pub usage_feed: Feed,
    /// AI の製品の名前と、そのアイコンを取り出せる、入っているアプリ。
    pub brands: Arc<HashMap<String, String>>,
    gauges: Vec<Gauge>,
    glide: Glide,
}

/// 棒の動き。
#[derive(Debug, Clone, Copy, Default)]
enum Glide {
    #[default]
    Still,
    /// 届いた値を、まだ描いていない。
    Waiting,
    /// この時刻に動き始めた。
    Moving(Instant),
}

/// 1項目の値。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gauge {
    pub metric: Metric,
    /// まだ読んでいないか、読めなければ `None`。
    pub reading: Option<Reading>,
    /// 今描く棒の長さ。0 から 100 で、`reading` より少し遅れて変わる。
    pub bar: f32,
    /// 今の値が届いたときの `bar`。
    from: f32,
    /// 残りが少ないことを、色で知らせるか。
    pub is_high: bool,
}

impl Values {
    pub fn gauge(&self, metric: Metric) -> Gauge {
        let found = self.gauges.iter().find(|gauge| gauge.metric == metric);
        found.copied().unwrap_or(Gauge {
            metric,
            reading: None,
            bar: 0.,
            from: 0.,
            is_high: false,
        })
    }

    fn screen(&self, monitor: MonitorId) -> Option<&Screen> {
        let mut screens = self.screens.iter().flatten();
        screens.find(|screen| screen.monitor == monitor)
    }

    fn screen_mut(&mut self, monitor: MonitorId) -> Option<&mut Screen> {
        let mut screens = self.screens.iter_mut().flatten();
        screens.find(|screen| screen.monitor == monitor)
    }

    /// 棒を、今描くコマまで動かす。まだ動いていれば `true`。
    pub fn advance(&mut self, now: Instant, is_smooth: bool) -> bool {
        let start = match self.glide {
            Glide::Still => return false,
            // 最初のコマが遅れても、途中から始まらない。
            Glide::Waiting => now,
            Glide::Moving(start) => start,
        };
        let time = now.saturating_duration_since(start).div_duration_f32(GLIDE);
        let left = match is_smooth {
            true => 1. - ease_out_quint()(time.min(1.)),
            false => 0.,
        };
        let mut is_moving = false;
        for gauge in &mut self.gauges {
            let rest = (gauge.from - gauge.end()) * left;
            let rest = if rest.abs() < SETTLED { 0. } else { rest };
            gauge.bar = gauge.end() + rest;
            is_moving |= rest != 0.;
        }
        self.glide = match is_moving {
            true => Glide::Moving(start),
            false => Glide::Still,
        };
        is_moving
    }

    /// 届いた値に変える。前の値と同じなら `false`。
    fn update(&mut self, readings: &[(Metric, Option<Reading>)]) -> bool {
        let next = |&(metric, reading): &(Metric, Option<Reading>)| {
            let last = self.gauge(metric);
            Gauge {
                reading,
                from: last.bar,
                is_high: reading.is_some_and(|reading| is_high(reading, last.is_high)),
                ..last
            }
        };
        let gauges: Vec<_> = readings.iter().map(next).collect();
        let key = |gauge: &Gauge| (gauge.metric, gauge.reading);
        let is_changed = !gauges.iter().map(key).eq(self.gauges.iter().map(key));
        self.glide = match gauges.iter().any(|gauge| gauge.bar != gauge.end()) {
            true => Glide::Waiting,
            false => Glide::Still,
        };
        self.gauges = gauges;
        is_changed
    }

    /// `readings` のまま動かない値。
    pub fn of(readings: &[(Metric, Option<Reading>)]) -> Self {
        let mut values = Self::default();
        values.update(readings);
        values.advance(Instant::now(), false);
        values
    }
}

impl Gauge {
    /// 棒が止まる長さ。
    fn end(&self) -> f32 {
        self.reading.map_or(0., Reading::percent)
    }
}

/// 90% から知らせる。境目で色がちらつかないように、一度知らせたら、88% を下回るまで続ける。
fn is_high(reading: Reading, was_high: bool) -> bool {
    let limit = if was_high { 88. } else { 90. };
    match reading {
        Reading::Load { .. } | Reading::Amount { .. } => reading.percent() >= limit,
        // 回線を使い切っても、困ることはない。
        Reading::Traffic { .. } => false,
    }
}

/// 見えているウィジェットが使う値の種類。
#[derive(Debug, Default, PartialEq)]
pub struct Needs {
    pub time: bool,
    /// `time` の秒も使うか。
    pub seconds: bool,
    /// 予定を使うタイルが見えているか。
    pub events: bool,
    /// 音量を使うタイルが見えているか。
    pub sound: bool,
    /// 明るさのタイルが見えているか。
    pub brightness: bool,
    /// タイマーのタイルが見えているか。
    pub timer: bool,
    /// AI エージェントのタイルが見えているか。
    pub agents: bool,
    /// AI の使用量のタイルが見えているか。
    pub usage: bool,
    metrics: Vec<Metric>,
}

impl Needs {
    pub fn add(&mut self, metrics: &[Metric]) {
        for metric in metrics {
            if !self.metrics.contains(metric) {
                self.metrics.push(*metric);
            }
        }
    }
}

/// `follow` で求められている値だけを読む。値が変わると、使っている画面を描き直させる。
#[derive(Default)]
pub struct Live {
    values: Values,
    needs: Needs,
    /// 取ってきたカレンダー。隠れている間も残す。
    calendars: Calendars,
    /// 読み続ける処理。破棄すると止まる。
    clock: Option<Task<()>>,
    meter: Option<Task<()>>,
    events: Option<Task<()>>,
    mixer: Option<(Mixer, Task<()>)>,
    dimmer: Option<(Dimmer, Task<()>)>,
    /// 明るさを調べるモニター。
    targets: Vec<Target>,
    /// 指かマウスが、音量や明るさの帯か、エージェントの一覧を押しているか。
    is_pressed: bool,
    /// 音量か明るさをなぞっている間だけある。
    slide: Option<Slide<Dial>>,
    /// 押している間に届いた音量。押した行が動かないように、離してから出す。
    waiting: Option<Sound>,
    /// 押している間に届いた明るさ。
    waiting_screens: Option<Report>,
    /// タイマーが動いている間だけある。タイルが見えていなくても、時間になるまで続ける。
    countdown: Option<Task<()>>,
    /// タイマーのボタンが入れ替わった時刻。
    turned_at: Option<Instant>,
    /// タイマーの音と、それを止めるまでの待ち。
    ringing: Option<(Alarm, Task<()>)>,
    /// オンにした追加機能。
    plugins: Vec<Plugin>,
    /// 追加機能から届いたもの。
    board: Board<Agent>,
    usage: Board<Usage>,
    /// 動かしている追加機能。タイルが見えている間だけ持つ。
    sources: Vec<Source>,
    /// アイコンのあるアプリを探す処理。一度だけ行う。
    brands: Option<Task<()>>,
}

/// 左右になぞって変えるもの。
#[derive(Debug, Clone, PartialEq)]
pub enum Dial {
    Volume(Line),
    Brightness(MonitorId),
}

/// AI の製品と、それを動かすアプリの、アイコンを取り出すアプリの名前。前にあるものを優先する。
///
/// 製品の絵は同梱しない。使ってよい範囲が、製品ごとに決まっているため。
const BRANDS: [(&str, &[&str]); 8] = [
    ("claude", &["Claude"]),
    ("codex", &["Codex", "ChatGPT"]),
    ("antigravity", &["Antigravity"]),
    ("gemini", &["Gemini"]),
    ("grok", &["Grok", "Grok Build", "Grok Bot"]),
    ("cursor", &["Cursor"]),
    ("orca", &["Orca"]),
    ("t3_code", &["T3 Code", "T3 Code (Nightly)"]),
];

/// エージェントか使用量を渡す、動かしている追加機能。
struct Source {
    plugin: Plugin,
    wants: Wants,
    /// 落ちて、次に起動するまでの間は `None`。
    running: Option<Running>,
    _task: Task<()>,
}

impl Live {
    pub fn values(&self) -> &Values {
        &self.values
    }

    /// 設定のカレンダーに合わせる。URL が変わったものだけ、すぐに読み直す。
    pub fn set_calendars(&mut self, calendars: Arc<Vec<Calendar>>, cx: &mut Context<Self>) {
        if !self.calendars.follow(calendars, self.today()) {
            return;
        }
        self.values.schedule = self.calendars.schedule().clone();
        self.wake_events(cx);
        cx.notify();
    }

    /// ほかのプロセスからの「今すぐ読んで」。
    pub fn refresh_calendars(&mut self, cx: &mut Context<Self>) {
        log::info!("カレンダーを読み直します");
        self.calendars.refresh_now();
        self.wake_events(cx);
    }

    /// 眠っている読む処理を、すぐに起こす。
    ///
    /// 作り直すだけで、読む時刻は変えないので、通信は増えない。捨てられた読み込みと展開は、
    /// `Calendars` が覚えているので、作り直したループがそのまま続きを引き受ける。
    fn wake_events(&mut self, cx: &Context<Self>) {
        // 読む処理は、見えている間だけ持つ。
        self.events = None;
        self.follow_events(cx);
    }

    /// まだ時刻を読んでいなければ、今日として扱う日。
    fn today(&self) -> Date {
        self.values
            .time
            .map_or_else(|| clock::now().0.date, |time| time.date)
    }

    /// `Values::advance` と同じ。
    pub fn advance(&mut self, now: Instant, is_smooth: bool) -> bool {
        self.values.advance(now, is_smooth)
    }

    /// 読む値を `needs` に変える。
    ///
    /// 新しく要る項目は、読めるまで値がない。時刻は、戻ったときには読めている。
    pub fn follow(&mut self, needs: Needs, cx: &Context<Self>) {
        let last = mem::replace(&mut self.needs, needs);
        if self.needs.events != last.events {
            self.wake_events(cx);
        }
        if self.needs.sound != last.sound {
            self.mixer = self.needs.sound.then(|| Self::listen(cx)).flatten();
        }
        if self.needs.brightness != last.brightness {
            self.follow_screens(cx);
        }
        if self.needs.timer != last.timer {
            self.count_down(cx);
        }
        if (self.needs.agents, self.needs.usage) != (last.agents, last.usage) {
            self.follow_sources(cx);
        }
        let needs = &self.needs;
        if needs.metrics != last.metrics {
            // 前から見えていた項目の値は、次に読めるまで残す。
            let keep = |&metric: &Metric| (metric, self.values.gauge(metric).reading);
            let kept: Vec<_> = needs.metrics.iter().map(keep).collect();
            self.values.update(&kept);
            self.meter =
                (!needs.metrics.is_empty()).then(|| Self::read_meter(needs.metrics.clone(), cx));
        }
        if (needs.time, needs.seconds) != (last.time, last.seconds) {
            self.clock = needs.time.then(|| self.read_clock(cx));
        }
    }

    /// オンにした追加機能に合わせる。
    pub fn set_plugins(&mut self, plugins: &[Plugin], cx: &mut Context<Self>) {
        if self.plugins != plugins {
            self.plugins = plugins.to_vec();
            self.follow_sources(cx);
            self.sort_agents();
            cx.notify();
        }
    }

    /// `BRANDS` のアイコンを取り出せるアプリを探す。0.4 秒ほどかかる。
    fn find_brands(cx: &Context<Self>) -> Task<()> {
        let finding = cx.background_spawn(async move {
            let apps = apps::list()
                .inspect_err(|error| log::warn!("アプリの一覧を読めません: {error}"))
                .unwrap_or_default();
            BRANDS
                .iter()
                .filter_map(|(product, names)| {
                    let app = apps::find(&apps, names)?;
                    Some(((*product).to_owned(), app.to_owned()))
                })
                .collect()
        });
        cx.spawn(async move |live, cx| {
            let brands: HashMap<_, _> = finding.await;
            // 失敗するのは、終了中だけ。
            let _ = live.update(cx, |live, cx| {
                live.values.brands = Arc::new(brands);
                cx.notify();
            });
        })
    }

    /// 見えているタイルに要る追加機能だけを動かす。
    fn follow_sources(&mut self, cx: &Context<Self>) {
        if self.brands.is_none() && (self.needs.agents || self.needs.usage) {
            self.brands = Some(Self::find_brands(cx));
        }
        let needed = Wants {
            agents: self.needs.agents,
            usage: self.needs.usage,
        };
        for plugin in agents::AGENTS {
            let is_on = self.plugins.contains(&plugin);
            let wants = needed.of(plugin).filter(|_| is_on);
            let held = self.sources.iter().find(|source| source.plugin == plugin);
            if held.map(|source| source.wants) != wants {
                self.sources.retain(|source| source.plugin != plugin);
                self.sources
                    .extend(wants.map(|wants| Self::read_plugin(plugin, wants, cx)));
            }
            if !is_on {
                self.board.remove(plugin);
                self.usage.remove(plugin);
            }
        }
        self.sort_agents();
        self.gather_usage();
    }

    /// `plugin` を動かし、届いたものを受け取り続ける。落ちたら、しばらくしてから起動し直す。
    fn read_plugin(plugin: Plugin, wants: Wants, cx: &Context<Self>) -> Source {
        let task = cx.spawn(async move |live, cx| {
            let mut retries = agents::retries();
            while let Some(retry) = retries.next() {
                let started_at = Instant::now();
                let (sender, received) = async_channel::unbounded();
                let running = agents::start(plugin, wants, move |event| {
                    // 受け手がなくなるのは、タイルが隠れたときだけ。
                    let _ = sender.try_send(event);
                })
                .inspect_err(|error| log::error!("追加機能を起動できません: {error}"))
                .ok();
                let started = live.update(cx, |live, _| live.source(plugin, running));
                if started.is_err() {
                    return;
                }
                while let Ok(event) = received.recv().await {
                    let updated = live.update(cx, |live, cx| live.receive(plugin, event, cx));
                    if updated.is_err() {
                        return;
                    }
                }
                cx.background_executor().timer(retry).await;
                if started_at.elapsed() > STEADY {
                    // 長く動いていたので、続けて落ちてはいない。
                    retries = agents::retries();
                }
            }
        });
        Source {
            plugin,
            wants,
            running: None,
            _task: task,
        }
    }

    fn source(&mut self, plugin: Plugin, running: Option<Running>) {
        let mut sources = self.sources.iter_mut();
        if let Some(source) = sources.find(|source| source.plugin == plugin) {
            source.running = running;
        }
    }

    fn receive(&mut self, plugin: Plugin, event: agents::Event, cx: &mut Context<Self>) {
        match event {
            agents::Event::Agents(agents) => {
                self.board.set(plugin, agents);
                self.sort_agents();
            }
            agents::Event::Usage(usage) => {
                self.usage.set(plugin, usage);
                self.gather_usage();
            }
            agents::Event::Ended(problem) => {
                if let Some(problem) = problem {
                    log::warn!("{plugin:?} の追加機能: {problem}");
                }
                self.board.set(plugin, None);
                self.usage.set(plugin, None);
                self.source(plugin, None);
                self.sort_agents();
                self.gather_usage();
            }
        }
        cx.notify();
    }

    /// 届いているエージェントを、画面の順に並べる。押している間は、行を動かさない。
    fn sort_agents(&mut self) {
        if self.is_pressed {
            return;
        }
        self.values.agents = self.board.agents(SystemTime::now()).into();
        self.values.agents_feed = self.board.feed(&self.on(&agents::AGENTS));
    }

    fn gather_usage(&mut self) {
        self.values.usage = self.usage.usage().into();
        self.values.usage_feed = self.usage.feed(&self.on(&agents::USAGE));
    }

    /// `plugins` のうち、オンのもの。
    fn on(&self, plugins: &[Plugin]) -> Vec<Plugin> {
        let is_on = |plugin: &Plugin| self.plugins.contains(plugin);
        plugins.iter().copied().filter(is_on).collect()
    }

    /// `agent` を、その製品の画面に出すように頼む。
    pub fn open(&self, agent: &Agent) {
        let mut sources = self.sources.iter();
        let source = sources.find(|source| source.plugin == agent.plugin);
        if let Some(running) = source.and_then(|source| source.running.as_ref()) {
            agents::open(running, agent);
        }
    }

    /// タイマーを操作する。
    pub fn command(&mut self, command: Command, cx: &mut Context<Self>) {
        let now = Instant::now();
        if self.turned_at.is_some_and(|at| now - at < SETTLE) {
            return;
        }
        if command != Command::More {
            self.turned_at = Some(now);
        }
        self.values.timer.apply(command, now);
        if self.values.timer.done().is_none() {
            self.ringing = None;
        }
        self.count_down(cx);
        cx.notify();
    }

    /// PC がスリープから戻った。待っている間に寝ていた時間は、待ち時間に入らないので、数え直す。
    pub fn wake(&mut self, cx: &Context<Self>) {
        self.count_down(cx);
    }

    /// 時間になったのに、タイマーのタイルが見えていなければ、その長さ。
    pub fn unseen_alarm(&self) -> Option<String> {
        self.values.timer.done().filter(|_| !self.needs.timer)
    }

    /// 時間になるまで、残りの数字が変わるたびに描き直す。タイルが見えていなければ、待つだけ。
    fn count_down(&mut self, cx: &Context<Self>) {
        let is_shown = self.needs.timer;
        let next = move |timer: &Timer| timer.next(Instant::now(), is_shown);
        self.countdown = next(&self.values.timer).map(|mut wait| {
            cx.spawn(async move |live, cx| {
                loop {
                    cx.background_executor().timer(wait).await;
                    let updated = live.update(cx, |live, cx| {
                        cx.notify();
                        if live.values.timer.finish(Instant::now()) {
                            live.turned_at = Some(Instant::now());
                            live.ring(cx);
                        }
                        next(&live.values.timer)
                    });
                    let Ok(Some(next)) = updated else {
                        return;
                    };
                    wait = next;
                }
            })
        });
    }

    fn ring(&mut self, cx: &Context<Self>) {
        log::info!("タイマーの時間になりました");
        self.ringing = Alarm::start()
            .inspect_err(|error| log::error!("タイマーの音を鳴らせません: {error}"))
            .ok()
            .map(|alarm| {
                let quiet = cx.spawn(async move |live, cx| {
                    cx.background_executor().timer(RINGING).await;
                    // 失敗するのは、終了中だけ。
                    let _ = live.update(cx, |live, _| live.ringing = None);
                });
                (alarm, quiet)
            });
    }

    /// 音量を受け取り続ける。
    fn listen(cx: &Context<Self>) -> Option<(Mixer, Task<()>)> {
        let (sender, received) = async_channel::unbounded();
        let mixer = Mixer::start(move |sound| {
            // 受け手がなくなるのは、タイルが隠れたときだけ。
            let _ = sender.try_send(sound);
        })
        .inspect_err(|error| log::error!("音量を読むスレッドを作れません: {error}"))
        .ok()?;
        let task = cx.spawn(async move |live, cx| {
            while let Ok(sound) = received.recv().await {
                let updated = live.update(cx, |live, cx| live.hear(sound, cx));
                if updated.is_err() {
                    return;
                }
            }
        });
        Some((mixer, task))
    }

    /// 届いた音量に変える。
    fn hear(&mut self, sound: Sound, cx: &mut Context<Self>) {
        if self.is_pressed {
            self.waiting = Some(sound);
            return;
        }
        let apps = volume::arrange(&self.values.sound.apps, sound.apps);
        self.values.sound = Sound { apps, ..sound };
        cx.notify();
    }

    /// 明るさを調べるモニターを変える。画面に並べる順。
    pub fn set_targets(&mut self, targets: Vec<Target>, cx: &Context<Self>) {
        if self.targets != targets {
            self.targets = targets;
            self.follow_screens(cx);
        }
    }

    /// 見えていれば、今のモニターの明るさを読み始める。
    fn follow_screens(&mut self, cx: &Context<Self>) {
        // 前のものに頼んだ分は、済んでから終わる。
        self.waiting_screens = None;
        self.dimmer = (self.needs.brightness && !self.targets.is_empty())
            .then(|| Self::watch_screens(self.targets.clone(), cx))
            .flatten();
    }

    fn watch_screens(targets: Vec<Target>, cx: &Context<Self>) -> Option<(Dimmer, Task<()>)> {
        let (sender, received) = async_channel::unbounded();
        let dimmer = Dimmer::start(targets, move |report| {
            // 受け手がなくなるのは、タイルが隠れたときだけ。
            let _ = sender.try_send(report);
        })
        .inspect_err(|error| log::error!("明るさを読むスレッドを作れません: {error}"))
        .ok()?;
        let task = cx.spawn(async move |live, cx| {
            while let Ok(report) = received.recv().await {
                let updated = live.update(cx, |live, cx| live.light(report, cx));
                if updated.is_err() {
                    return;
                }
            }
        });
        Some((dimmer, task))
    }

    /// 届いた明るさに変える。
    fn light(&mut self, report: Report, cx: &mut Context<Self>) {
        // 頼んだばかりのものがあれば、そのあとの知らせを待つ。
        let is_latest = |(dimmer, _): &(Dimmer, _)| dimmer.is_latest(&report);
        if !self.dimmer.as_ref().is_some_and(is_latest) {
            return;
        }
        if self.is_pressed {
            self.waiting_screens = Some(report);
            return;
        }
        self.values.screens = Some(report.screens);
        cx.notify();
    }

    /// 指かマウスで、画面のどこかが押された。`let_go` まで、並びを変えない。
    pub fn press(&mut self) {
        self.is_pressed = true;
    }

    #[cfg(test)]
    pub fn is_pressed(&self) -> bool {
        self.is_pressed
    }

    pub fn is_sliding(&self) -> bool {
        self.slide.is_some()
    }

    /// `dial` を、なぞり始める。
    pub fn hold(&mut self, dial: Dial) {
        let level = match &dial {
            Dial::Volume(line) => volume::volume(&self.values.sound, line).map(|now| now.level),
            Dial::Brightness(monitor) => self.values.screen(*monitor).map(|now| now.level),
        };
        self.slide = level.map(|level| Slide::new(dial, level));
    }

    /// なぞり始めてから、帯の幅の `share` だけ右へ動いた。
    pub fn slide(&mut self, share: f32, cx: &mut Context<Self>) {
        let Some(slide) = &mut self.slide else {
            return;
        };
        if !slide.follow(share) {
            return;
        }
        let level = slide.level;
        match slide.what.clone() {
            Dial::Volume(line) => {
                let is_muted = false;
                volume::set_volume(&mut self.values.sound, &line, Volume { level, is_muted });
                if let Some((mixer, _)) = &self.mixer {
                    mixer.set_level(line, level);
                }
            }
            Dial::Brightness(monitor) => {
                if let Some(screen) = self.values.screen_mut(monitor) {
                    screen.level = level;
                    screen.is_fixed = false;
                }
                if let Some((dimmer, _)) = &mut self.dimmer {
                    dimmer.set(monitor, level);
                }
            }
        }
        cx.notify();
    }

    /// 帯か一覧から離れた。
    pub fn let_go(&mut self, cx: &mut Context<Self>) {
        if mem::take(&mut self.is_pressed) {
            // 押している間に届いた分を出す。
            self.sort_agents();
            cx.notify();
        }
        let slide = self.slide.take();
        if let Some(mut sound) = self.waiting.take() {
            // 届いたのは、なぞり終える前のものかもしれない。
            if let Some(Slide {
                what: Dial::Volume(line),
                ..
            }) = slide
                && let Some(last) = volume::volume(&self.values.sound, &line)
            {
                volume::set_volume(&mut sound, &line, last);
            }
            self.hear(sound, cx);
        }
        if let Some(report) = self.waiting_screens.take() {
            self.light(report, cx);
        }
    }

    /// `line` を消音にするか、解く。
    pub fn toggle_mute(&mut self, line: Line, cx: &mut Context<Self>) {
        let Some(volume) = volume::volume(&self.values.sound, &line) else {
            return;
        };
        let is_muted = !volume.is_muted;
        volume::set_volume(&mut self.values.sound, &line, Volume { is_muted, ..volume });
        if let Some((mixer, _)) = &self.mixer {
            mixer.set_muted(line, is_muted);
        }
        cx.notify();
    }

    /// 予定を使うタイルが見えていて、カレンダーがあれば、読み続ける。
    fn follow_events(&mut self, cx: &Context<Self>) {
        if self.events.is_some() || !self.needs.events || self.calendars.is_empty() {
            return;
        }
        self.events = Some(cx.spawn(async move |live, cx| {
            loop {
                let step = live.update(cx, |live, _| live.calendars.next(Instant::now()));
                let Ok(step) = step else {
                    return;
                };
                match step {
                    Step::Wait(wait) => cx.background_executor().timer(wait).await,
                    Step::Build(feeds, from, until, token) => {
                        let started = Instant::now();
                        let agenda = cx
                            .background_spawn(async move { schedule::build(&feeds, from, until) })
                            .await;
                        log::debug!(
                            "予定を {} 件に展開しました（{} ミリ秒）",
                            agenda.len(),
                            started.elapsed().as_millis()
                        );
                        let stored = live.update(cx, |live, cx| {
                            live.calendars.store_agenda(agenda, token);
                            live.values.schedule = live.calendars.schedule().clone();
                            cx.notify();
                        });
                        if stored.is_err() {
                            return;
                        }
                    }
                    Step::Read(index, url, since) => {
                        let started = Instant::now();
                        let got = cx
                            .background_spawn(async move { schedule::read(&url, since) })
                            .await;
                        log::debug!(
                            "カレンダー {index} に {} ミリ秒かかりました",
                            started.elapsed().as_millis()
                        );
                        let stored = live.update(cx, |live, cx| {
                            let time = live.values.time.unwrap_or_else(|| clock::now().0);
                            if live.calendars.store(index, got, time) {
                                live.values.schedule = live.calendars.schedule().clone();
                                cx.notify();
                            }
                        });
                        if stored.is_err() {
                            return;
                        }
                    }
                }
            }
        }));
    }

    /// 時刻を読み、そのあとは、秒が変わるたびに読み直す。
    fn read_clock(&mut self, cx: &Context<Self>) -> Task<()> {
        let (time, mut left) = clock::now();
        self.values.time = Some(self.shown(time));
        cx.spawn(async move |live, cx| {
            loop {
                cx.background_executor().timer(left).await;
                let (time, next) = clock::now();
                left = next;
                let updated = live.update(cx, |live, cx| {
                    let shown = Some(live.shown(time));
                    if live.values.time != shown {
                        // 日付が変わったら、取ってきた予定から展開し直す。通信はしない。
                        if live.calendars.retime(time.date) {
                            live.values.schedule = live.calendars.schedule().clone();
                            // 読む処理は `Step::Wait` で眠っているので、起こさないと、
                            // 展開し直すまで最大 15 分かかる。
                            live.wake_events(cx);
                        }
                        live.values.time = shown;
                        if live.needs.agents {
                            // 終わってからの時間で、省くものが変わる。
                            live.sort_agents();
                        }
                        cx.notify();
                    }
                });
                if updated.is_err() {
                    return;
                }
            }
        })
    }

    /// 秒を出すタイルが見えていなければ、分が変わるまで描き直さないように、秒を捨てる。
    fn shown(&self, time: LocalTime) -> LocalTime {
        let second = if self.needs.seconds { time.second } else { 0 };
        LocalTime { second, ..time }
    }

    fn read_meter(metrics: Vec<Metric>, cx: &Context<Self>) -> Task<()> {
        cx.spawn(async move |live, cx| {
            let mut meter = cx
                .background_spawn(async move { Meter::start(&metrics) })
                .await;
            let mut wait = FIRST;
            loop {
                cx.background_executor().timer(wait).await;
                wait = INTERVAL;
                let readings;
                (meter, readings) = cx
                    .background_spawn(async move {
                        let readings = meter.read();
                        (meter, readings)
                    })
                    .await;
                let updated = live.update(cx, |live, cx| {
                    if live.values.update(&readings) {
                        cx.notify();
                    }
                });
                if updated.is_err() {
                    return;
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(percent: f32) -> Option<Reading> {
        Some(Reading::Load {
            percent,
            temperature: None,
        })
    }

    #[test]
    fn warning_stays_until_the_usage_falls_below_88() {
        let mut values = Values::default();
        for (percent, expected) in [
            (89.4, false),
            (89.5, true),
            (95., true),
            (88., true),
            (87.4, false),
            (89., false),
        ] {
            values.update(&[(Metric::Cpu, load(percent))]);
            assert_eq!(values.gauge(Metric::Cpu).is_high, expected, "{percent}");
        }
        values.update(&[(Metric::Cpu, load(95.))]);
        values.update(&[(Metric::Cpu, None)]);
        assert!(!values.gauge(Metric::Cpu).is_high, "読めなかった回");
    }

    #[test]
    fn busy_network_does_not_warn() {
        let reading = Reading::Traffic {
            received: 1e8,
            sent: 0.,
            share: 1.,
        };
        let values = Values::of(&[(Metric::Network, Some(reading))]);
        assert!(!values.gauge(Metric::Network).is_high);
    }

    #[test]
    fn same_values_do_not_count_as_a_change() {
        let mut values = Values::default();
        assert!(values.update(&[(Metric::Cpu, load(10.))]));
        assert!(!values.update(&[(Metric::Cpu, load(10.))]));
        assert!(values.update(&[(Metric::Cpu, None)]));
        assert!(values.update(&[]));
    }

    #[test]
    fn bar_glides_to_the_new_length_and_stops() {
        let start = Instant::now();
        let at = |millis| start + Duration::from_millis(millis);
        let mut values = Values::of(&[(Metric::Cpu, load(20.))]);
        assert!(!values.advance(start, true), "止まっている");

        values.update(&[(Metric::Cpu, load(60.))]);
        // 最初のコマは、値が届いてから遅れて描かれる。
        assert!(values.advance(at(300), true));
        assert_eq!(values.gauge(Metric::Cpu).bar, 20.);
        let mut last = 20.;
        for millis in (310..600).step_by(10) {
            assert!(values.advance(at(millis), true), "{millis}");
            let bar = values.gauge(Metric::Cpu).bar;
            assert!((last..=60.).contains(&bar), "{millis}: {last} -> {bar}");
            last = bar;
        }
        assert!(!values.advance(at(700), true), "1 px に満たない");
        assert_eq!(values.gauge(Metric::Cpu).bar, 60.);
    }

    #[test]
    fn bar_turns_from_where_it_is_when_a_new_value_arrives() {
        let start = Instant::now();
        let mut values = Values::of(&[(Metric::Cpu, load(0.))]);
        values.update(&[(Metric::Cpu, load(80.))]);
        values.advance(start, true);
        values.advance(start + GLIDE / 4, true);
        let middle = values.gauge(Metric::Cpu).bar;
        assert!((1. ..79.).contains(&middle), "{middle}");
        values.update(&[(Metric::Cpu, load(10.))]);
        values.advance(start + GLIDE / 2, true);
        assert_eq!(values.gauge(Metric::Cpu).bar, middle);
    }

    #[test]
    fn bar_jumps_when_it_is_not_smooth() {
        let mut values = Values::default();
        values.update(&[(Metric::Cpu, load(60.))]);
        assert!(!values.advance(Instant::now(), false));
        assert_eq!(values.gauge(Metric::Cpu).bar, 60.);
    }

    #[test]
    fn nothing_moves_while_the_lengths_are_the_same() {
        let warm = |temperature| {
            Some(Reading::Load {
                percent: 20.,
                temperature: Some(temperature),
            })
        };
        let mut values = Values::of(&[(Metric::Gpu, warm(50.))]);
        assert!(values.update(&[(Metric::Gpu, warm(51.))]));
        assert!(!values.advance(Instant::now(), true));
    }

    /// 予定の題名も、取ってきたカレンダーの名前も、`Debug` に出ない。
    #[test]
    fn debug_does_not_show_what_is_in_the_schedule() {
        use crate::{
            events::Feed,
            widgets::schedule::{self, State},
        };

        let feed = Feed::parse(
            "BEGIN:VCALENDAR\nX-WR-CALNAME:ないしょの予定表\nBEGIN:VEVENT\nUID:a\n\
             DTSTART;VALUE=DATE:20261225\nSUMMARY:ひみつの打ち合わせ\n\
             LOCATION:どこか\nEND:VEVENT\nEND:VCALENDAR\n",
        );
        let from = Date::new(2026, 12, 1);
        let until = Date::new(2027, 1, 22);
        let agenda = schedule::build(&[(0, Arc::new(feed))], from, until);
        let values = Values {
            schedule: Schedule::of(agenda, Vec::new(), State::Ready),
            ..Values::default()
        };
        let shown = format!("{values:?}");
        for secret in ["ひみつ", "どこか", "ないしょ"] {
            assert!(!shown.contains(secret), "{shown}");
        }
        assert!(shown.contains("events: 1"), "{shown}");
    }

    #[test]
    fn items_on_several_tiles_are_read_only_once() {
        let mut needs = Needs::default();
        needs.add(&[Metric::Cpu, Metric::Gpu]);
        needs.add(&[Metric::Memory, Metric::Cpu]);
        assert_eq!(needs.metrics, [Metric::Cpu, Metric::Gpu, Metric::Memory]);
    }
}
