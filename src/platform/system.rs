//! PC のリソースの今の値。
//!
//! パフォーマンス カウンター（PDH）は使わない。読み始めるだけで、専有メモリが約 5 MB 増える。

use std::{
    mem,
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::FILETIME,
        Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives},
        System::{
            SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
            Threading::GetSystemTimes,
            WindowsProgramming::DRIVE_FIXED,
        },
    },
    core::{HSTRING, Result},
};

use super::{gpu, network};
use crate::config::Metric;

/// 1項目の値。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Reading {
    /// 使用率。
    Load {
        /// 0 から 100。
        percent: f32,
        /// 摂氏。測れなければ `None`。
        temperature: Option<f32>,
    },
    /// 全体のうち使っている量。バイト数。
    Amount { used: u64, total: u64 },
    /// 通信の速さ。1秒あたりのバイト数。
    Traffic {
        received: f64,
        sent: f64,
        /// 回線の速さに対する割合。受信と送信の大きい方で、0 から 1。
        share: f32,
    },
}

impl Reading {
    /// 使っている割合。0 から 100 の整数に丸める。
    pub fn percent(self) -> f32 {
        match self {
            Self::Load { percent, .. } => percent,
            Self::Amount { total: 0, .. } => 0.,
            Self::Amount { used, total } => (used as f64 / total as f64 * 100.) as f32,
            Self::Traffic { share, .. } => share * 100.,
        }
        .round()
        .clamp(0., 100.)
    }
}

/// 1項目の今の値を読む。値がまだないか、測れないものなら `None`。
///
/// 差を取る項目は、作ったときから、または前に読んだときからの値になる。
pub type Probe = Box<dyn FnMut() -> Result<Option<Reading>> + Send>;

/// 選んだ項目を読む。合わせて数ミリ秒かかるので、バックグラウンドのスレッドで使う。
pub struct Meter(Vec<Gauge>);

struct Gauge {
    metric: Metric,
    /// 読めなければ捨てて、次に読むときに作り直す。
    probe: Option<Probe>,
    has_failed: bool,
}

impl Meter {
    pub fn start(metrics: &[Metric]) -> Self {
        let gauge = |&metric| {
            let mut gauge = Gauge {
                metric,
                probe: None,
                has_failed: false,
            };
            gauge.read(|| open(metric));
            gauge
        };
        Self(metrics.iter().map(gauge).collect())
    }

    /// すべての項目の今の値。`start` に渡した順に並ぶ。
    pub fn read(&mut self) -> Vec<(Metric, Option<Reading>)> {
        let read = |gauge: &mut Gauge| {
            let metric = gauge.metric;
            (metric, gauge.read(|| open(metric)))
        };
        self.0.iter_mut().map(read).collect()
    }
}

impl Gauge {
    /// `open` で作った回は、値がない。
    fn read(&mut self, open: impl FnOnce() -> Result<Probe>) -> Option<Reading> {
        let result = match self.probe.take() {
            Some(mut probe) => probe().map(|reading| (reading, probe)),
            None => open().map(|probe| (None, probe)),
        };
        let had_failed = mem::replace(&mut self.has_failed, result.is_err());
        match result {
            Ok((reading, probe)) => {
                self.probe = Some(probe);
                reading
            }
            Err(error) => {
                // 毎秒読むので、失敗が続く間は、最初の1回だけを記録する。
                if !had_failed {
                    log::warn!("{:?} の値を読めません: {error}", self.metric);
                }
                None
            }
        }
    }
}

fn open(metric: Metric) -> Result<Probe> {
    match metric {
        Metric::Cpu => cpu(),
        Metric::Gpu => gpu::load(),
        Metric::Memory => Ok(Box::new(|| memory().map(Some))),
        Metric::Vram => gpu::memory(),
        Metric::Network => network::traffic(),
        Metric::Disk(drive) => Ok(disk(drive)),
    }
}

fn cpu() -> Result<Probe> {
    let mut last = CpuTimes::now()?;
    Ok(Box::new(move || {
        let now = CpuTimes::now()?;
        let busy = now.busy_since(mem::replace(&mut last, now));
        Ok(busy.map(|percent| Reading::Load {
            percent,
            temperature: None,
        }))
    }))
}

/// 起動してからの、全コアの時間の合計。100 ナノ秒単位。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CpuTimes {
    idle: u64,
    total: u64,
}

impl CpuTimes {
    fn now() -> Result<Self> {
        let (mut idle, mut kernel, mut user) = Default::default();
        // SAFETY: 書き込み先は、3つともローカル変数。
        unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }?;
        let ticks =
            |time: FILETIME| u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
        Ok(Self {
            idle: ticks(idle),
            // カーネルの時間は、アイドルの時間を含む。
            total: ticks(kernel) + ticks(user),
        })
    }

    /// 時間が進んでいなければ `None`。
    fn busy_since(self, last: Self) -> Option<f32> {
        let total = self
            .total
            .checked_sub(last.total)
            .filter(|&total| total > 0)?;
        let idle = self.idle.saturating_sub(last.idle) as f32;
        Some((100. - idle / total as f32 * 100.).clamp(0., 100.))
    }
}

fn memory() -> Result<Reading> {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: dwLength は、渡す構造体の大きさと同じ。
    unsafe { GlobalMemoryStatusEx(&mut status) }?;
    Ok(Reading::Amount {
        used: status.ullTotalPhys.saturating_sub(status.ullAvailPhys),
        total: status.ullTotalPhys,
    })
}

