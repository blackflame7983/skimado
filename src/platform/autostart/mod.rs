//! Windows の起動時に Skimado を始めるかどうか。状態は Windows だけが持つ。

mod run_key;
mod startup_task;

use std::{error::Error, fmt};

use super::package;

/// 自動起動のときに付く引数。パッケージの中では付かない。
pub const FLAG: &str = "--autostart";

/// 切り替えられなかった理由。
#[derive(Debug)]
pub enum Refused {
    /// 利用者が、Windows の設定かタスクマネージャーでオフにした。アプリからは戻せない。
    ByUser,
    /// 組織の決まり。
    ByPolicy,
    Failed(windows::core::Error),
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ByUser => f.write_str(
                "Windows の設定で、オフにされています。「アプリ」の「スタートアップ」から、オンに\
                 してください",
            ),
            Self::ByPolicy => f.write_str("この PC を管理している組織が決めています"),
            Self::Failed(error) => error.fmt(f),
        }
    }
}

impl Error for Refused {}

impl From<windows::core::Error> for Refused {
    fn from(error: windows::core::Error) -> Self {
        Self::Failed(error)
    }
}

/// このプロセスを、Windows が自動で始めたか。`flagged` は、引数に `FLAG` があったか。
pub fn started_this(flagged: bool) -> bool {
    flagged || (package::family().is_some() && startup_task::started_this())
}

/// 今の実行ファイルが始まるか。別の場所の Skimado が登録されていても `false`。
pub fn is_enabled() -> bool {
    match package::family() {
        Some(_) => startup_task::is_enabled(),
        None => run_key::is_enabled(),
    }
}

pub fn set(enabled: bool) -> Result<(), Refused> {
    match package::family() {
        Some(_) => startup_task::set(enabled),
        None => Ok(run_key::set(enabled)?),
    }
}
