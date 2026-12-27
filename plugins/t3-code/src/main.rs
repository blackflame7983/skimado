//! T3 Code の会話の状態と、各製品の使用量を渡す、Skimado の追加機能。
//!
//! 状態は、この PC で動いている T3 Code に聞く。読み取りだけの鍵を公式のコマンドで発行し、
//! 終わるときに消す。
//!
//! 引数に `agents` があれば状態を、`usage` があれば使用量を渡す。`check` なら、使えるかを確かめて終わる。

#![cfg_attr(not(test), windows_subsystem = "windows")]

mod server;
mod threads;
mod usage;

use std::{
    env, io,
    path::{Path, PathBuf},
    process::{self, ExitCode},
    thread,
    time::Duration,
};

use chrono::Utc;
use skimado_plugin::{Agent, Latest, Message, command};

use crate::server::{Key, Server};

/// 状態を読む間隔。1回に 0.03 秒ほどで済む。
const INTERVAL: Duration = Duration::from_secs(5);
/// 使用量を読む間隔。T3 Code が前に取ったものを、そのまま返す。
const USAGE: Duration = Duration::from_secs(120);

fn main() -> ExitCode {
    let wanted: Vec<_> = env::args().skip(1).collect();
    let wants = |name: &str| wanted.iter().any(|wanted| wanted == name);
    let Some(t3) = find() else {
        // 失敗するのは、ドックがもう読んでいないときだけ。
        let _ = Message::Problem("T3 Code のコマンドが見つかりません".into()).send();
        return ExitCode::FAILURE;
    };
    let key = Key::default();
    let server = Server::new(t3.clone(), key.clone());
    if wants("check") {
        let problem = match server.snapshot() {
            Ok(Some(_)) => None,
            Ok(None) => Some("T3 Code が動いていません。動かすと、出るようになります"),
            Err(_) => Some("T3 Code から読めません。新しい版にすると、使えることがあります"),
        };
        key.revoke(&t3);
        let Some(problem) = problem else {
            return ExitCode::SUCCESS;
        };
        let _ = Message::Problem(problem.into()).send();
        return ExitCode::FAILURE;
    }
    thread::spawn({
        let t3 = t3.clone();
        move || {
            // 会話はリンクで開くので、頼まれない。
            skimado_plugin::listen(|_| {});
            key.revoke(&t3);
            process::exit(0);
        }
    });
    // 使用量のコマンドは1秒かかる。状態を待たせないように、別に読む。
    let usage = wants("usage").then(|| thread::spawn(move || follow_usage(&t3)));
    if wants("agents") {
        // 戻るのは、ドックがもう読んでいないとき。
        let _ = follow_agents(&server);
    } else if let Some(usage) = usage {
        let _ = usage.join();
    }
    ExitCode::FAILURE
}

fn find() -> Option<PathBuf> {
    command::find("t3", command::under("USERPROFILE", r".t3\bin\t3.cmd"))
}

fn follow_agents(server: &Server) -> io::Result<()> {
    let mut latest = Latest::default();
    loop {
        latest.send(read_agents(server), Message::Agents, "T3 Code の状態")?;
        thread::sleep(latest.rest(INTERVAL));
    }
}

/// T3 Code が動いていなければ、動いている会話もない。
fn read_agents(server: &Server) -> io::Result<Vec<Agent>> {
    let snapshot = server.snapshot()?;
    snapshot.map_or(Ok(Vec::new()), |snapshot| {
        threads::read(&snapshot, Utc::now())
    })
}

fn follow_usage(t3: &Path) -> io::Result<()> {
    let mut latest = Latest::default();
    loop {
        let found = server::run(t3, &["usage", "limits"]).and_then(|text| usage::parse(&text));
        latest.send(found, Message::Usage, "T3 Code から使用量")?;
        thread::sleep(latest.rest(USAGE));
    }
}
