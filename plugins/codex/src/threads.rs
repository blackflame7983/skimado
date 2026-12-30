//! 最近動いた会話と、その状態。

use std::{
    collections::HashMap,
    io::{self, ErrorKind},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::Deserialize;
use serde_json::json;
use skimado_plugin::{Agent, AgentState, Host};

use crate::server::Ask;

/// 終わりの時刻のないやり取りが、これだけの間変わらなければ、途中で落ちたとみなす。
const STUCK: u64 = 30 * 60;
/// 変わってからこれだけたった会話は、もう一度変わるまで、読み直さない。
///
/// 時刻は秒までなので、読んだのと同じ秒の中で変わることがある。
const SETTLED: u64 = 60;
/// これより前に終わった会話は、ドックも出さない。
const DAY: u64 = 24 * 60 * 60;
/// 題名がなければ、最初の頼みを題名にする。長い頼みは、ここで切る。
const TITLE: usize = 120;

#[derive(Deserialize)]
struct Threads {
    data: Vec<Thread>,
}

/// 知らない項目は飛ばす。
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Thread {
    id: String,
    name: Option<String>,
    /// 最初の頼み。
    #[serde(default)]
    preview: String,
    /// 1970 年からの秒。ほかの時刻も同じ。
    updated_at: u64,
    cwd: String,
    /// 会話を始めたアプリ。
    originator: Option<String>,
}

#[derive(Deserialize)]
struct Turns {
    data: Vec<Turn>,
}

/// 1回のやり取り。
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Turn {
    status: String,
    started_at: Option<u64>,
    completed_at: Option<u64>,
}

/// 前に読んだ、会話の更新の時刻と、最後のやり取り。
#[derive(Default)]
pub struct Reader(HashMap<String, (u64, Option<Turn>)>);

impl Reader {
    pub fn read(&mut self, server: &mut impl Ask) -> io::Result<Vec<Agent>> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        self.read_at(server, now.unwrap_or_default().as_secs())
    }

    fn read_at(&mut self, server: &mut impl Ask, now: u64) -> io::Result<Vec<Agent>> {
        // 一覧の `status` は、このサーバーで開いた会話のことしか言わない。`modelProviders` を
        // 省くと、今の設定のものだけになる。
        let recent = json!({
            "limit": 50, "sortKey": "updated_at", "modelProviders": [], "useStateDbOnly": true,
        });
        let threads: Threads = server.ask("thread/list", recent)?;
        let mut seen = HashMap::new();
        let mut agents = Vec::new();
        let mut refused = None;
        for thread in threads.data {
            let age = now.saturating_sub(thread.updated_at);
            if age > DAY {
                continue;
            }
            let held = self.0.remove(&thread.id);
            let held = held.filter(|(at, _)| *at == thread.updated_at && age > SETTLED);
            let turn = match held {
                Some((_, turn)) => Ok(turn),
                None => last_turn(server, &thread.id),
            };
            let turn = match turn {
                Ok(turn) => turn,
                // 消された会話や、書きかけの会話。
                Err(error) if error.kind() == ErrorKind::Other => {
                    refused = Some(error);
                    continue;
                }
                Err(error) => return Err(error),
            };
            let state = turn.as_ref().map(|turn| turn.state(thread.updated_at, now));
            seen.insert(thread.id.clone(), (thread.updated_at, turn));
            agents.extend(state.map(|(state, since)| thread.agent(state, since)));
        }
        self.0 = seen;
        match refused {
            // 1つも読めないなら、この頼みを知らない、古い版。
            Some(error) if agents.is_empty() => Err(error),
            _ => Ok(agents),
        }
    }
}

/// 最後のやり取り。まだなければ `None`。中身は、頼まない。
fn last_turn(server: &mut impl Ask, thread: &str) -> io::Result<Option<Turn>> {
    let last = json!({"threadId": thread, "limit": 1, "itemsView": "notLoaded"});
    let turns: Turns = server.ask("thread/turns/list", last)?;
    Ok(turns.data.into_iter().next())
}

