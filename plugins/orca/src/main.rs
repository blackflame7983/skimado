//! Orca の中で動いている AI エージェントの状態と、各製品の使用量を渡す、Skimado の追加機能。
//!
//! Orca の公式のコマンドを、読むためだけに動かす。サインインの情報には触れない。
//!
//! 引数に `agents` があれば状態を、`usage` があれば使用量を渡す。`check` なら、使えるかを確かめて終わる。

#![cfg_attr(not(test), windows_subsystem = "windows")]

mod agents;
mod usage;

use std::{
    collections::HashMap,
    env, io,
    path::{Path, PathBuf},
    process::{self, Command, ExitCode},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread,
    time::Duration,
};

use crate::agents::Place;
use skimado_plugin::{Agent, AgentState, Latest, Message, Request, command};

/// 誰かが作業している間に、状態を読む間隔。1回に CPU を 0.4 秒ほど使う。
const BUSY: Duration = Duration::from_secs(10);
/// 誰も作業していない間に、状態を読む間隔。
const QUIET: Duration = Duration::from_secs(30);
/// 使用量を読む間隔。1回に CPU を 0.7 秒ほど使う。
const USAGE: Duration = Duration::from_secs(120);

fn main() -> ExitCode {
    let wanted: Vec<_> = env::args().skip(1).collect();
    let wants = |name: &str| wanted.iter().any(|wanted| wanted == name);
    let Some(orca) = find() else {
        // 失敗するのは、ドックがもう読んでいないときだけ。
        let _ = Message::Problem("Orca が見つかりません".into()).send();
        return ExitCode::FAILURE;
    };
    if wants("check") {
        if read_agents(&orca, None).is_ok() {
            return ExitCode::SUCCESS;
        }
        let problem = "Orca から読めません。Orca が動いているかを確かめてください";
        let _ = Message::Problem(problem.into()).send();
        return ExitCode::FAILURE;
    }
    // 最後に読んだエージェントの、いる所。鍵は `Agent::id`。
    let places = Arc::new(Mutex::new(HashMap::new()));
    thread::spawn({
        let (orca, places) = (orca.clone(), places.clone());
        move || {
            skimado_plugin::listen(|Request::Open(id)| {
                // ドックは、前に届いた一覧を先に出す。まだ一度も読んでいなければ、ここで読む。
                let known = lock(&places).get(&id).cloned();
                if let Some(place) = known.or_else(|| find_place(&orca, &id)) {
                    open(&orca, &place);
                }
            });
            process::exit(0);
        }
    });
    // 使用量は 10 秒かかることがある。状態を待たせないように、別に読む。
    let usage = wants("usage").then(|| {
        let orca = orca.clone();
        thread::spawn(move || follow_usage(&orca))
    });
    if wants("agents") {
        // 戻るのは、ドックがもう読んでいないとき。
        let _ = follow_agents(&orca, &places);
    } else if let Some(usage) = usage {
        let _ = usage.join();
    }
    ExitCode::FAILURE
}

/// Orca のコマンド。
fn find() -> Option<PathBuf> {
    let installed = command::under("LOCALAPPDATA", r"Programs\orca\resources\bin\orca.exe");
    command::find("orca", installed)
}

/// コマンドと一緒に入っている、Orca の本体。
fn app(orca: &Path) -> Option<PathBuf> {
    let beside = orca.ancestors().nth(3).map(|root| root.join("Orca.exe"));
    let installed = command::under("LOCALAPPDATA", r"Programs\orca\Orca.exe");
    beside
        .into_iter()
        .chain(installed)
        .find(|app| app.is_file())
}

type Places = Mutex<HashMap<String, Place>>;

fn lock(places: &Places) -> MutexGuard<'_, HashMap<String, Place>> {
    places.lock().unwrap_or_else(PoisonError::into_inner)
}

fn follow_agents(orca: &Path, places: &Places) -> io::Result<()> {
    let app = app(orca).map(|app| app.to_string_lossy().into_owned());
    let mut latest = Latest::default();
    loop {
        let found = read_agents(orca, app.as_deref()).map(|found| {
            let place = |(agent, place): &(Agent, Place)| (agent.id.clone(), place.clone());
            *lock(places) = found.iter().map(place).collect();
            found
                .into_iter()
                .map(|(agent, _)| agent)
                .collect::<Vec<_>>()
        });
        let is_busy = found.as_ref().is_ok_and(|agents| {
            let mut agents = agents.iter();
            agents.any(|agent| agent.state == AgentState::Working)
        });
        latest.send(found, Message::Agents, "Orca からエージェントの状態")?;
        thread::sleep(latest.rest(if is_busy { BUSY } else { QUIET }));
    }
}

fn follow_usage(orca: &Path) -> io::Result<()> {
    let mut latest = Latest::default();
    loop {
        let text = read(orca, &["account", "list", "--json"]);
        let found = text.and_then(|text| usage::parse(&text));
        latest.send(found, Message::Usage, "Orca から使用量")?;
        thread::sleep(latest.rest(USAGE));
    }
}

fn read_agents(orca: &Path, app: Option<&str>) -> io::Result<Vec<(Agent, Place)>> {
    let text = read(orca, &["worktree", "ps", "--since", "1d", "--json"])?;
    agents::parse(&text, app)
}

/// `Agent::id` が `id` のエージェントの、今いる所。
fn find_place(orca: &Path, id: &str) -> Option<Place> {
    let found = read_agents(orca, None).ok()?;
    let mut found = found.into_iter();
    Some(found.find(|(agent, _)| agent.id == id)?.1)
}

fn read(orca: &Path, args: &[&str]) -> io::Result<String> {
    let mut command = Command::new(orca);
    command.args(args);
    command::read(command)
}

/// 頼まれたエージェントのいる所を、Orca に開かせる。手前に出すのは、ドックが行う。
fn open(orca: &Path, place: &Place) {
    // どれも開けなくても、Orca は手前に出る。
    let _ = place.commands().iter().any(|words| {
        let words: Vec<_> = words.iter().map(String::as_str).collect();
        read(orca, &words).is_ok()
    });
}
