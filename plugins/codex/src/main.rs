//! Codex の会話の状態と使用量を渡す、Skimado の追加機能。
//!
//! 公式のコマンド `codex app-server` に、読むことだけを頼む。会話の中身も、サインインの情報も
//! 頼まない。
//!
//! 引数に `agents` があれば状態を、`usage` があれば使用量を渡す。`check` なら、使えるかを確かめて終わる。

#![cfg_attr(not(test), windows_subsystem = "windows")]

mod server;
mod threads;
mod usage;

use std::{
    env,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    process::{self, ExitCode},
    thread,
    time::{Duration, Instant},
};

use skimado_plugin::{Latest, Message, command};

use crate::{
    server::{Link, Server},
    threads::Reader,
};

/// 状態を読む間隔。つないだままなので、1回に 0.02 秒ほどで済む。
const INTERVAL: Duration = Duration::from_secs(5);
/// 使用量を読む間隔。`codex` が OpenAI に問い合わせる。
const USAGE: Duration = Duration::from_secs(120);

fn main() -> ExitCode {
    let wanted: Vec<_> = env::args().skip(1).collect();
    let wants = |name: &str| wanted.iter().any(|wanted| wanted == name);
    let Some(codex) = command::find("codex", None::<PathBuf>) else {
        // 失敗するのは、ドックがもう読んでいないときだけ。
        let _ = Message::Problem("Codex のコマンドが見つかりません".into()).send();
        return ExitCode::FAILURE;
    };
    let link = Link::default();
    if wants("check") {
        let read = |server: &mut Server| Reader::default().read(server);
        if ask(&mut None, &codex, &link, read).is_ok() {
            return ExitCode::SUCCESS;
        }
        let problem = "Codex から読めません。新しい版にすると、使えることがあります";
        let _ = Message::Problem(problem.into()).send();
        return ExitCode::FAILURE;
    }
    thread::spawn({
        let link = link.clone();
        move || {
            // 会話はリンクで開くので、頼まれない。
            skimado_plugin::listen(|_| {});
            link.end();
            process::exit(0);
        }
    });
    // 戻るのは、ドックがもう読んでいないとき。
    let _ = run(&codex, &link, wants("agents"), wants("usage"));
    ExitCode::FAILURE
}

fn run(codex: &Path, link: &Link, wants_agents: bool, wants_usage: bool) -> io::Result<()> {
    let mut server = None;
    let mut threads = Reader::default();
    let (mut agents, mut limits) = (Latest::default(), Latest::default());
    let mut usage_at = Instant::now();
    loop {
        if wants_agents {
            let found = ask(&mut server, codex, link, |server| threads.read(server));
            agents.send(found, Message::Agents, "Codex の状態")?;
        }
        if wants_usage && Instant::now() >= usage_at {
            let found = ask(&mut server, codex, link, usage::read);
            limits.send(found, Message::Usage, "Codex の使用量")?;
            usage_at = Instant::now() + limits.rest(USAGE);
        }
        thread::sleep(agents.rest(INTERVAL));
    }
}

/// つながっていなければ、つないでから頼む。
fn ask<T>(
    held: &mut Option<Server>,
    codex: &Path,
    link: &Link,
    read: impl FnOnce(&mut Server) -> io::Result<T>,
) -> io::Result<T> {
    let server = match held {
        Some(server) => server,
        None => held.insert(Server::start(codex, link.clone())?),
    };
    let found = read(server);
    // 断られただけなら、まだ話せる。
    if found
        .as_ref()
        .is_err_and(|error| error.kind() != ErrorKind::Other)
    {
        *held = None;
    }
    found
}