impl Turn {
    /// 状態と、その状態になった時刻。`updated_at` は、会話が最後に変わった時刻。
    ///
    /// ほかのプロセスで動いている最中は、`interrupted` で、終わりの時刻がない。許可を待っているかは、
    /// 答えに出ないので、作業中になる。
    fn state(&self, updated_at: u64, now: u64) -> (AgentState, u64) {
        let has_ended = self.completed_at.is_some()
            || matches!(self.status.as_str(), "completed" | "failed")
            || now.saturating_sub(updated_at) > STUCK;
        match has_ended {
            true => (AgentState::Done, self.completed_at.unwrap_or(updated_at)),
            false => (AgentState::Working, self.started_at.unwrap_or(updated_at)),
        }
    }
}

impl Thread {
    fn agent(self, state: AgentState, since: u64) -> Agent {
        let filled = |text: &str| {
            let line = text.lines().map(str::trim).find(|line| !line.is_empty())?;
            Some(line.chars().take(TITLE).collect::<String>())
        };
        let folder = Path::new(&self.cwd).file_name();
        let place = folder.map(|name| name.to_string_lossy().into_owned());
        let place = place.unwrap_or_default();
        let title = self.name.as_deref().and_then(filled);
        let title = title.or_else(|| filled(&self.preview));
        let host = self.originator.as_deref().and_then(host);
        // 端末や VS Code の会話は、そこにしかないので開けない。
        let is_app = matches!(&host, Some(Host::Named(name)) if name == APP);
        let opens = is_app.then(|| format!("codex://threads/{}", self.id));
        Agent {
            product: "codex".into(),
            title: title.unwrap_or_else(|| place.clone()),
            place,
            state,
            since: Some(since * 1000),
            said: String::new(),
            host,
            opens,
            id: self.id,
        }
    }
}

const APP: &str = "Codex";

/// 会話を始めたアプリの名前。知らないものなら `None`。
fn host(originator: &str) -> Option<Host> {
    let originator = originator.to_lowercase();
    let name = match originator.as_str() {
        "codex desktop" => APP,
        name if name.contains("orca") => "Orca",
        name if name.contains("t3") => "T3 Code",
        name if name.contains("vscode") => "VS Code",
        name if name.starts_with("codex_cli") || name.starts_with("codex-tui") => {
            return Some(Host::Terminal);
        }
        _ => return None,
    };
    Some(Host::Named(name.into()))
}

#[cfg(test)]
mod tests {
    use serde::de::DeserializeOwned;
    use serde_json::Value;

    use super::*;

    /// 決めておいた答えを返す。`turns` のない会話は、断る。
    #[derive(Default)]
    struct Fake {
        threads: Vec<(&'static str, u64)>,
        turns: HashMap<&'static str, &'static str>,
        asked: Vec<String>,
    }

    impl Ask for Fake {
        fn ask<T: DeserializeOwned>(&mut self, method: &str, params: Value) -> io::Result<T> {
            let answer = if method == "thread/list" {
                let thread = |(id, at): &(&str, u64)| json!({"id": id, "updatedAt": at, "cwd": id});
                json!({"data": self.threads.iter().map(thread).collect::<Vec<_>>()})
            } else {
                let id = params["threadId"].as_str().unwrap();
                self.asked.push(id.into());
                let refused = || io::Error::other("断る");
                let turn = self.turns.get(id).ok_or_else(refused)?;
                json!({"data": [serde_json::from_str::<Value>(turn)?]})
            };
            Ok(serde_json::from_value(answer)?)
        }
    }

    const RUNNING: &str = r#"{"status":"interrupted","startedAt":1,"completedAt":null}"#;
    const ENDED: &str = r#"{"status":"completed","startedAt":1,"completedAt":2}"#;

