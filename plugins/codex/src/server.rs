//! `codex app-server` との、1本のつながり。1行に1つの JSON で話す。

use std::{
    io::{self, BufRead as _, BufReader, ErrorKind, Write as _},
    path::Path,
    process::{Child, ChildStdin, Command},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        mpsc::{self, Receiver, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
};

use serde::{
    Deserialize,
    de::{DeserializeOwned, IgnoredAny},
};
use serde_json::{Value, json};
use skimado_plugin::command::{self, LIMIT};

/// 標準入力を閉じてから、自分で終わるのを待つ時間。
const GRACE: Duration = Duration::from_secs(1);

/// 動いている `codex`。追加機能が終わるときに止められるように、別のスレッドからも持つ。
#[derive(Clone, Default)]
pub struct Link(Arc<Mutex<Option<(Child, ChildStdin)>>>);

impl Link {
    fn lock(&self) -> MutexGuard<'_, Option<(Child, ChildStdin)>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// 標準入力を閉じて、終わらせる。終わらなければ、強制的に止める。
    pub fn end(&self) {
        let Some((mut child, input)) = self.lock().take() else {
            return;
        };
        drop(input);
        let closed_at = Instant::now();
        while matches!(child.try_wait(), Ok(None)) {
            if closed_at.elapsed() > GRACE {
                // 会話を始めていないので、止まるのは `codex` だけ。
                let _ = command::kill_tree(&mut child);
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
}

/// 破棄すると、`codex` を終わらせる。
pub struct Server {
    link: Link,
    answers: Receiver<Answer>,
    asked: u64,
}

/// `error` の中身には、パスが入ることがあるので、読まない。
#[derive(Deserialize)]
struct Answer {
    id: u64,
    result: Option<Value>,
    /// あれば、答えではなく、`codex` からの頼み。
    method: Option<IgnoredAny>,
}

/// 頼んで、答えをもらう相手。
pub trait Ask {
    /// 断られたら `ErrorKind::Other`。ほかの `Err` のあとは、もう話せない。
    fn ask<T: DeserializeOwned>(&mut self, method: &str, params: Value) -> io::Result<T>;
}

impl Server {
    pub fn start(codex: &Path, link: Link) -> io::Result<Self> {
        let mut child = command::talk(Command::new(codex).arg("app-server"))?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(ErrorKind::BrokenPipe.into());
        };
        let (sender, answers) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                // `id` のない知らせは飛ばす。
                let answer = serde_json::from_str::<Answer>(&line).ok();
                let answer = answer.filter(|answer| answer.method.is_none());
                if answer.is_some_and(|answer| sender.send(answer).is_err()) {
                    return;
                }
            }
        });
        *link.lock() = Some((child, input));
        let mut server = Self {
            link,
            answers,
            asked: 0,
        };
        let client = json!({"name": "skimado", "version": env!("CARGO_PKG_VERSION")});
        server.ask::<Value>("initialize", json!({ "clientInfo": client }))?;
        server.write(&json!({"method": "initialized"}))?;
        Ok(server)
    }

    fn write(&mut self, message: &Value) -> io::Result<()> {
        let mut line = serde_json::to_vec(message)?;
        line.push(b'\n');
        let mut link = self.link.lock();
        let (_, input) = link.as_mut().ok_or(ErrorKind::BrokenPipe)?;
        input.write_all(&line)?;
        input.flush()
    }
}

impl Ask for Server {
    fn ask<T: DeserializeOwned>(&mut self, method: &str, params: Value) -> io::Result<T> {
        self.asked += 1;
        self.write(&json!({"id": self.asked, "method": method, "params": params}))?;
        let started = Instant::now();
        loop {
            let left = LIMIT.saturating_sub(started.elapsed());
            let answer = self
                .answers
                .recv_timeout(left)
                .map_err(|error| match error {
                    RecvTimeoutError::Timeout => ErrorKind::TimedOut,
                    RecvTimeoutError::Disconnected => ErrorKind::BrokenPipe,
                })?;
            if answer.id == self.asked {
                let result = answer
                    .result
                    .ok_or_else(|| io::Error::other("断られました"))?;
                return Ok(serde_json::from_value(result)?);
            }
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.link.end();
    }
}
