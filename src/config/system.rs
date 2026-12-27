//! `system` の設定。

use std::env;

use toml::Spanned;

use super::{ConfigError, parse::Source};

/// `system` に出せる項目。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Metric {
    Cpu,
    Gpu,
    Memory,
    Vram,
    /// 受信と送信の速さ。
    Network,
    /// ドライブの容量。ドライブは、A から Z まで。
    Disk(char),
}

impl Metric {
    /// 設定ファイルに書く名前。
    pub fn name(self) -> String {
        match self {
            Self::Cpu => "cpu".into(),
            Self::Gpu => "gpu".into(),
            Self::Memory => "memory".into(),
            Self::Vram => "vram".into(),
            Self::Network => "network".into(),
            Self::Disk(drive) if drive == windows_drive() => "disk".into(),
            Self::Disk(drive) => format!("disk:{drive}"),
        }
    }
}

/// `show` を省いたときに出すもの。
const DEFAULT: [Metric; 4] = [Metric::Cpu, Metric::Gpu, Metric::Memory, Metric::Vram];

const NAMES: &str = "cpu、gpu、memory、vram、network、disk";

/// `show` を読む。空でなく、重複もない。
pub fn metrics(
    source: Source,
    show: Option<Spanned<Vec<Spanned<String>>>>,
) -> Result<Vec<Metric>, ConfigError> {
    let Some(show) = show else {
        return Ok(DEFAULT.to_vec());
    };
    if show.get_ref().is_empty() {
        return Err(source.error(
            show.span(),
            format!("show が空です。{NAMES} から1つ以上書いてください"),
        ));
    }
    let mut metrics = Vec::new();
    for name in show.into_inner() {
        let error = |message: String| source.error(name.span(), message);
        let name = name.get_ref();
        let metric = metric(name).ok_or_else(|| {
            error(format!(
                "show に「{name}」は書けません。{NAMES} から選んでください。\
                 ほかのドライブは disk:D のように書きます"
            ))
        })?;
        if metrics.contains(&metric) {
            return Err(error(format!("show の「{name}」が重複しています")));
        }
        metrics.push(metric);
    }
    Ok(metrics)
}

fn metric(name: &str) -> Option<Metric> {
    Some(match name {
        "cpu" => Metric::Cpu,
        "gpu" => Metric::Gpu,
        "memory" => Metric::Memory,
        "vram" => Metric::Vram,
        "network" => Metric::Network,
        "disk" => Metric::Disk(windows_drive()),
        _ => {
            let mut drive = name.strip_prefix("disk:")?.chars();
            let letter = drive.next().filter(char::is_ascii_alphabetic)?;
            if drive.next().is_some() {
                return None;
            }
            Metric::Disk(letter.to_ascii_uppercase())
        }
    })
}

/// Windows のあるドライブ。
fn windows_drive() -> char {
    let drive = env::var("SystemDrive").unwrap_or_default();
    let letter = drive.chars().next().filter(char::is_ascii_alphabetic);
    letter.map_or('C', |letter| letter.to_ascii_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn written_name_is_read_as_the_same_metric() {
        use Metric::{Cpu, Disk, Gpu, Memory, Network, Vram};
        let drives = ('A'..='Z').map(Disk);
        for written in [Cpu, Gpu, Memory, Vram, Network].into_iter().chain(drives) {
            assert_eq!(metric(&written.name()), Some(written), "{}", written.name());
        }
    }
}
