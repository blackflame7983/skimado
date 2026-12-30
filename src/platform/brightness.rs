//! モニターの明るさ。外付けのモニターに、映像のケーブルを通して頼む（DDC/CI）。
//!
//! 1回のやり取りに 50 ms ほどかかり、答えないこともある。画面を止めないように、専用のスレッドで行う。

use std::{
    ffi::c_void,
    fmt, iter,
    sync::{
        Arc,
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Devices::Display::{
            DestroyPhysicalMonitor, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR,
            GetPhysicalMonitorsFromHMONITOR, PHYSICAL_MONITOR, SetMonitorBrightness,
        },
        Foundation::{ERROR_NOT_FOUND, HANDLE},
        Graphics::Gdi::HMONITOR,
    },
    core::{BOOL, Result},
};

use crate::surface::MonitorId;

/// 変えた値が、モニターから読めるようになるまでの時間。測った3台は、どれも 0.2 秒以内だった。
const SETTLE: Duration = Duration::from_millis(400);
/// 答えないモニターに、もう一度頼むまでの時間と、続けて頼む回数。
const PAUSE: Duration = Duration::from_millis(100);
const TRIES: u32 = 3;
/// 開けないモニターを、もう一度開くまでの時間と、その回数。いつも開けないモニターに、頼み続けない。
const RETRY_DELAY: Duration = Duration::from_secs(5);
const RETRIES: u32 = 3;

/// 明るさを調べるモニター。
#[derive(Clone, PartialEq, Eq)]
pub struct Target {
    pub monitor: MonitorId,
    /// 画面に出す名前。
    pub name: Arc<str>,
    pub is_hdr: bool,
}

/// 明るさを変えられるモニター。
#[derive(Clone, PartialEq)]
pub struct Screen {
    pub monitor: MonitorId,
    pub name: Arc<str>,
    /// 0 から 1。
    pub level: f32,
    /// 最後に頼んだ明るさを、受け取ったのに変えなかったか。HDR の間は変えないモニターがある。
    pub is_fixed: bool,
    /// HDR で映しているか。頼んだ値を受け取って答えも変えるのに、画面の明るさは変えないモニターがある。
    pub is_hdr: bool,
}

/// モニターの名前は、ログに書かない。
impl fmt::Debug for Screen {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_struct("Screen")
            .field("level", &self.level)
            .field("is_fixed", &self.is_fixed)
            .finish_non_exhaustive()
    }
}

/// 今の明るさ。
#[derive(Debug, Clone)]
pub struct Report {
    /// 頼んだ順。変えられないモニターは含まない。
    pub screens: Vec<Screen>,
    /// `Dimmer::set` で頼まれたうち、済ませた数。
    pub done: u64,
}

enum Event {
    Set(MonitorId, f32),
    Stop,
}

/// 明るさを知らせて、変える。破棄すると、頼まれた分を済ませてからやめる。
pub struct Dimmer {
    events: Sender<Event>,
    asked: u64,
}

impl Dimmer {
    /// 始めたときの明るさを1回、そのあとは `set` のたびに、落ち着いてから知らせる。`on_change` は専用の
    /// スレッドで呼ぶ。
    ///
    /// モニターのボタンで変えた明るさは、知らせが来ないので、わからない。
    pub fn start(
        targets: Vec<Target>,
        on_change: impl Fn(Report) + Send + 'static,
    ) -> Result<Self> {
        let (events, received) = mpsc::channel();
        thread::Builder::new()
            .name("brightness".into())
            .spawn(move || Desk::new(targets).run(&on_change, &received))?;
        Ok(Self { events, asked: 0 })
    }

    /// 明るさを 0 から 1 の `level` にする。
    pub fn set(&mut self, monitor: MonitorId, level: f32) {
        self.asked += 1;
        // 失敗するのは、パニックしてスレッドがもうないときだけ。報告は、パニックフックに任せる。
        let _ = self.events.send(Event::Set(monitor, level.clamp(0., 1.)));
    }

    /// `report` より後に頼んだものがないか。あれば、`report` の明るさはもう古い。
    pub fn is_latest(&self, report: &Report) -> bool {
        report.done == self.asked
    }
}

