//! 追加機能とドックの間で受け渡すもの。
//!
//! 追加機能は、ドックが起動する別のプロセス。標準出力に、`Message` を1行ずつの JSON で書く。
//! ドックは、標準入力に `Request` を、同じように書く。ドックが終わるか、止めると、標準入力が閉じる。

pub mod command;

use std::{
    io::{self, BufRead as _},
    path::PathBuf,
    time::Duration,
};

use serde::{Deserialize, Serialize};

/// 追加機能がドックに渡すもの。
///
/// 聴いている曲がログに残らないように、`Debug` は付けない。
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Message {
    /// アプリが再生している曲。曲が変わって、まだわからない間は `None`。
    Track(Option<Track>),
    /// 今の AI エージェントの全部。前に送ったものは、これに置き換わる。読めなければ `None`。
    Agents(Option<Vec<Agent>>),
    /// 今の使用量の全部。前に送ったものは、これに置き換わる。読めなければ `None`。
    Usage(Option<Vec<Usage>>),
    /// うまくいかなかったこと。
    Problem(Problem),
}

/// うまくいかなかった理由。利用者に見せる文は、ドックが選ぶ。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Problem {
    /// アプリか、そのコマンドが見つからない。
    Missing,
    /// アプリが動いていない。
    Stopped,
    /// 返ってきたものを読めない。
    Unreadable,
    /// Windows で許可されていない。
    Denied,
    /// ほかの理由。曲の名前や、会話の文を入れない。
    Other(String),
}

/// ドックが追加機能に頼むこと。
///
/// 何を頼んだかがログに残らないように、`Debug` は付けない。
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Request {
    /// この `Agent::id` のエージェントを、その製品の画面に出す。
    Open(String),
}

/// AI エージェントの、1つの会話。
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Agent {
    /// 一覧の中で、ほかと重ならない文字。並びが変わっても、同じ会話なら同じ。
    pub id: String,
    /// 会話の相手。`claude`、`codex` など。
    pub product: String,
    pub title: String,
    /// 作業している場所の名前。
    pub place: String,
    pub state: AgentState,
    /// 今の状態になった時刻。1970 年からのミリ秒。わからなければ `None`。
    pub since: Option<u64>,
    /// 最後の返答の書き出し。取れなければ空。
    pub said: String,
    /// 動いているアプリ。わからなければ `None`。
    pub host: Option<Host>,
    /// 行を押したときに開くもの。アプリのファイルか、会話へのリンク。
    pub opens: Option<String>,
}