    #[test]
    fn thread_is_read_again_only_around_its_changes() {
        let now = DAY + 500;
        let mut fake = Fake {
            threads: vec![("a", now), ("古い", 1)],
            turns: HashMap::from([("a", RUNNING)]),
            ..Fake::default()
        };
        let mut reader = Reader::default();
        let mut read = |fake: &mut Fake, now| {
            fake.asked.clear();
            let agents = reader.read_at(fake, now).unwrap();
            let states: Vec<_> = agents.iter().map(|agent| agent.state).collect();
            (states, fake.asked.len())
        };
        assert_eq!(read(&mut fake, now), (vec![AgentState::Working], 1));
        // 読んだのと同じ秒の中で、終わった。
        fake.turns.insert("a", ENDED);
        assert_eq!(read(&mut fake, now + 5), (vec![AgentState::Done], 1));
        let later = now + SETTLED + 1;
        assert_eq!(read(&mut fake, later), (vec![AgentState::Done], 0));
        fake.threads[0].1 = later;
        assert_eq!(read(&mut fake, later).1, 1);
    }

    #[test]
    fn version_that_refuses_every_thread_is_an_error() {
        let mut fake = Fake {
            threads: vec![("a", 1000), ("b", 1000)],
            ..Fake::default()
        };
        let read = |fake: &mut Fake| {
            let agents = Reader::default().read_at(fake, 1000);
            let count = agents.map(|agents| agents.len());
            count.map_err(|error| error.kind())
        };
        assert_eq!(read(&mut fake), Err(ErrorKind::Other));
        fake.turns.insert("b", ENDED);
        assert_eq!(read(&mut fake), Ok(1));
        fake.threads.clear();
        assert_eq!(read(&mut fake), Ok(0));
    }

    fn thread(rest: &str) -> Thread {
        let text = format!(r#"{{"id":"t1","updatedAt":50,"cwd":"C:\\work\\docs"{rest}}}"#);
        serde_json::from_str(&text).unwrap()
    }

    #[test]
    fn turn_without_an_end_is_still_working() {
        let state = |text: &str, updated_at: u64| {
            let turn: Turn = serde_json::from_str(text).unwrap();
            turn.state(updated_at, 10_000)
        };
        let ended = r#"{"status":"completed","startedAt":10,"completedAt":20,"items":[]}"#;
        assert_eq!(state(ended, 20), (AgentState::Done, 20));
        // ほかのプロセスで動いている最中の答え。
        let running = r#"{"status":"interrupted","startedAt":9000,"completedAt":null}"#;
        assert_eq!(state(running, 9990), (AgentState::Working, 9000));
        let died = 9999 - STUCK;
        assert_eq!(state(running, died), (AgentState::Done, died));
        // 始まりの記録がないやり取り。
        let ended = r#"{"status":"completed","startedAt":null,"completedAt":null}"#;
        assert_eq!(state(ended, 9990), (AgentState::Done, 9990));
    }

    #[test]
    fn title_falls_back_to_the_first_request_and_the_folder() {
        let title = |rest: &str| thread(rest).agent(AgentState::Done, 1).title;
        assert_eq!(title(r#","name":"題名","preview":"頼み""#), "題名");
        let long = "あ".repeat(500);
        let first = format!(r#","name":" ","preview":"\n 頼み\n{long}""#);
        assert_eq!(title(&first), "頼み");
        assert_eq!(
            title(&format!(r#","preview":"{long}""#)).chars().count(),
            TITLE
        );
        assert_eq!(title(""), "docs");
    }

    #[test]
    fn only_threads_of_the_codex_app_can_be_opened() {
        let agent = |originator: &str| {
            let thread = thread(&format!(r#","originator":"{originator}""#));
            thread.agent(AgentState::Working, 50)
        };
        let app = agent("Codex Desktop");
        assert_eq!(app.opens.as_deref(), Some("codex://threads/t1"));
        assert_eq!(app.since, Some(50_000));
        let named = |name: &str| Some(Host::Named(name.into()));
        for (originator, expected) in [
            ("orca_desktop", named("Orca")),
            ("codex_vscode", named("VS Code")),
            ("codex_cli_rs", Some(Host::Terminal)),
            ("other", None),
        ] {
            let agent = agent(originator);
            assert!(agent.opens.is_none());
            assert!(agent.host == expected, "{originator}");
        }
    }
}
