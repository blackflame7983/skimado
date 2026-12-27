//! この PC で動いている Claude Code の状態を渡す、Skimado の追加機能。
//!
//! 公式のコマンド `claude agents --json` を、読むためだけに動かす。会話の記録も、サインインの情報も
//! 読まない。
//!
//! 引数が `check` なら、使えるかを確かめて終わる。

#![cfg_attr(not(test), windows_subsystem = "windows")]

mod agents;

use std::{
    env, io,
    path::{Path, PathBuf},
    process::{self, Command, ExitCode},
    sync::mpsc::{self, Receiver, RecvTimeoutError},
    thread,
    time::Duration,
};

use notify::{RecommendedWatcher, RecursiveMode, Watcher as _};
use skimado_plugin::{Latest, Message, command};

use crate::agents::Agents;

/// 変化に気付けなくても、この間隔で読む。
const INTERVAL: Duration = Duration::from_secs(30);
/// 続けて読むときの、最短の間隔。1回に CPU を 0.15 秒ほど使う。
const REST: Duration = Duration::from_secs(2);

fn main() -> ExitCode {
    let Some(claude) = find() else {
        // 失敗するのは、ドックがもう読んでいないときだけ。
        let _ = Message::Problem("Claude Code が見つかりません".into()).send();
        return ExitCode::FAILURE;
    };
    if env::args().nth(1).as_deref() == Some("check") {
        let found = read(&claude).and_then(|text| Agents::default().parse(&text));
        if found.is_ok() {
            return ExitCode::SUCCESS;
        }
        let problem = "Claude Code の状態を読めません。新しい版にすると、使えることがあります";
        let _ = Message::Problem(problem.into()).send();
        return ExitCode::FAILURE;
    }
    thread::spawn(|| {
        // 開く手段はないので、頼まれない。
        skimado_plugin::listen(|_| {});
        process::exit(0);
    });
    match run(&claude) {
        Ok(()) => ExitCode::SUCCESS,
        // ドックがもう読んでいない。
        Err(_) => ExitCode::FAILURE,
    }
}

fn find() -> Option<PathBuf> {
    let installed = command::under("USERPROFILE", r".local\bin\claude.exe");
    command::find("claude", installed)
}

fn run(claude: &Path) -> io::Result<()> {
    let (_watcher, changed) = watch();
    let mut agents = Agents::default();
    let mut latest = Latest::default();
    loop {
        let found = read(claude).and_then(|text| agents.parse(&text));
        latest.send(found, Message::Agents, "Claude Code の状態")?;
        thread::sleep(REST);
        let rest = latest.rest(INTERVAL).saturating_sub(REST);
        match changed.recv_timeout(rest) {
            // まとめて届いた分は、1回で読む。
            Ok(()) => while changed.try_recv().is_ok() {},
            Err(RecvTimeoutError::Timeout) => {}
            // 見張れなかった。
            Err(RecvTimeoutError::Disconnected) => thread::sleep(rest),
        }
    }
}

fn read(claude: &Path) -> io::Result<String> {
    let mut command = Command::new(claude);
    command.args(["agents", "--json"]);
    command::read(command)
}

/// Claude Code が、状態を変えるたびに書くフォルダーを見張る。
///
/// 公開された決まりではないので、読み直すきっかけにだけ使い、中身は読まない。
fn watch() -> (Option<RecommendedWatcher>, Receiver<()>) {
    let (sender, received) = mpsc::channel();
    let watcher = agents::sessions().and_then(|folder| {
        let mut watcher = notify::recommended_watcher(move |event: notify::Result<_>| {
            if event.is_ok() {
                // 失敗するのは、終わるときだけ。
                let _ = sender.send(());
            }
        })
        .ok()?;
        watcher.watch(&folder, RecursiveMode::NonRecursive).ok()?;
        Some(watcher)
    });
    (watcher, received)
}
