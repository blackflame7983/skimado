//! 会話の一覧。
//!
//! 公開された決まりではないので、使う項目だけを読む。

use std::{collections::HashMap, io};

use chrono::{DateTime, Utc};
use serde::Deserialize;
use skimado_plugin::{Agent, AgentState, Host};

use crate::server::Snapshot;

#[derive(Deserialize)]
struct Shell {
    projects: Vec<Project>,
    threads: Vec<Thread>,
}

#[derive(Deserialize)]
struct Project {
    id: String,
    title: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Thread {
    id: String,
    project_id: String,
    title: String,
    /// 会話の相手。利用者が付けた名前のこともある。
    provider_instance_id: String,
    status: String,
    /// 答えていない質問か、許可の求め。
    pending_runtime_request: Option<Pending>,
    /// 計画を出して、進めてよいかを待っている。
    #[serde(default)]
    has_actionable_proposed_plan: bool,
    latest_run_started_at: Option<Time>,
    latest_run_completed_at: Option<Time>,
    updated_at: Time,
    #[serde(default)]
    lineage: Lineage,
    archived_at: Option<Time>,
    deleted_at: Option<Time>,
    /// 利用者が片付けた。
    settled_at: Option<Time>,
    snoozed_at: Option<Time>,
    snoozed_until: Option<Time>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pending {
    kind: String,
    created_at: Time,
    /// `false` なら、返事を待たずに作業を続けている。
    blocking: Option<bool>,
}

/// ほかの会話とのつながり。
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Lineage {
    parent_thread_id: Option<String>,
    relationship_to_parent: Option<String>,
    #[serde(default)]
    side_chat: bool,
    #[serde(default)]
    workflow_step: bool,
}

type Time = DateTime<Utc>;

pub fn read(snapshot: &Snapshot, now: Time) -> io::Result<Vec<Agent>> {
    let shell: Shell = serde_json::from_str(&snapshot.threads)?;
    let projects = shell.projects.into_iter();
    let projects: HashMap<_, _> = projects
        .map(|project| (project.id, project.title))
        .collect();
    let asked = asked_by_children(&shell.threads);
    let agents = shell.threads.iter().filter_map(|thread| {
        let (state, since) = thread.state(asked.get(&*thread.id).copied(), now)?;
        let place = projects.get(&thread.project_id).cloned();
        let link = [&snapshot.environment, &thread.id].map(|id| encoded(id));
        Some(Agent {
            id: thread.id.clone(),
            product: product(&thread.provider_instance_id).into(),
            title: thread.title.clone(),
            place: place.unwrap_or_default(),
            state,
            since: since.timestamp_millis().try_into().ok(),
            // 答えに項目はあるが、いつも空。
            said: String::new(),
            host: Some(Host::Named("T3 Code".into())),
            opens: Some(format!("t3code://threads/{}", link.join("/"))),
        })
    });
    Ok(agents.collect())
}

/// 一覧に出ない会話が人に求めていることを、一覧に出る親の ID と、求めた時刻にする。
fn asked_by_children(threads: &[Thread]) -> HashMap<&str, Time> {
    let by_id: HashMap<_, _> = threads.iter().map(|thread| (&*thread.id, thread)).collect();
    let parent = |thread: &Thread| {
        let parent = thread.lineage.parent_thread_id.as_deref()?;
        by_id.get(parent).copied()
    };
    let mut asked = HashMap::new();
    for child in threads.iter().filter(|thread| !thread.is_listed()) {
        let (Some(pending), Some(mut above)) = (child.asks_person(), parent(child)) else {
            continue;
        };
        // 下請けの質問には、動いている親が答える。
        let is_question = pending.kind == "user_input" && !child.lineage.side_chat;
        if is_question && above.is_running() {
            continue;
        }
        // 記録が壊れて、親子が輪になっていても抜ける。
        for _ in 0..threads.len() {
            if above.is_listed() {
                asked.insert(&*above.id, pending.created_at);
                break;
            }
            let Some(next) = parent(above) else {
                break;
            };
            above = next;
        }
    }
    asked
}

impl Thread {
    /// T3 Code の一覧に、1行で出る会話か。出ないものは、親の会話の中に出る。
    fn is_listed(&self) -> bool {
        let lineage = &self.lineage;
        let is_subagent = lineage.relationship_to_parent.as_deref() == Some("subagent");
        !is_subagent && !lineage.side_chat && !lineage.workflow_step
    }

    fn is_running(&self) -> bool {
        let running = ["preparing", "queued", "starting", "running", "waiting"];
        running.contains(&self.status.as_str())
    }

    /// 人の返答か許可がないと、進めないこと。
    fn asks_person(&self) -> Option<&Pending> {
        let pending = self.pending_runtime_request.as_ref();
        pending.filter(|pending| pending.blocking != Some(false) && pending.kind != "auth_refresh")
    }

    /// 後回しにしているか。期限の前でも、許可の求めか新しい質問が来れば、T3 Code は一覧に戻す。
    fn is_snoozed(&self, now: Time) -> bool {
        let is_new = |at: Time| self.snoozed_at.is_none_or(|snoozed_at| at > snoozed_at);
        let pending = self.pending_runtime_request.as_ref();
        let is_asked = pending
            .is_some_and(|pending| pending.kind != "user_input" || is_new(pending.created_at));
        let has_failed =
            self.status == "failed" && self.latest_run_completed_at.is_some_and(is_new);
        self.snoozed_until.is_some_and(|until| until > now) && !is_asked && !has_failed
    }

    /// 状態と、その状態になった時刻。一覧に出さない会話なら `None`。
    ///
    /// `asked_at` は、下請けが人に求めた時刻。
    fn state(&self, asked_at: Option<Time>, now: Time) -> Option<(AgentState, Time)> {
        let is_away = !self.is_listed()
            || self.archived_at.is_some()
            || self.deleted_at.is_some()
            || self.settled_at.is_some()
            || self.is_snoozed(now);
        if is_away {
            return None;
        }
        let own = self.asks_person().map(|pending| pending.created_at);
        if let Some(asked_at) = own.or(asked_at) {
            return Some((AgentState::Waiting, asked_at));
        }
        let completed = self.latest_run_completed_at.unwrap_or(self.updated_at);
        Some(match self.status.as_str() {
            _ if self.is_running() => {
                let started = self.latest_run_started_at.unwrap_or(self.updated_at);
                (AgentState::Working, started)
            }
            _ if self.has_actionable_proposed_plan => (AgentState::Waiting, completed),
            "completed" | "interrupted" | "failed" | "cancelled" | "rolled_back" => {
                (AgentState::Done, completed)
            }
            // `idle` は、まだ何も頼んでいない会話。
            _ => return None,
        })
    }
}

/// ドックの中での、製品の名前。
pub fn product(id: &str) -> &str {
    let known = ["claude", "codex", "antigravity", "grok", "cursor"];
    let found = known
        .into_iter()
        .find(|name| id.to_lowercase().starts_with(name));
    found.unwrap_or(id)
}

/// URL の区切りにならない形にした `id`。
fn encoded(id: &str) -> String {
    let letter = |byte: u8| match byte {
        b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
            char::from(byte).to_string()
        }
        _ => format!("%{byte:02X}"),
    };
    id.bytes().map(letter).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: &str = "2026-12-24T10:00:00Z";

    /// `parent` の会話と、`child` があれば、もう1つの会話の一覧。
    fn agents(parent: &str, child: Option<&str>) -> Vec<Agent> {
        let thread = |id: &str, changes: &str| {
            let mut thread = serde_json::json!({
                "id": id, "projectId": "p", "title": "題名", "providerInstanceId": "claudeAgent",
                "status": "completed", "pendingRuntimeRequest": null,
                "latestVisibleMessage": null, "latestRunStartedAt": "2026-12-24T09:00:00.000Z",
                "latestRunCompletedAt": "2026-12-24T09:30:00.000Z",
                "updatedAt": "2026-12-24T09:40:00.000Z", "archivedAt": null, "deletedAt": null,
                "settledAt": null,
                "lineage": {"parentThreadId": null, "relationshipToParent": null},
            });
            let changes: serde_json::Value = serde_json::from_str(changes).unwrap();
            for (key, value) in changes.as_object().unwrap() {
                thread[key] = value.clone();
            }
            thread
        };
        let mut threads = vec![thread("mcp:1", parent)];
        threads.extend(child.map(|changes| thread("child", changes)));
        let shell = serde_json::json!({
            "projects": [{"id": "p", "title": "shop", "scripts": []}], "threads": threads,
        });
        let snapshot = Snapshot {
            environment: "env 1".into(),
            threads: shell.to_string(),
        };
        read(&snapshot, NOW.parse().unwrap()).unwrap()
    }

    /// `agents` の1行目の、状態と時刻。2行以上なら失敗。
    fn state_with(parent: &str, child: Option<&str>) -> Option<(AgentState, String)> {
        let agents = agents(parent, child);
        assert!(agents.len() <= 1);
        let agent = agents.first()?;
        let since = DateTime::from_timestamp_millis(agent.since? as i64)?;
        Some((agent.state, since.format("%H:%M").to_string()))
    }

    fn state(changes: &str) -> Option<(AgentState, String)> {
        state_with(changes, None)
    }

    fn told(state: AgentState, at: &str) -> Option<(AgentState, String)> {
        Some((state, at.to_owned()))
    }

    #[test]
    fn thread_is_told_with_its_link() {
        let agent = &agents("{}", None)[0];
        assert_eq!(
            (&*agent.product, &*agent.title, &*agent.place),
            ("claude", "題名", "shop")
        );
        let link = "t3code://threads/env%201/mcp%3A1";
        assert_eq!(agent.opens.as_deref(), Some(link));
    }

    #[test]
    fn states_follow_the_latest_run_and_the_open_question() {
        use AgentState::{Done, Waiting, Working};
        assert_eq!(state("{}"), told(Done, "09:30"));
        assert_eq!(state(r#"{"status":"running"}"#), told(Working, "09:00"));
        let asked = |rest: &str| {
            let request = format!(r#"{{"createdAt":"2026-12-24T09:50:00Z",{rest}}}"#);
            state(&format!(
                r#"{{"status":"running","pendingRuntimeRequest":{request}}}"#
            ))
        };
        assert_eq!(asked(r#""kind":"user_input""#), told(Waiting, "09:50"));
        // 返事を待たずに続けている質問と、T3 Code が自分で済ませること。
        let aside = asked(r#""kind":"user_input","blocking":false"#);
        assert_eq!(aside, told(Working, "09:00"));
        assert_eq!(asked(r#""kind":"auth_refresh""#), told(Working, "09:00"));
        let plan = r#"{"hasActionableProposedPlan":true}"#;
        assert_eq!(state(plan), told(Waiting, "09:30"));
        assert_eq!(state(r#"{"status":"idle"}"#), None);
    }

    #[test]
    fn threads_put_away_are_left_out() {
        for changes in [
            r#"{"settledAt":"2026-12-24T09:45:00Z"}"#,
            r#"{"archivedAt":"2026-12-24T09:45:00Z"}"#,
            r#"{"deletedAt":"2026-12-24T09:45:00Z"}"#,
            r#"{"lineage":{"relationshipToParent":"subagent"}}"#,
            r#"{"lineage":{"relationshipToParent":"fork","sideChat":true}}"#,
            r#"{"lineage":{"workflowStep":true}}"#,
        ] {
            assert_eq!(state(changes), None, "{changes}");
        }
    }

    #[test]
    fn snoozed_thread_comes_back_when_it_asks() {
        let snoozed = |until: &str, kind: &str, asked: &str| {
            state(&format!(
                r#"{{"snoozedAt":"2026-12-24T09:40:00Z","snoozedUntil":"2026-12-24T{until}:00Z",
                "pendingRuntimeRequest":{{"kind":"{kind}","createdAt":"2026-12-24T{asked}:00Z"}}}}"#
            ))
        };
        let waiting = |at| told(AgentState::Waiting, at);
        assert_eq!(snoozed("10:30", "user_input", "09:30"), None);
        assert_eq!(snoozed("10:30", "user_input", "09:50"), waiting("09:50"));
        assert_eq!(snoozed("10:30", "command", "09:30"), waiting("09:30"));
        assert_eq!(snoozed("09:59", "user_input", "09:30"), waiting("09:30"));
        assert_eq!(state(r#"{"snoozedUntil":"2026-12-24T10:30:00Z"}"#), None);
    }

    #[test]
    fn request_of_a_subagent_is_shown_on_its_parent() {
        use AgentState::{Done, Waiting, Working};
        let shown = |parent: &str, kind: &str, lineage: &str| {
            let child = format!(
                r#"{{"status":"running","lineage":{{{lineage}}},
                "pendingRuntimeRequest":{{"kind":"{kind}","createdAt":"2026-12-24T09:50:00Z"}}}}"#
            );
            state_with(parent, Some(&child))
        };
        let subagent = r#""parentThreadId":"mcp:1","relationshipToParent":"subagent""#;
        let running = r#"{"status":"running"}"#;
        assert_eq!(shown(running, "command", subagent), told(Waiting, "09:50"));
        // 動いている親は、質問に自分で答える。
        let question = shown(running, "user_input", subagent);
        assert_eq!(question, told(Working, "09:00"));
        assert_eq!(shown("{}", "user_input", subagent), told(Waiting, "09:50"));
        let side = r#""parentThreadId":"mcp:1","sideChat":true"#;
        assert_eq!(shown(running, "user_input", side), told(Waiting, "09:50"));
        // 親が見つからないものと、自分が親になっているもの。
        for parent in ["none", "child"] {
            let lineage = subagent.replace("mcp:1", parent);
            assert_eq!(shown("{}", "command", &lineage), told(Done, "09:30"));
        }
    }

    #[test]
    fn instance_with_its_own_name_is_still_the_product() {
        for (id, expected) in [
            ("claudeAgent", "claude"),
            ("codex-work", "codex"),
            ("opencode", "opencode"),
        ] {
            assert_eq!(product(id), expected);
        }
    }
}