impl Drop for Dimmer {
    fn drop(&mut self) {
        let _ = self.events.send(Event::Stop);
    }
}

/// 調べるモニターと、開けたもの。
struct Desk {
    targets: Vec<Target>,
    panels: Vec<Panel>,
    done: u64,
}

impl Desk {
    fn new(targets: Vec<Target>) -> Self {
        Self {
            targets,
            panels: Vec::new(),
            done: 0,
        }
    }

    /// 専用のスレッドの本体。`Stop` が届くまで動く。
    fn run(mut self, on_change: &impl Fn(Report), received: &Receiver<Event>) {
        let started = Instant::now();
        let mut retries = 0;
        let mut open_at = self.open(&mut retries);
        log::debug!(
            "モニター {} 台のうち {} 台の明るさを読みました（{} ミリ秒）",
            self.targets.len(),
            self.panels.len(),
            started.elapsed().as_millis()
        );
        on_change(self.report());
        // 変えたものを確かめる時刻。
        let mut check_at: Option<Instant> = None;
        loop {
            let next = [open_at, check_at].into_iter().flatten().min();
            let first = match next {
                None => received.recv().map_err(|_| RecvTimeoutError::Disconnected),
                Some(at) => received.recv_timeout(at.saturating_duration_since(Instant::now())),
            };
            match first {
                Ok(first) => {
                    let events = iter::once(first).chain(received.try_iter());
                    let (wanted, count, is_stopped) = newest(events);
                    for (monitor, level) in wanted {
                        if let Err(error) = self.set(monitor, level) {
                            log::warn!("モニターの明るさを変えられません: {error}");
                            // つなぎ直されたのかもしれないので、開き直す。
                            self.panels.retain(|panel| panel.monitor != monitor);
                            retries = 0;
                            open_at = Some(Instant::now());
                        }
                    }
                    self.done += count;
                    if is_stopped {
                        return;
                    }
                    if count > 0 {
                        check_at = Some(Instant::now() + SETTLE);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            let is_due = |at: Option<Instant>| at.is_some_and(|at| at <= Instant::now());
            // なぞっている間は、開き直さない。その間、動きが止まる。
            let opens = is_due(open_at) && check_at.is_none();
            let checks = is_due(check_at);
            if checks {
                check_at = None;
                self.panels.iter_mut().for_each(Panel::check);
            }
            if opens {
                open_at = self.open(&mut retries);
            }
            if opens || checks {
                on_change(self.report());
            } else if is_due(open_at) {
                // 確かめ終わるまで待つ。
                open_at = check_at.map(|at| at + PAUSE);
            }
        }
    }

    /// まだ開けていないモニターを開く。開けないものがあれば、次に試す時刻を返す。
    fn open(&mut self, retries: &mut u32) -> Option<Instant> {
        for target in &self.targets {
            if self.panel(target.monitor).is_none() {
                match Panel::open(target.monitor) {
                    Ok(panel) => self.panels.push(panel),
                    Err(error) => log::debug!("モニターの明るさを読めません: {error}"),
                }
            }
        }
        let is_partial = self.panels.len() < self.targets.len() && *retries < RETRIES;
        *retries += u32::from(is_partial);
        is_partial.then(|| Instant::now() + RETRY_DELAY)
    }

    fn panel(&self, monitor: MonitorId) -> Option<&Panel> {
        self.panels.iter().find(|panel| panel.monitor == monitor)
    }

    fn set(&mut self, monitor: MonitorId, level: f32) -> Result<()> {
        let mut panels = self.panels.iter_mut();
        match panels.find(|panel| panel.monitor == monitor) {
            Some(panel) => panel.set(level),
            // 外れたところ。
            None => Ok(()),
        }
    }

    fn report(&self) -> Report {
        let screen = |target: &Target| {
            let panel = self.panel(target.monitor)?;
            Some(Screen {
                monitor: target.monitor,
                name: target.name.clone(),
                level: panel.range.share(panel.now),
                is_fixed: panel.is_fixed,
                is_hdr: target.is_hdr,
            })
        };
        Report {
            screens: self.targets.iter().filter_map(screen).collect(),
            done: self.done,
        }
    }
}

/// たまっていた頼みを、モニターごとに最後のものだけにする。頼まれた数と、やめるよう頼まれたかも返す。
fn newest(events: impl Iterator<Item = Event>) -> (Vec<(MonitorId, f32)>, u64, bool) {
    let mut wanted: Vec<(MonitorId, f32)> = Vec::new();
    let mut count = 0;
    for event in events {
        let Event::Set(monitor, level) = event else {
            return (wanted, count, true);
        };
        count += 1;
        match wanted.iter_mut().find(|(at, _)| *at == monitor) {
            Some((_, last)) => *last = level,
            None => wanted.push((monitor, level)),
        }
    }
    (wanted, count, false)
}

/// モニターが受け取る値の範囲。最大が 100 でないモニターもある。
#[derive(Debug, Clone, Copy, PartialEq)]
struct Range {
    least: u32,
    most: u32,
}

impl Range {
    fn share(self, value: u32) -> f32 {
        let above = value.clamp(self.least, self.most) - self.least;
        above as f32 / (self.most - self.least) as f32
    }

    fn value(self, share: f32) -> u32 {
        self.least + (share * (self.most - self.least) as f32).round() as u32
    }
}

/// 開いたモニター。
struct Panel {
    monitor: MonitorId,
    handle: HANDLE,
    range: Range,
    /// 最後に読めた値。
    now: u32,
    /// 頼んで、まだ確かめていない値。
    wanted: Option<u32>,
    is_fixed: bool,
}

impl Panel {
    fn open(monitor: MonitorId) -> Result<Self> {
        let handle = open(HMONITOR(monitor.0 as *mut c_void))?;
        let mut panel = Self {
            monitor,
            handle,
            range: Range { least: 0, most: 0 },
            now: 0,
            wanted: None,
            is_fixed: false,
        };
        (panel.range, panel.now) = panel.read()?;
        Ok(panel)
    }

    fn read(&self) -> Result<(Range, u32)> {
        again(|| {
            let (mut least, mut now, mut most) = (0, 0, 0);
            // SAFETY: handle は開いたもの。書き込み先は3つともローカル変数。
            BOOL(unsafe { GetMonitorBrightness(self.handle, &mut least, &mut now, &mut most) })
                .ok()?;
            if least >= most {
                return Err(ERROR_NOT_FOUND.into());
            }
            Ok((Range { least, most }, now))
        })
    }

    fn set(&mut self, level: f32) -> Result<()> {
        let value = self.range.value(level);
        // SAFETY: handle は開いたもの。
        again(|| BOOL(unsafe { SetMonitorBrightness(self.handle, value) }).ok())?;
        self.wanted = Some(value);
        Ok(())
    }

    /// 頼んだ値になったかを確かめる。
    fn check(&mut self) {
        let Some(wanted) = self.wanted.take() else {
            return;
        };
        match self.read() {
            Ok((_, now)) => {
                self.is_fixed = is_fixed(self.now, wanted, now);
                self.now = now;
            }
            Err(error) => {
                // 受け取ったので、変わったとみなす。
                log::debug!("変えた明るさを確かめられません: {error}");
                self.now = wanted;
            }
        }
    }
}

impl Drop for Panel {
    fn drop(&mut self) {
        // SAFETY: 開いたものを、1回だけ閉じる。
        let _ = unsafe { DestroyPhysicalMonitor(self.handle) };
    }
}

/// `before` から `wanted` に変えるよう頼んだのに、`now` のままか。刻みの粗いモニターは、近い値になる。
fn is_fixed(before: u32, wanted: u32, now: u32) -> bool {
    now == before && wanted.abs_diff(before) > 1
}

/// 答えなければ、少し待って、もう一度頼む。
fn again<T>(mut ask: impl FnMut() -> Result<T>) -> Result<T> {
    let mut left = TRIES;
    loop {
        left -= 1;
        match ask() {
            Err(_) if left > 0 => thread::sleep(PAUSE),
            answer => return answer,
        }
    }
}

/// 複製で映している2台は、1つのモニターとして見える。先頭だけを使う。
fn open(monitor: HMONITOR) -> Result<HANDLE> {
    let mut count = 0;
    // SAFETY: 書き込み先はローカル変数。もうないモニターなら、失敗する。
    unsafe { GetNumberOfPhysicalMonitorsFromHMONITOR(monitor, &mut count) }?;
    let mut all = vec![PHYSICAL_MONITOR::default(); count as usize];
    // SAFETY: 渡す長さは、確保した Vec の長さ。
    unsafe { GetPhysicalMonitorsFromHMONITOR(monitor, &mut all) }?;
    let mut handles = all.iter().map(|monitor| monitor.hPhysicalMonitor);
    let first = handles.next().ok_or(ERROR_NOT_FOUND)?;
    for other in handles {
        // SAFETY: 開いたばかりのものを、1回だけ閉じる。
        let _ = unsafe { DestroyPhysicalMonitor(other) };
    }
    Ok(first)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::monitors;

    #[test]
    fn only_the_last_level_of_each_monitor_is_sent() {
        let [a, b] = [1, 2].map(MonitorId);
        let events = [
            Event::Set(a, 0.1),
            Event::Set(b, 0.5),
            Event::Set(a, 0.2),
            Event::Stop,
            Event::Set(a, 0.9),
        ];
        let expected = (vec![(a, 0.2), (b, 0.5)], 3, true);
        assert_eq!(newest(events.into_iter()), expected);
    }

    #[test]
    fn level_uses_the_whole_range_of_the_monitor() {
        let range = Range {
            least: 20,
            most: 220,
        };
        for (share, value) in [(0., 20), (0.5, 120), (1., 220)] {
            assert_eq!(range.value(share), value);
            assert_eq!(range.share(value), share);
        }
        assert_eq!(range.share(5), 0., "範囲の外");
    }

    #[test]
    fn monitor_that_ignores_the_request_is_told_apart() {
        assert!(is_fixed(23, 13, 23));
        assert!(!is_fixed(23, 13, 13));
        assert!(!is_fixed(23, 13, 15), "刻みが粗い");
        assert!(!is_fixed(23, 23, 23), "同じ値を頼んだ");
        assert!(!is_fixed(23, 24, 23), "刻みに届かない");
    }

    /// 1台ずつ、10% だけ変えて、元に戻す。
    ///
    /// 実行: `cargo test brightness_is -- --ignored --nocapture`
    #[test]
    #[ignore = "明るさを変えられるモニターが要る。本物の画面が、少しの間だけ暗くなる"]
    fn brightness_is_changed_and_checked() {
        let topology = monitors::topology().unwrap();
        let targets: Vec<_> = topology
            .monitors
            .iter()
            .map(|monitor| Target {
                monitor: monitor.id,
                name: monitor.name.clone().unwrap_or_default().into(),
                is_hdr: monitor.is_hdr,
            })
            .collect();
        let (sender, received) = mpsc::channel();
        let started = Instant::now();
        let mut dimmer = Dimmer::start(targets, move |report| {
            let _ = sender.send(report);
        })
        .unwrap();
        let first = received.recv_timeout(Duration::from_secs(20)).unwrap();
        println!(
            "{} 台を読む: {} ms",
            first.screens.len(),
            started.elapsed().as_millis()
        );
        assert!(!first.screens.is_empty());
        let settled = |dimmer: &Dimmer| loop {
            let report = received.recv_timeout(Duration::from_secs(10)).unwrap();
            if dimmer.is_latest(&report) {
                return report.screens;
            }
        };
        for screen in &first.screens {
            let way = if screen.level > 0.2 { -0.01 } else { 0.01 };
            let started = Instant::now();
            for step in 1..=10 {
                dimmer.set(screen.monitor, screen.level + way * step as f32);
            }
            let find = |screens: Vec<Screen>| {
                let mut screens = screens.into_iter();
                screens.find(|now| now.monitor == screen.monitor).unwrap()
            };
            let changed = find(settled(&dimmer));
            println!(
                "{:.2} -> {:.2} 固定: {} HDR: {} ({} ms)",
                screen.level,
                changed.level,
                changed.is_fixed,
                changed.is_hdr,
                started.elapsed().as_millis()
            );
            dimmer.set(screen.monitor, screen.level);
            let back = find(settled(&dimmer));
            assert!((back.level - screen.level).abs() < 0.011, "{back:?}");
            let moved = (changed.level - screen.level).abs();
            assert!(changed.is_fixed == (moved < 0.011), "{changed:?}");
        }
    }
}
