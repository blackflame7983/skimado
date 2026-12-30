//! AI エージェントの状態と使用量を渡す追加機能の、起動と受け取り。

use std::{
    fmt,
    hash::{DefaultHasher, Hash as _, Hasher as _},
    io, iter,
    sync::Arc,
    time::{Duration, SystemTime},
};

pub use skimado_plugin::{AgentState, Usage};
use skimado_plugin::{Host, Message, Request};

use super::{
    command,
    process::{self, Running},
    reason,
};
use crate::{config::Plugin, platform::process::Processes, text};

/// エージェントの状態を渡す追加機能。
pub const AGENTS: [Plugin; 4] = [
    Plugin::Orca,
    Plugin::ClaudeCode,
    Plugin::Codex,
    Plugin::T3Code,
];
/// 使用量を渡す追加機能。同じ製品の使用量が重なったら、先のものを出す。
///
/// 作り手に直接聞くもの、読むたびに取ってくるもの、前に取ったものを返すものの順。
pub const USAGE: [Plugin; 3] = [Plugin::Codex, Plugin::Orca, Plugin::T3Code];

const ORCA: &str = "Orca";
const T3_CODE: &str = "T3 Code";

/// 終わってからこれだけたったエージェントは、出さない。
const KEPT: Duration = Duration::from_secs(24 * 60 * 60);

/// 画面に出す、1つのエージェント。
#[derive(Clone, PartialEq)]
pub struct Agent {
    /// 同じエージェントなら同じ文字。
    pub id: Arc<str>,
    /// 知らせた追加機能。
    pub plugin: Plugin,
    /// 会話の相手。`claude`、`codex` など。
    pub product: String,
    pub title: String,
    /// 動いているアプリと、作業している場所。
    pub place: String,
    pub state: AgentState,
    /// 今の状態になった時刻。わからなければ `None`。
    pub since: Option<SystemTime>,
    /// 最後の返答の書き出し。取れなければ空。
    pub said: String,
    /// 押したときに開くもの。アプリのファイルか、会話へのリンク。
    pub opens: Option<String>,
    /// 動いているアプリの追加機能。その製品の会話を、いちばん詳しく渡す。
    owner: Option<Plugin>,
}

/// イベントはログに書かれる。何を頼んでいるかを残さない。
impl fmt::Debug for Agent {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_struct("Agent")
            .field("plugin", &self.plugin)
            .field("product", &self.product)
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

impl Agent {
    /// いろいろな製品を動かすアプリの中なら、その名前。端末や、製品が自分で持つアプリなら `None`。
    pub fn app(&self) -> Option<&'static str> {
        self.owner.map(Plugin::key)
    }

    /// 画面の部品の番号。並びが変わっても、同じエージェントなら同じ。
    pub fn key(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        (self.plugin.key(), &self.id).hash(&mut hasher);
        hasher.finish()
    }
}

/// 追加機能から届くものの、今の状態。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Feed {
    /// 渡す追加機能が、オフ。
    #[default]
    Off,
    /// まだ一度も届いていない。
    Loading,
    Ready,
    /// 読めない。
    Failed,
}

/// 追加機能に読ませるもの。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wants {
    pub agents: bool,
    pub usage: bool,
}

impl Wants {
    /// `plugin` に読ませる分。何もなければ `None`。
    pub fn of(self, plugin: Plugin) -> Option<Self> {
        let wants = Self {
            agents: self.agents && AGENTS.contains(&plugin),
            usage: self.usage && USAGE.contains(&plugin),
        };
        (wants.agents || wants.usage).then_some(wants)
    }
}

/// 追加機能から届いたこと。
pub enum Event {
    /// 読めなければ `None`。使用量も同じ。
    Agents(Option<Vec<Agent>>),
    Usage(Option<Vec<Usage>>),
    /// 終わった。途中で終わったなら、その理由。
    Ended(Option<String>),
}

