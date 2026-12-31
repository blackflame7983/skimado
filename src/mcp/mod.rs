//! AI が、Skimado の並びを読み書きするための MCP サーバー。
//!
//! Claude Code や Codex が `skimado mcp` として起動し、標準入出力で話す。1行に1つの JSON-RPC が届く。
//! ドックとは別のプロセスで、設定ファイルだけを読み書きする。

mod guide;
mod layout;
mod look;
mod options;
mod tools;

use std::{
    collections::VecDeque,
    ffi::OsString,
    io::{self, BufRead as _, Write as _},
    path::PathBuf,
    process::{self, ExitCode},
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use crate::{
    config,
    platform::{closing, monitors, package},
};

/// 今の版。頼みごとに、版が書いてある。
const MODERN: &str = "2026-07-28";
/// 前の版。`initialize` で始まる。新しいものから並べる。
const LEGACY: [&str; 2] = ["2025-11-25", "2025-06-18"];

/// 頼みの版を書くところ。
const VERSION_KEY: &str = "io.modelcontextprotocol/protocolVersion";
const SKILLS: &str = "io.modelcontextprotocol/skills";

/// 同じ答えを使い回してよい時間。
const LASTING: Duration = Duration::from_secs(300);

/// 道具を使える回数の上限。止まらなくなった AI が、ドックをちらつかせ続けないようにする。
const LIMIT: usize = 60;
const PERIOD: Duration = Duration::from_secs(60);

/// Codex が道具の一覧に出すのは、1行目の 250 文字まで。
const INSTRUCTIONS: &str = "\
Skimado（サブモニターに出すドックとダッシュボード）の、タイルの並びと大きさ、ページ、色やテーマを変えます。並びを変える前に、get_layout_guide の手引きを1回読んでください。
並びは get_layout と change_layout、見た目は get_look と change_look で扱います。
変えた結果は、すぐに利用者の画面に出ます。利用者は、ドックに出る「元に戻す」で、いつでも元に戻せます。
予定の URL、ボタンが開く場所や送るキー、追加機能のオンとオフには触れません。頼まれたら、Skimado の設定画面で変えるように伝えてください。";

/// 標準入力が閉じるまで、頼みに答える。`config` は、設定ファイルの場所。省くと、いつもの場所。
pub fn run(config: Option<OsString>) -> ExitCode {
    let flag = || OsString::from("--config");
    let args = config.into_iter().flat_map(|path| [flag(), path]);
    let path = match config::path(package::settings_dir(), args) {
        Ok(path) => path,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    monitors::use_physical_pixels();
    // 標準入力を待っている間も、更新のために閉じられるようにする。
    if package::family().is_some()
        && let Err(error) = closing::watch(|| process::exit(0))
    {
        eprintln!("{error}");
    }
    let mut server = Server::new(path);
    let (mut input, mut output) = (io::stdin().lock(), io::stdout().lock());
    let mut line = Vec::new();
    loop {
        line.clear();
        match input.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => return ExitCode::SUCCESS,
            Ok(_) => {}
        }
        let Some(answer) = server.answer(&String::from_utf8_lossy(&line)) else {
            continue;
        };
        // 読む相手がいなくなった。
        if writeln!(output, "{answer}")
            .and_then(|()| output.flush())
            .is_err()
        {
            return ExitCode::SUCCESS;
        }
    }
}

/// 中身から決まる、版の名前。読んだあとに変わっていないかを確かめる。
fn revision(text: &str) -> String {
    format!("{:016x}", config::fingerprint(text))
}

/// JSON-RPC の誤り。
#[derive(Debug)]
struct Fault {
    code: i32,
    message: String,
    data: Option<Value>,
}

impl Fault {
    fn new(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }

    fn params(message: impl Into<String>) -> Self {
        Self::new(-32602, message)
    }
}

/// 接続ごとの状態は持たない。Codex は、1つのプロセスを、いくつもの会話で使う。
struct Server {
    path: PathBuf,
    /// `PERIOD` の間に、道具が使われた時刻。
    calls: VecDeque<Instant>,
}

impl Server {
    fn new(path: PathBuf) -> Self {
        Self {
            path,
            calls: VecDeque::new(),
        }
    }

    /// `line` への答え。答えの要らない知らせなら `None`。
    fn answer(&mut self, line: &str) -> Option<Value> {
        if line.trim().is_empty() {
            return None;
        }
        let reply = |id: Value, answer: Result<Value, Fault>| {
            Some(match answer {
                Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
                Err(fault) => {
                    let mut error = json!({ "code": fault.code, "message": fault.message });
                    if let Some(data) = fault.data {
                        error["data"] = data;
                    }
                    json!({ "jsonrpc": "2.0", "id": id, "error": error })
                }
            })
        };
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            return reply(Value::Null, Err(Fault::new(-32700, "JSON を読めません")));
        };
        let method = message.get("method").and_then(Value::as_str);
        let id = message.get("id").cloned();
        match (id, method) {
            (Some(id), Some(method)) => {
                let params = message.get("params").unwrap_or(&Value::Null);
                reply(id, self.handle(method, params))
            }
            // 知らせと、頼んでいない答え。
            (None, Some(_)) | (Some(_), None) => None,
            (None, None) => reply(Value::Null, Err(Fault::new(-32600, "頼みの形が違います"))),
        }
    }

    fn handle(&mut self, method: &str, params: &Value) -> Result<Value, Fault> {
        let version = params.get("_meta").and_then(|meta| meta.get(VERSION_KEY));
        let version = version.and_then(Value::as_str);
        if let Some(version) = version.filter(|version| *version != MODERN) {
            return Err(Fault {
                data: Some(json!({ "supported": [MODERN], "requested": version })),
                ..Fault::new(-32022, "この版の MCP には対応していません")
            });
        }
        let is_modern = version.is_some() || method == "server/discover";
        let mut result = match method {
            "initialize" => return Ok(initialize(params)),
            "ping" => json!({}),
            "server/discover" => json!({
                "supportedVersions": [MODERN],
                "capabilities": capabilities(),
                "instructions": INSTRUCTIONS,
                "_meta": { "io.modelcontextprotocol/serverInfo": info() },
            }),
            "tools/list" => json!({ "tools": tools::list() }),
            "tools/call" => self.call(params)?,
            "resources/list" => json!({ "resources": guide::resources() }),
            "resources/templates/list" => json!({ "resourceTemplates": [] }),
            "resources/read" => json!({ "contents": guide::read(uri(params)?)? }),
            "skills/list" => json!({ "skills": guide::skills() }),
            "skills/get" => json!({ "skill": guide::skill(uri(params)?)? }),
            _ => {
                return Err(Fault::new(-32601, format!("{method} には対応していません")));
            }
        };
        if is_modern {
            result["resultType"] = "complete".into();
            if method != "tools/call" {
                result["ttlMs"] = (LASTING.as_millis() as u64).into();
                result["cacheScope"] = "public".into();
            }
        }
        Ok(result)
    }

    fn call(&mut self, params: &Value) -> Result<Value, Fault> {
        let name = params.get("name").and_then(Value::as_str);
        let name = name.ok_or_else(|| Fault::params("道具の name がありません"))?;
        let Some(tool) = tools::find(name) else {
            return Err(Fault::params(format!("{name} という道具はありません")));
        };
        let arguments = params
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));
        let done = self
            .count(Instant::now())
            .and_then(|()| tools::run(tool, arguments, &self.path));
        // 道具の失敗は、AI が読んで直せるように、答えとして返す。
        let (text, is_error) = match done {
            Ok(text) => (text, false),
            Err(text) => (text, true),
        };
        Ok(json!({
            "content": [{ "type": "text", "text": text }],
            "isError": is_error,
        }))
    }

    /// `now` に道具を使う。使いすぎなら `Err`。
    fn count(&mut self, now: Instant) -> Result<(), String> {
        let is_past = |call: &Instant| now.saturating_duration_since(*call) >= PERIOD;
        while self.calls.front().is_some_and(is_past) {
            self.calls.pop_front();
        }
        if self.calls.len() >= LIMIT {
            return Err("短い間に使いすぎています。1分ほど待つか、利用者に相談してください".into());
        }
        self.calls.push_back(now);
        Ok(())
    }
}

/// 前の版の、始まりの答え。
fn initialize(params: &Value) -> Value {
    let wanted = params.get("protocolVersion").and_then(Value::as_str);
    let known = LEGACY.into_iter().find(|known| wanted == Some(known));
    json!({
        "protocolVersion": known.unwrap_or(LEGACY[0]),
        "capabilities": capabilities(),
        "serverInfo": info(),
        "instructions": INSTRUCTIONS,
    })
}

fn capabilities() -> Value {
    json!({ "tools": {}, "resources": {}, "extensions": { SKILLS: {} } })
}

fn info() -> Value {
    json!({ "name": "skimado", "title": "Skimado", "version": env!("CARGO_PKG_VERSION") })
}

fn uri(params: &Value) -> Result<&str, Fault> {
    let uri = params.get("uri").and_then(Value::as_str);
    uri.ok_or_else(|| Fault::params("uri がありません"))
}

#[cfg(test)]
mod tests;
