//! この PC で動いている、T3 Code のサーバー。

use std::{
    env, fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use serde::Deserialize;
use skimado_plugin::command;

/// 話し方の版。違えば、サーバーが断る。
const PROTOCOL: (&str, &str) = ("x-t3-orchestration-protocol", "2");
/// 鍵の期限。消せずに終わっても、これで使えなくなる。
const LIFE: &str = "1h";

/// 読み取りだけができる鍵。画面にもログにも出さず、ファイルにも書かない。
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Session {
    session_id: String,
    token: String,
}

/// 今の鍵。終わるときに消せるように、別のスレッドからも持つ。
#[derive(Clone, Default)]
pub struct Key(Arc<Mutex<Option<Session>>>);

impl Key {
    fn lock(&self) -> MutexGuard<'_, Option<Session>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// 発行した鍵を消す。発行している途中なら、終わるまで待つ。
    pub fn revoke(&self, t3: &Path) {
        if let Some(session) = self.lock().take() {
            // 消せなければ、期限で切れる。
            let _ = run(t3, &["auth", "session", "revoke", &session.session_id]);
        }
    }
}

pub struct Server {
    t3: PathBuf,
    http: ureq::Agent,
    key: Key,
}

/// 動いているサーバーの答え。
pub struct Snapshot {
    /// この PC の ID。会話へのリンクに使う。
    pub environment: String,
    /// 全部の会話の、一覧。
    pub threads: String,
}

#[derive(Deserialize)]
struct Runtime {
    origin: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Descriptor {
    environment_id: String,
}

impl Server {
    pub fn new(t3: PathBuf, key: Key) -> Self {
        let config = ureq::Agent::config_builder()
            // 環境変数のプロキシを通すと、この PC に届かない。
            .proxy(None)
            .max_redirects(0)
            .timeout_global(Some(Duration::from_secs(10)))
            .build();
        Self {
            t3,
            http: config.into(),
            key,
        }
    }

    /// T3 Code が動いていなければ `None`。
    pub fn snapshot(&self) -> io::Result<Option<Snapshot>> {
        let Some(origin) = origin()? else {
            return Ok(None);
        };
        let descriptor = self
            .http
            .get(format!("{origin}/.well-known/t3/environment"));
        let descriptor = match descriptor.call().map_err(ureq::Error::into_io) {
            Ok(mut answer) => answer.body_mut().read_to_string(),
            // 前に動いていたときの記録が、残っている。
            Err(error) if error.kind() == ErrorKind::ConnectionRefused => return Ok(None),
            Err(error) => return Err(error),
        };
        let descriptor: Descriptor =
            serde_json::from_str(&descriptor.map_err(ureq::Error::into_io)?)?;
        let threads = match self.threads(&origin) {
            // 鍵の期限が切れたか、利用者が消した。
            Err(ureq::Error::StatusCode(401)) => {
                self.key.revoke(&self.t3);
                self.threads(&origin)
            }
            threads => threads,
        };
        Ok(Some(Snapshot {
            environment: descriptor.environment_id,
            threads: threads.map_err(ureq::Error::into_io)?,
        }))
    }

    fn threads(&self, origin: &str) -> Result<String, ureq::Error> {
        let token = self.token()?;
        // 片付けた会話と、終わった下請けは、省いてもらう。
        let query = "omitIdleSubagents=1&omitOlderSettled=1";
        self.http
            .get(format!("{origin}/api/orchestration/shell?{query}"))
            .header("authorization", format!("Bearer {token}"))
            .header(PROTOCOL.0, PROTOCOL.1)
            .call()?
            .body_mut()
            .with_config()
            .limit(64 * 1024 * 1024)
            .read_to_string()
    }

    /// 鍵がなければ、公式のコマンドで発行する。
    fn token(&self) -> io::Result<String> {
        let mut held = self.key.lock();
        if held.is_none() {
            let text = run(
                &self.t3,
                &[
                    "auth",
                    "session",
                    "issue",
                    "--scope",
                    "orchestration:read",
                    "--ttl",
                    LIFE,
                    "--label",
                    "Skimado",
                    "--json",
                ],
            )?;
            // 答えには鍵が入っているので、`serde_json` のエラーも外に出さない。
            let session = serde_json::from_str(&text).map_err(|_| ErrorKind::InvalidData)?;
            *held = Some(session);
        }
        let token = held.as_ref().map(|session| session.token.clone());
        token.ok_or_else(|| ErrorKind::NotFound.into())
    }
}

pub fn run(t3: &Path, args: &[&str]) -> io::Result<String> {
    let mut command = Command::new(t3);
    command.args(args);
    command::read(command)
}

/// サーバーの URL。T3 Code が一度も動いていなければ `None`。
fn origin() -> io::Result<Option<String>> {
    let home = env::var_os("T3CODE_HOME").map(PathBuf::from);
    let Some(home) = home.or_else(|| command::under("USERPROFILE", ".t3")) else {
        return Ok(None);
    };
    match fs::read_to_string(home.join(r"userdata\server-runtime.json")) {
        Ok(text) => {
            let Runtime { origin } = serde_json::from_str(&text)?;
            // 鍵を、ほかの PC に送らない。
            is_here(&origin)
                .then_some(Some(origin))
                .ok_or_else(|| ErrorKind::InvalidData.into())
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// `origin` が、この PC の中か。
fn is_here(origin: &str) -> bool {
    let host = origin.strip_prefix("http://").unwrap_or_default();
    let (host, port) = host.rsplit_once(':').unwrap_or((host, "80"));
    ["127.0.0.1", "localhost", "[::1]"].contains(&host) && port.parse::<u16>().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_is_sent_only_to_this_pc() {
        for origin in [
            "http://127.0.0.1:3773",
            "http://localhost:80",
            "http://[::1]:9",
        ] {
            assert!(is_here(origin), "{origin}");
        }
        for origin in [
            "http://192.168.0.2:3773",
            "http://127.0.0.1.example.com:80",
            "http://127.0.0.1:80@example.com",
            "http://127.0.0.1:80/@example.com:80",
            "https://127.0.0.1:3773",
            "",
        ] {
            assert!(!is_here(origin), "{origin}");
        }
    }
}