/// `plugin` を起動する。`on_event` は、専用のスレッドで呼ばれる。
pub fn start(
    plugin: Plugin,
    wants: Wants,
    on_event: impl Fn(Event) + Send + 'static,
) -> io::Result<Running> {
    let mut command = command(plugin)?;
    let wanted = [("agents", wants.agents), ("usage", wants.usage)];
    command.args(
        wanted
            .iter()
            .filter(|(_, wanted)| *wanted)
            .map(|(name, _)| name),
    );
    Running::start(command, move |event| {
        on_event(match event {
            process::Event::Said(Message::Agents(agents)) => {
                Event::Agents(agents.map(|agents| related(plugin, agents, Processes::now)))
            }
            process::Event::Said(Message::Usage(usage)) => Event::Usage(usage),
            process::Event::Said(Message::Problem(problem)) => {
                return log::warn!("{plugin:?} の追加機能: {problem:?}");
            }
            // 頼んでいない。
            process::Event::Said(Message::Track(_)) => return,
            process::Event::Ended(Ok(status)) if status.success() => Event::Ended(None),
            process::Event::Ended(Ok(status)) => Event::Ended(Some(text::plugin::stopped(status))),
            process::Event::Ended(Err(error)) => Event::Ended(Some(reason(error))),
        });
    })
}

/// 届いた `agents` に、動いているアプリの名前を足す。
fn related(
    plugin: Plugin,
    agents: Vec<skimado_plugin::Agent>,
    processes: impl FnOnce() -> Processes,
) -> Vec<Agent> {
    let needs_processes = agents
        .iter()
        .any(|agent| matches!(agent.host, Some(Host::Process(_))));
    let processes = needs_processes.then(processes).unwrap_or_default();
    agents
        .into_iter()
        .map(|agent| {
            // 番号から見つけたときは、アプリの本体のプロセスの番号も。
            let host = agent.host.and_then(|host| match host {
                Host::Named(name) => Some((name, None)),
                Host::Terminal => Some((text::plugin::terminal().to_owned(), None)),
                Host::Process(process) => {
                    let mut owners = processes.owners(process);
                    owners.find_map(|(owner, file)| Some((app_name(file)?.to_owned(), Some(owner))))
                }
            });
            let (host, process) = host.unzip();
            let host = host.unwrap_or_default();
            let place = [&host, agent.place.trim()];
            let place: Vec<_> = place.into_iter().filter(|name| !name.is_empty()).collect();
            // もう一度開くと、開いているウィンドウが手前に出る。
            let opens = agent.opens.or_else(|| {
                let process = process.flatten().filter(|_| host == T3_CODE)?;
                Processes::path(process)
            });
            Agent {
                id: agent.id.into(),
                plugin,
                product: agent.product,
                title: agent.title,
                place: place.join(text::list::between()),
                state: agent.state,
                since: agent
                    .since
                    .and_then(|at| SystemTime::UNIX_EPOCH.checked_add(Duration::from_millis(at))),
                // 1行に書く。
                said: agent.said.split_whitespace().collect::<Vec<_>>().join(" "),
                opens,
                owner: match host.as_str() {
                    ORCA => Some(Plugin::Orca),
                    T3_CODE => Some(Plugin::T3Code),
                    _ => None,
                },
            }
        })
        .collect()
}

/// 実行ファイルの名前が `file` のアプリ。知らないものなら `None`。
fn app_name(file: &str) -> Option<&'static str> {
    let file = file.to_lowercase();
    Some(match file.strip_suffix(".exe").unwrap_or(&file) {
        "windowsterminal" | "conhost" | "openconsole" => text::plugin::terminal(),
        "code" | "code - insiders" => "VS Code",
        "cursor" => "Cursor",
        name if name.starts_with("orca") => ORCA,
        name if name.starts_with("t3 code") => T3_CODE,
        _ => return None,
    })
}

/// `agent` を、その製品の画面に出すように頼む。
pub fn open(running: &Running, agent: &Agent) {
    running.ask(Request::Open(agent.id.to_string()));
}

