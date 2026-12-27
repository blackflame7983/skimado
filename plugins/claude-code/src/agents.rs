//! `claude agents --json` の答え。

use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::Deserialize;
use skimado_plugin::{Agent, AgentState, Host, command};

/// 知らない項目は飛ばす。
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    pid: Option<u32>,
    session_id: Option<String>,
    name: Option<String>,
    cwd: Option<String>,
    /// 画面のある会話の状態。
    status: Option<String>,
    /// 画面のない会話の状態。
    state: Option<String>,
}

/// 状態の変わった時刻は、答えにない。前の答えと比べて、自分で覚える。
#[derive(Default)]
pub struct Agents(HashMap<String, (AgentState, Option<u64>)>);

impl Agents {
    pub fn parse(&mut self, text: &str) -> io::Result<Vec<Agent>> {
        self.parse_at(text, millis(SystemTime::now()), last_change)
    }

    /// `last_change` は、初めて見た会話の状態が変わった時刻の、手がかり。
    fn parse_at(
        &mut self,
        text: &str,
        now: Option<u64>,
        last_change: impl Fn(u32) -> Option<u64>,
    ) -> io::Result<Vec<Agent>> {
        let entries: Vec<Entry> = serde_json::from_str(text)?;
        let mut seen = HashMap::new();
        let mut agents = Vec::new();
        for entry in entries {
            let (Some(state), Some(id)) = (entry.state(), entry.session_id) else {
                continue;
            };
            let since = match self.0.get(&id) {
                Some(&(last, since)) if last == state => since,
                Some(_) => now,
                None => entry.pid.and_then(&last_change),
            };
            seen.insert(id.clone(), (state, since));
            let folder = entry
                .cwd
                .as_deref()
                .map(Path::new)
                .and_then(Path::file_name);
            let place = folder.map(|name| name.to_string_lossy().into_owned());
            let place = place.unwrap_or_default();
            let title = entry.name.filter(|name| !name.trim().is_empty());
            agents.push(Agent {
                id,
                product: "claude".into(),
                title: title.unwrap_or_else(|| place.clone()),
                place,
                state,
                since,
                said: String::new(),
                host: entry.pid.map(Host::Process),
                opens: None,
            });
        }
        self.0 = seen;
        Ok(agents)
    }
}

impl Entry {
    fn state(&self) -> Option<AgentState> {
        let state = self.state.as_deref().or(self.status.as_deref())?;
        Some(match state {
            "working" | "busy" => AgentState::Working,
            "blocked" | "waiting" => AgentState::Waiting,
            "done" | "failed" | "stopped" | "idle" => AgentState::Done,
            // 知らない状態は、出しようがない。
            _ => return None,
        })
    }
}

/// Claude Code が、動いている会話ごとのファイルを置くフォルダー。
pub fn sessions() -> Option<PathBuf> {
    command::under("USERPROFILE", r".claude\sessions")
}

/// `pid` の会話のファイルが、最後に変わった時刻。中身は読まない。
fn last_change(pid: u32) -> Option<u64> {
    let file = sessions()?.join(format!("{pid}.json"));
    millis(fs::metadata(file).ok()?.modified().ok()?)
}

fn millis(time: SystemTime) -> Option<u64> {
    let since = time.duration_since(UNIX_EPOCH).ok()?;
    since.as_millis().try_into().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(status: &str) -> String {
        format!(
            r#"[{{"pid":7,"cwd":"C:\\work\\docs","kind":"interactive","startedAt":1,
                "sessionId":"s","name":"題名","status":"{status}"}}]"#
        )
    }

    #[test]
    fn time_starts_when_the_state_changes() {
        let mut agents = Agents::default();
        let mut since = |status, now| {
            let found = agents.parse_at(&answer(status), Some(now), |pid| Some(pid.into()));
            found.unwrap()[0].since
        };
        assert_eq!(since("busy", 100), Some(7), "見る前に変わっていた");
        assert_eq!(since("busy", 200), Some(7));
        assert_eq!(since("waiting", 300), Some(300));
        assert_eq!(since("waiting", 400), Some(300));
        assert_eq!(since("idle", 500), Some(500));
    }

    #[test]
    fn states_of_both_kinds_are_understood() {
        use AgentState::{Done, Waiting, Working};
        let text = r#"[
            {"sessionId":"1","cwd":"C:\\a","status":"busy"},
            {"sessionId":"2","cwd":"C:\\a","status":"waiting","waitingFor":"permission prompt"},
            {"sessionId":"3","cwd":"C:\\a","status":"idle"},
            {"sessionId":"4","cwd":"C:\\a","kind":"background","status":"idle","state":"blocked"},
            {"sessionId":"5","cwd":"C:\\a","kind":"background","state":"failed"},
            {"sessionId":"6","cwd":"C:\\a","status":"new-state"},
            {"cwd":"C:\\a","status":"busy"}]"#;
        let found = Agents::default().parse_at(text, None, |_| None).unwrap();
        let states: Vec<_> = found.iter().map(|agent| agent.state).collect();
        assert_eq!(states, [Working, Waiting, Done, Waiting, Done]);
    }

    #[test]
    fn folder_stands_in_for_a_missing_name() {
        let mut agents = Agents::default();
        let named = agents.parse_at(&answer("busy"), None, |_| None).unwrap();
        assert_eq!((&*named[0].title, &*named[0].place), ("題名", "docs"));
        let text = answer("busy").replace("題名", " ");
        let unnamed = agents.parse_at(&text, None, |_| None).unwrap();
        assert_eq!(unnamed[0].title, "docs");
        assert!(unnamed[0].host == Some(Host::Process(7)));
    }
}
