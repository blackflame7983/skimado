//! `orca worktree ps --json` に載っている、開いているエージェント。

use std::io;

use serde::Deserialize;
use skimado_plugin::{Agent, AgentState, Host};

/// 知らない項目は飛ばす。Orca の版が変わっても、使う項目があれば読める。
#[derive(Deserialize)]
struct Answer {
    result: Workspaces,
}

#[derive(Deserialize)]
struct Workspaces {
    worktrees: Vec<Workspace>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Workspace {
    worktree_id: String,
    repo: Option<String>,
    display_name: Option<String>,
    /// Bot の作業場所なら、その名前。
    bot: Option<String>,
    #[serde(default)]
    bot_home: bool,
    #[serde(default)]
    agents: Vec<Entry>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    /// まだ一度も Orca に知らせていない、端末のエージェントには、ない。
    /// 2か所で開いているエージェントでは、同じものが2つ並ぶ。
    orca_session_id: Option<String>,
    /// 開いている所ごとに違う。
    pane_key: String,
    agent_type: Option<String>,
    conversation_name: Option<String>,
    display_name: Option<String>,
    state: Option<String>,
    state_started_at: Option<u64>,
    last_assistant_message: Option<String>,
}

/// エージェントのいる所。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    workspace: String,
    /// Bot のチャットなら、その名前と、チャットの ID。
    chat: Option<(String, String)>,
}

impl Place {
    /// ここを画面に出す、Orca のコマンド。初めのものから試す。
    pub fn commands(&self) -> Vec<Vec<String>> {
        let text = |words: &[&str]| words.iter().map(|word| (*word).to_owned()).collect();
        let selector = format!("id:{}", self.workspace);
        // チャットまで開けるのは、Bot のものだけ。ほかは、作業場所を開く。
        // Bot の家のようなフォルダーの作業場所は、Orca 1.4.319 では、まだ断られる。
        let chat = self.chat.as_ref().map(|(bot, chat)| {
            text(&[
                "bot", "chats", "open", chat, "--bot", bot, "--focus", "--json",
            ])
        });
        let workspace = text(&["worktree", "activate", "--worktree", &selector, "--json"]);
        chat.into_iter().chain([workspace]).collect()
    }
}

/// 読めた一覧。`app` は、Orca の本体。
pub fn parse(text: &str, app: Option<&str>) -> io::Result<Vec<(Agent, Place)>> {
    let answer: Answer = serde_json::from_str(text)?;
    let filled = |text: Option<String>| text.filter(|text| !text.trim().is_empty());
    let mut agents = Vec::new();
    for workspace in answer.result.worktrees {
        let place = filled(workspace.repo).or(filled(workspace.display_name));
        let place = place.unwrap_or_default();
        for entry in workspace.agents {
            let state = match entry.state.as_deref() {
                Some("blocked" | "waiting") => AgentState::Waiting,
                Some("working") => AgentState::Working,
                Some("done") => AgentState::Done,
                // 知らない状態は、出しようがない。
                _ => continue,
            };
            let chat = entry.orca_session_id.filter(|_| workspace.bot_home);
            let title = filled(entry.conversation_name).or(filled(entry.display_name));
            let agent = Agent {
                id: entry.pane_key,
                product: entry.agent_type.unwrap_or_default(),
                title: title.unwrap_or_else(|| place.clone()),
                place: place.clone(),
                state,
                since: entry.state_started_at,
                said: entry.last_assistant_message.unwrap_or_default(),
                host: Some(Host::Named("Orca".into())),
                opens: app.map(str::to_owned),
            };
            let place = Place {
                workspace: workspace.worktree_id.clone(),
                chat: workspace.bot.clone().zip(chat),
            };
            agents.push((agent, place));
        }
    }
    Ok(agents)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &str = r#"{"id":"1","ok":true,"result":{"totalCount":2,"worktrees":[
        {"worktreeId":"r::C:/a","repo":"shop","displayName":"直す","unknown":1,"agents":[
            {"orcaSessionId":"s1","paneKey":"p1","agentType":"claude","conversationName":"題名",
             "displayName":null,"state":"waiting","stateStartedAt":5,"lastAssistantMessage":"どうしますか"},
            {"paneKey":"p2","agentType":"codex","conversationName":"","displayName":"表の名前","state":"working"},
            {"paneKey":"p3","agentType":"codex","state":"blocked"},
            {"paneKey":"p4","agentType":"codex","state":"new-state"}]},
        {"worktreeId":"folder:1","repo":null,"displayName":"場所","bot":"係","botHome":true,"agents":[
            {"orcaSessionId":"s5","paneKey":"p5","agentType":"claude","state":"done"},
            {"paneKey":"p6","agentType":"claude","state":"done"}]}]}}"#;

    #[test]
    fn open_agents_are_read_from_the_answer() {
        use AgentState::{Waiting, Working};
        let app = "Orca.exe";
        let agents = parse(ANSWER, Some(app)).unwrap();
        let found: Vec<_> = agents
            .iter()
            .map(|(agent, _)| (&*agent.product, &*agent.title, &*agent.place, agent.state))
            .collect();
        assert_eq!(
            found,
            [
                ("claude", "題名", "shop", Waiting),
                ("codex", "表の名前", "shop", Working),
                ("codex", "shop", "shop", Waiting),
                ("claude", "場所", "場所", AgentState::Done),
                ("claude", "場所", "場所", AgentState::Done),
            ]
        );
        let first = &agents[0].0;
        assert_eq!((&*first.id, first.since), ("p1", Some(5)));
        assert_eq!(first.said, "どうしますか");
        assert_eq!(first.opens.as_deref(), Some(app));
    }

    #[test]
    fn chat_of_a_bot_is_opened_before_its_workspace() {
        let agents = parse(ANSWER, None).unwrap();
        let commands = |index: usize| -> Vec<_> {
            let (_, place) = &agents[index];
            let commands = place.commands().into_iter();
            commands.map(|words| words.join(" ")).collect()
        };
        let place = "worktree activate --worktree id:r::C:/a --json";
        assert_eq!(commands(0), [place]);
        let home = "worktree activate --worktree id:folder:1 --json";
        let chat = "bot chats open s5 --bot 係 --focus --json";
        assert_eq!(commands(3), [chat, home]);
        // チャットの ID がないものは、作業場所だけ。
        assert_eq!(commands(4), [home]);
    }

    #[test]
    fn unexpected_answer_is_an_error() {
        for text in ["", "{}", r#"{"result":{"worktrees":"text"}}"#] {
            assert!(parse(text, None).is_err(), "{text}");
        }
    }
}