/// 追加機能ごとに、最後に届いたもの。
pub struct Board<T>(Vec<Told<T>>);

struct Told<T> {
    plugin: Plugin,
    items: Vec<T>,
    /// 今も読めているか。読めなくなっても、前に届いたものは残す。
    is_read: bool,
}

impl<T> Default for Board<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T> Board<T> {
    /// `plugin` から届いた。読めなかったのなら `None`。
    pub fn set(&mut self, plugin: Plugin, items: Option<Vec<T>>) {
        let is_read = items.is_some();
        let last = self.0.iter().position(|told| told.plugin == plugin);
        let last = last.map(|index| self.0.swap_remove(index).items);
        let items = items.or(last).unwrap_or_default();
        self.0.push(Told {
            plugin,
            items,
            is_read,
        });
    }

    pub fn remove(&mut self, plugin: Plugin) {
        self.0.retain(|told| told.plugin != plugin);
    }

    /// `on` の追加機能がオンのときの、全体の状態。1つでも読めていれば、読めている。
    pub fn feed(&self, on: &[Plugin]) -> Feed {
        let is_read = |plugin: &Plugin| {
            let mut all = self.0.iter();
            let told = all.find(|told| told.plugin == *plugin);
            told.map(|told| told.is_read)
        };
        let told: Vec<_> = on.iter().map(is_read).collect();
        match () {
            () if told.is_empty() => Feed::Off,
            () if told.contains(&Some(true)) => Feed::Ready,
            () if told.contains(&None) => Feed::Loading,
            () => Feed::Failed,
        }
    }
}

impl Board<Agent> {
    /// 上から並べるもの。待っているもの、作業しているもの、終わったものの順で、新しいほうが上。
    pub fn agents(&self, now: SystemTime) -> Vec<Agent> {
        // 古いままの状態を、今のものとして見せない。
        let read = || self.0.iter().filter(|told| told.is_read);
        // Orca や T3 Code が知らせていれば、同じ会話が、中で動いている製品からも届いている。
        let is_twice = |agent: &Agent| {
            let mut told = read();
            let owner = agent.owner.filter(|owner| *owner != agent.plugin);
            owner.is_some_and(|owner| {
                // T3 Code の 0 件は、片付けたか、閉じたとき。中の会話は、もう出さなくてよい。
                let is_sure = |count: usize| owner == Plugin::T3Code || count > 0;
                told.any(|told| told.plugin == owner && is_sure(told.items.len()))
            })
        };
        let is_old = |agent: &Agent| {
            let age = agent.since.map(|since| age(since, now));
            agent.state == AgentState::Done && age.is_some_and(|age| age > KEPT)
        };
        let all = read().flat_map(|told| &told.items);
        let mut shown: Vec<_> = all
            .filter(|agent| !is_twice(agent) && !is_old(agent))
            .cloned()
            .collect();
        shown.sort_by_key(|agent| {
            let rank = match agent.state {
                AgentState::Waiting => 0,
                AgentState::Working => 1,
                AgentState::Done => 2,
            };
            let age = agent.since.map_or(Duration::MAX, |since| age(since, now));
            // 時刻が同じでも、読むたびに入れ替わらないようにする。
            (rank, age, agent.id.clone())
        });
        shown
    }
}

impl Board<Usage> {
    /// 出す使用量。1つの製品の枠は、どれか1つの追加機能のものにそろえる。
    ///
    /// 読めなくなった分も残す。戻る時刻を過ぎた枠は、出すときに省く。
    pub fn usage(&self) -> Vec<Usage> {
        let mut told: Vec<_> = self.0.iter().collect();
        told.sort_by_key(|told| {
            let order = USAGE.iter().position(|plugin| *plugin == told.plugin);
            (!told.is_read, order)
        });
        let mut usage: Vec<Usage> = Vec::new();
        for told in told {
            let is_new = |item: &&Usage| usage.iter().all(|held| held.product != item.product);
            let new: Vec<_> = told.items.iter().filter(is_new).cloned().collect();
            usage.extend(new);
        }
        usage
    }
}