/// `drive` の容量。毎秒は変わらないので、30 秒ごとに読み直す。
fn disk(drive: char) -> Probe {
    const INTERVAL: Duration = Duration::from_secs(30);
    let mut last: Option<(Instant, Option<Reading>)> = None;
    Box::new(move || {
        if let Some((at, reading)) = last
            && at.elapsed() < INTERVAL
        {
            return Ok(reading);
        }
        let reading = capacity(drive)?;
        last = Some((Instant::now(), reading));
        Ok(reading)
    })
}

/// PC に固定されたドライブ。
pub fn fixed_drives() -> Vec<char> {
    // SAFETY: ポインターを渡さない。
    let used = unsafe { GetLogicalDrives() };
    (0..26_u8)
        .filter(|bit| used & 1 << bit != 0)
        .map(|bit| char::from(b'A' + bit))
        .filter(|drive| is_fixed(&root(*drive)))
        .collect()
}

fn root(drive: char) -> HSTRING {
    HSTRING::from(format!(r"{drive}:\"))
}

fn is_fixed(root: &HSTRING) -> bool {
    // SAFETY: root は、呼び出しの間ずっと生きている。
    unsafe { GetDriveTypeW(root) == DRIVE_FIXED }
}

/// PC に固定されたドライブでなければ `None`。
///
/// ネットワークのドライブは、つながらないと答えが返るまで長く待つので、読まない。
fn capacity(drive: char) -> Result<Option<Reading>> {
    let root = root(drive);
    if !is_fixed(&root) {
        return Ok(None);
    }
    let (mut total, mut free) = (0, 0);
    // SAFETY: root は、呼び出しの間ずっと生きている。書き込み先は、どちらもローカル変数。
    unsafe { GetDiskFreeSpaceExW(&root, None, Some(&mut total), Some(&mut free)) }?;
    Ok(Some(Reading::Amount {
        used: total.saturating_sub(free),
        total,
    }))
}

#[cfg(test)]
mod tests {
    use std::{
        sync::atomic::{AtomicBool, AtomicU32, Ordering},
        thread,
    };

    use windows::Win32::Foundation::E_FAIL;

    use super::*;

    #[test]
    fn cpu_usage_is_the_share_of_the_time_not_idle() {
        let last = CpuTimes {
            idle: 1_000,
            total: 2_000,
        };
        let after = |idle, total| CpuTimes { idle, total }.busy_since(last);
        assert_eq!(after(1_750, 3_000), Some(25.));
        assert_eq!(after(1_000, 3_000), Some(100.));
        assert_eq!(after(2_000, 3_000), Some(0.));
        assert_eq!(after(1_000, 2_000), None, "時間が進んでいない");
    }

    #[test]
    fn probe_is_made_again_only_after_a_failure() {
        static WORKS: AtomicBool = AtomicBool::new(true);
        static OPENED: AtomicU32 = AtomicU32::new(0);
        fn value() -> Result<Option<Reading>> {
            match WORKS.load(Ordering::Relaxed) {
                true => Ok(Some(Reading::Amount { used: 1, total: 2 })),
                false => Err(E_FAIL.into()),
            }
        }
        let open = || {
            OPENED.fetch_add(1, Ordering::Relaxed);
            value()?;
            Ok(Box::new(value) as Probe)
        };
        let mut gauge = Gauge {
            metric: Metric::Cpu,
            probe: None,
            has_failed: false,
        };
        for (works, has_value, opened) in [
            (true, false, 1),
            (true, true, 1),
            (true, true, 1),
            (false, false, 1),
            (false, false, 2),
            (true, false, 3),
            (true, true, 3),
        ] {
            WORKS.store(works, Ordering::Relaxed);
            assert_eq!(gauge.read(open).is_some(), has_value);
            assert_eq!(OPENED.load(Ordering::Relaxed), opened);
        }
    }

    #[test]
    fn drives_that_are_not_fixed_have_no_capacity() {
        // 使っていない文字を選ぶ。すべて使っている PC では、確かめるものがない。
        // SAFETY: ポインターを渡さない。
        let used = unsafe { GetLogicalDrives() };
        if let Some(letter) = (0..26_u8).rev().find(|bit| used & 1 << bit == 0) {
            let drive = char::from(b'A' + letter);
            assert_eq!(capacity(drive).unwrap(), None, "{drive}");
        }
    }

    #[test]
    fn every_fixed_drive_has_a_capacity() {
        let drives = fixed_drives();
        assert!(!drives.is_empty(), "Windows のあるドライブ");
        for drive in drives {
            assert!(capacity(drive).unwrap().is_some(), "{drive}");
        }
    }

    #[test]
    fn real_values_are_within_their_totals() {
        let metrics = [
            Metric::Cpu,
            Metric::Gpu,
            Metric::Memory,
            Metric::Vram,
            Metric::Network,
            Metric::Disk('C'),
        ];
        let mut meter = Meter::start(&metrics);
        thread::sleep(Duration::from_millis(250));
        let readings = meter.read();
        assert!(readings.iter().map(|(metric, _)| *metric).eq(metrics));
        for (metric, reading) in readings {
            match reading {
                // GPU と回線のない PC では、値がない。
                None => assert!(
                    matches!(metric, Metric::Gpu | Metric::Vram | Metric::Network),
                    "{metric:?}"
                ),
                Some(Reading::Load { percent, .. }) => {
                    assert!((0. ..=100.).contains(&percent), "{metric:?}: {percent}");
                }
                Some(Reading::Amount { used, total }) => {
                    assert!(0 < used && used < total, "{metric:?}: {used} / {total}");
                }
                Some(Reading::Traffic { share, .. }) => {
                    assert!((0. ..=1.).contains(&share), "{share}");
                }
            }
        }
    }
}