/// エージェントが動いているアプリ。
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Host {
    /// アプリの名前。
    Named(String),
    /// どれかのターミナル。
    Terminal,
    /// エージェントのプロセスの番号。どのアプリの中で動いているかを、ドックが調べる。
    Process(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentState {
    /// 人の返答か、許可を待っている。
    Waiting,
    Working,
    Done,
}

/// 使用量の枠の1つ。
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Usage {
    /// `Agent::product` と同じ。
    pub product: String,
    /// 枠の長さ。
    pub minutes: u32,
    /// 使った割合。0 から 100。
    pub percent: f32,
    /// 枠が空に戻る時刻。1970 年からのミリ秒。
    pub resets_at: Option<u64>,
}

/// 追加機能が補った曲。わからない項目は、空のままにする。
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Track {
    /// 再生しているアプリの AppUserModelId。
    pub app_id: String,
    pub title: String,
    pub artist: String,
    /// 絵のファイル。ドックは、届いたときに1回だけ読む。
    pub artwork: Option<PathBuf>,
}

impl Message {
    /// ドックに送る。失敗するのは、ドックがもう読んでいないとき。
    pub fn send(&self) -> io::Result<()> {
        write_line(&mut io::stdout().lock(), self)
    }

    /// 届いた1行を読む。
    pub fn parse(line: &str) -> io::Result<Self> {
        Ok(serde_json::from_str(line)?)
    }
}

/// 続けて読んだ結果から、ドックに送るものを決める。
pub struct Latest<T> {
    /// 最後に送ったもの。読めなかったことを送っていれば、中が `None`。
    sent: Option<Option<T>>,
    failures: u32,
}

impl<T> Default for Latest<T> {
    fn default() -> Self {
        Self {
            sent: None,
            failures: 0,
        }
    }
}

impl<T: Clone + PartialEq> Latest<T> {
    /// 送るもの。前と同じなら `None`。続けて2回読めなければ、読めないことを送る。
    pub fn take(&mut self, found: io::Result<T>) -> Option<Option<T>> {
        let next = match found {
            Ok(found) => {
                self.failures = 0;
                Some(found)
            }
            Err(_) => {
                self.failures += 1;
                None
            }
        };
        if self.is_unsure() || self.sent.as_ref() == Some(&next) {
            return None;
        }
        self.sent = Some(next.clone());
        Some(next)
    }

    /// `found` が前と違えば、ドックに送る。読めなくなったら、理由も送る。`what` は、読んだもの。
    pub fn send(
        &mut self,
        found: io::Result<T>,
        message: impl Fn(Option<T>) -> Message,
        what: &str,
    ) -> io::Result<()> {
        let reason = found.as_ref().err().map(io::Error::kind);
        let Some(next) = self.take(found) else {
            return Ok(());
        };
        if let Some(reason) = reason {
            let problem = Problem::Other(format!("{what}を読めません: {reason:?}"));
            Message::Problem(problem).send()?;
        }
        message(next).send()
    }

    /// 次に読むまでの時間。読めているときは `interval`。
    pub fn rest(&self, interval: Duration) -> Duration {
        const AGAIN: Duration = Duration::from_secs(3);
        const LOST: Duration = Duration::from_secs(30);
        match self.failures {
            0 => interval,
            // すぐに読み直して、確かめる。
            1 => AGAIN,
            // 直るまでの間、何度も起動させない。
            _ => interval.max(LOST),
        }
    }

    /// 1回だけ読めなかったところ。
    fn is_unsure(&self) -> bool {
        self.failures == 1
    }
}

/// `app_id` を名乗るアプリが、Amazon Music の Store 版か、デスクトップ版か。
///
/// ドックは追加機能を起動するかを、追加機能は見るアプリを、これで決める。
pub fn is_amazon_music(app_id: &str) -> bool {
    app_id == "Amazon.Music" || app_id.starts_with("AmazonMobileLLC.AmazonMusic_")
}

impl Request {
    /// 追加機能に送る。失敗するのは、追加機能がもう終わっているとき。
    pub fn write_to(&self, output: &mut impl io::Write) -> io::Result<()> {
        write_line(output, self)
    }
}

fn write_line(output: &mut impl io::Write, value: &impl Serialize) -> io::Result<()> {
    let mut line = serde_json::to_vec(value)?;
    line.push(b'\n');
    output.write_all(&line)?;
    output.flush()
}

/// ドックの頼みを、届くたびに `on_request` に渡す。ドックが終わるか、この追加機能を止めると戻る。
pub fn listen(mut on_request: impl FnMut(Request)) {
    // 読めなくなったときも、つながりは切れている。
    for line in io::stdin().lock().lines().map_while(Result::ok) {
        // 新しいドックの、知らない頼みは飛ばす。
        if let Ok(request) = serde_json::from_str(&line) {
            on_request(request);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_message_comes_back_from_a_single_line() {
        let track = Track {
            app_id: "Some.App".into(),
            title: "改行\nと \"引用符\"".into(),
            artist: String::new(),
            artwork: Some(r"C:\絵\a.jpg".into()),
        };
        let agent = Agent {
            id: "1".into(),
            product: "claude".into(),
            title: "題名".into(),
            place: "場所".into(),
            state: AgentState::Waiting,
            since: Some(1),
            said: "1行目\n2行目".into(),
            host: Some(Host::Process(2)),
            opens: Some("a.exe".into()),
        };
        let usage = Usage {
            product: "codex".into(),
            minutes: 300,
            percent: 12.5,
            resets_at: None,
        };
        for message in [
            Message::Agents(Some(vec![agent])),
            Message::Agents(None),
            Message::Usage(Some(vec![usage])),
            Message::Track(Some(track)),
            Message::Track(None),
            Message::Problem(Problem::Missing),
            Message::Problem(Problem::Other("理由".into())),
        ] {
            let mut line = Vec::new();
            write_line(&mut line, &message).unwrap();
            let line = String::from_utf8(line).unwrap();
            let line = line.strip_suffix('\n').unwrap();
            assert!(!line.contains('\n'), "{line}");
            assert!(Message::parse(line).unwrap() == message, "{line}");
        }
    }

    #[test]
    fn single_failure_keeps_the_last_values() {
        let failed = || Err(io::ErrorKind::TimedOut.into());
        let mut latest = Latest::default();
        assert_eq!(latest.take(Ok(1)), Some(Some(1)));
        assert_eq!(latest.take(Ok(1)), None, "変わらない");
        assert_eq!(latest.take(failed()), None);
        assert!(latest.is_unsure());
        assert_eq!(latest.take(Ok(1)), None, "読み直せた");
        assert_eq!(latest.take(failed()), None);
        assert_eq!(latest.take(failed()), Some(None));
        assert!(!latest.is_unsure());
        assert_eq!(latest.take(failed()), None, "もう伝えた");
        assert_eq!(latest.take(Ok(1)), Some(Some(1)));
        // 一度も読めていないときも、伝える。
        let mut latest = Latest::<u8>::default();
        assert_eq!(latest.take(failed()), None);
        assert_eq!(latest.take(failed()), Some(None));
    }

    #[test]
    fn both_editions_of_amazon_music_are_recognized() {
        for (app_id, expected) in [
            ("Amazon.Music", true),
            (
                "AmazonMobileLLC.AmazonMusic_kc6t79cpj4tp0!AmazonMobileLLC.AmazonMusic",
                true,
            ),
            ("Amazon.Kindle", false),
            ("Spotify.exe", false),
        ] {
            assert_eq!(is_amazon_music(app_id), expected, "{app_id}");
        }
    }

    #[test]
    fn a_line_that_is_not_a_message_is_an_error() {
        for line in ["", "text", "{}", r#"{"unknown":1}"#] {
            assert!(Message::parse(line).is_err(), "{line}");
        }
    }
}