fn age(since: SystemTime, now: SystemTime) -> Duration {
    now.duration_since(since).unwrap_or_default()
}

/// 見本とテストに使う、`Agent`。
#[cfg(test)]
pub fn sample(id: &str, state: AgentState, since: Option<SystemTime>) -> Agent {
    Agent {
        id: id.into(),
        plugin: Plugin::Orca,
        product: "claude".into(),
        title: format!("{id} の題名"),
        place: "Orca ・ shop".into(),
        state,
        since,
        said: "最後の返答".into(),
        opens: Some("app.exe".into()),
        owner: Some(Plugin::Orca),
    }
}

/// 落ちた追加機能を、次に起動するまでの時間。続けて落ちるほど、長くする。
pub fn retries() -> impl Iterator<Item = Duration> {
    let seconds = [30, 60].into_iter().chain(iter::repeat(300));
    seconds.map(Duration::from_secs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use AgentState::{Done, Waiting, Working};

    fn at(seconds: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000 + seconds)
    }

    fn told(id: &str, host: Host) -> skimado_plugin::Agent {
        skimado_plugin::Agent {
            id: id.into(),
            product: "claude".into(),
            title: "題名".into(),
            place: "docs".into(),
            state: Working,
            since: Some(1000),
            said: " 1行目\n\n2行目 ".into(),
            host: Some(host),
            opens: None,
        }
    }

    fn ids(agents: &[Agent]) -> Vec<&str> {
        agents.iter().map(|agent| &*agent.id).collect()
    }

    #[test]
    fn waiting_ones_come_first_and_newer_ones_above() {
        let mut board = Board::default();
        let old = at(0);
        board.set(
            Plugin::Orca,
            Some(vec![
                sample("終わり", Done, Some(at(90_000))),
                sample("古い終わり", Done, Some(old)),
                sample("作業", Working, Some(at(10))),
                sample("時刻なし", Working, None),
                sample("新しい作業", Working, Some(at(20))),
                sample("待ち", Waiting, Some(old)),
            ]),
        );
        let shown = board.agents(at(90_100));
        assert_eq!(
            ids(&shown),
            ["待ち", "新しい作業", "作業", "時刻なし", "終わり"]
        );
    }

    #[test]
    fn agent_in_another_app_is_shown_once() {
        let processes = || {
            Processes::of([
                (1, "Orca.exe", 9),
                (2, "claude.exe", 1),
                (3, "T3 Code (Nightly).exe", 9),
                (4, "node.exe", 3),
                (5, "claude.exe", 4),
                (6, "claude.exe", 999),
            ])
        };
        let told = vec![
            told("a", Host::Process(2)),
            told("b", Host::Process(5)),
            told("c", Host::Process(6)),
            told("d", Host::Named("Orca".into())),
        ];
        let agents = related(Plugin::ClaudeCode, told, processes);
        let places: Vec<_> = agents.iter().map(|agent| &*agent.place).collect();
        assert_eq!(
            places,
            ["Orca ・ docs", "T3 Code ・ docs", "docs", "Orca ・ docs"]
        );
        assert_eq!(agents[0].said, "1行目 2行目");

        let mut board = Board::default();
        board.set(Plugin::ClaudeCode, Some(agents));
        assert_eq!(ids(&board.agents(at(0))), ["a", "b", "c", "d"]);
        // Orca から読めない間は、重なっていない。
        board.set(Plugin::Orca, Some(Vec::new()));
        assert_eq!(board.agents(at(0)).len(), 4);
        board.set(Plugin::Orca, Some(vec![sample("a2", Waiting, None)]));
        assert_eq!(ids(&board.agents(at(0))), ["a2", "b", "c"]);
        let in_t3 = Agent {
            plugin: Plugin::T3Code,
            owner: Some(Plugin::T3Code),
            ..sample("b2", Waiting, None)
        };
        board.set(Plugin::T3Code, Some(vec![in_t3]));
        assert_eq!(ids(&board.agents(at(0))), ["a2", "b2", "c"]);
        // 片付けた会話を、中で動いていた製品から戻さない。
        board.set(Plugin::T3Code, Some(Vec::new()));
        assert_eq!(ids(&board.agents(at(0))), ["a2", "c"]);
        board.remove(Plugin::T3Code);
        board.set(Plugin::Orca, None);
        assert_eq!(board.agents(at(0)).len(), 4);
    }

    #[test]
    fn usage_of_a_product_comes_from_one_plugin() {
        let usage = |product: &str, percent| Usage {
            product: product.into(),
            minutes: 300,
            percent,
            resets_at: None,
        };
        let mut board = Board::default();
        let mut shown = |plugin, items| {
            board.set(plugin, items);
            let usage = board.usage();
            let shown = usage
                .iter()
                .map(|usage| (usage.product.clone(), usage.percent));
            shown.collect::<Vec<_>>()
        };
        let of = |product: &str, percent| (product.to_owned(), percent);
        let cached = vec![usage("claude", 1.), usage("codex", 1.), usage("cursor", 1.)];
        assert_eq!(shown(Plugin::T3Code, Some(cached)).len(), 3);
        let fresh = vec![usage("claude", 2.), usage("claude", 3.)];
        assert_eq!(
            shown(Plugin::Orca, Some(fresh)),
            [
                of("claude", 2.),
                of("claude", 3.),
                of("codex", 1.),
                of("cursor", 1.)
            ]
        );
        let direct = vec![usage("codex", 4.)];
        assert_eq!(shown(Plugin::Codex, Some(direct))[0], of("codex", 4.));
        // 読めなくなったら、ほかで読めるものを出す。なければ、前の値のまま。
        let left = shown(Plugin::Codex, None);
        assert!(left.contains(&of("codex", 1.)) && !left.contains(&of("codex", 4.)));
        assert!(shown(Plugin::T3Code, Some(Vec::new())).contains(&of("codex", 4.)));
    }

    #[test]
    fn one_readable_plugin_is_enough() {
        let both = [Plugin::Orca, Plugin::ClaudeCode];
        let mut board = Board::<Agent>::default();
        assert_eq!(board.feed(&[]), Feed::Off);
        assert_eq!(board.feed(&both), Feed::Loading);
        board.set(Plugin::Orca, None);
        assert_eq!(board.feed(&both), Feed::Loading);
        assert_eq!(board.feed(&[Plugin::Orca]), Feed::Failed);
        board.set(Plugin::ClaudeCode, Some(Vec::new()));
        assert_eq!(board.feed(&both), Feed::Ready);
        board.set(Plugin::ClaudeCode, None);
        assert_eq!(board.feed(&both), Feed::Failed);
    }

    #[test]
    fn key_tells_the_agent_and_not_its_state() {
        let agent = sample("a", Working, None);
        assert_eq!(agent.key(), sample("a", Done, Some(at(0))).key());
        assert_ne!(agent.key(), sample("b", Working, None).key());
    }

    #[test]
    fn each_plugin_reads_only_what_it_can() {
        let usage = Wants {
            agents: false,
            usage: true,
        };
        assert_eq!(usage.of(Plugin::Orca), Some(usage));
        assert_eq!(usage.of(Plugin::T3Code), Some(usage));
        assert_eq!(usage.of(Plugin::ClaudeCode), None);
        assert_eq!(usage.of(Plugin::AmazonMusic), None);
    }

    #[test]
    fn debug_hides_what_is_asked() {
        let mut agent = sample("秘密", Waiting, None);
        for text in [&mut agent.said, &mut agent.place] {
            *text = "秘密".into();
        }
        agent.opens = Some("秘密".into());
        let text = format!("{agent:?}");
        assert!(text.contains("Waiting") && !text.contains("秘密"), "{text}");
    }
}
