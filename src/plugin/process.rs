//! 追加機能のプロセス。

use std::{
    io::{self, BufRead as _, BufReader},
    os::windows::process::CommandExt as _,
    path::PathBuf,
    process::{Child, Command, ExitStatus, Stdio},
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{self, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use skimado_plugin::{Message, Request};

/// 止めてから、自分で終わるのを待つ時間。作った鍵を消すような後始末が、間に合う長さにする。
const GRACE: Duration = Duration::from_secs(5);

/// `path` を、黒い画面を出さずに動かすコマンド。
pub fn hidden(path: PathBuf) -> Command {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut command = Command::new(path);
    command
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW);
    command
}

pub enum Event {
    Said(Message),
    /// 起動できなかったか、終わった。このあとは、何も届かない。
    Ended(io::Result<ExitStatus>),
}

/// 動いている追加機能。破棄すると、止める。
///
/// 本体が落ちても、標準入力が閉じるので、追加機能は自分で終わる。
pub struct Running {
    /// 破棄すると、止める合図になる。
    requests: Sender<Request>,
}

impl Running {
    /// `on_event` は、専用のスレッドで呼ばれる。止めたあとに届くこともある。
    pub fn start(command: Command, on_event: impl Fn(Event) + Send + 'static) -> io::Result<Self> {
        let (requests, received) = mpsc::channel();
        thread::Builder::new()
            .name("plugin".into())
            .spawn(move || on_event(Event::Ended(run(command, received, &on_event))))?;
        Ok(Self { requests })
    }

    /// 追加機能に頼む。もう終わっていれば、何も起きない。
    pub fn ask(&self, request: Request) {
        let _ = self.requests.send(request);
    }
}

fn run(
    mut command: Command,
    requests: mpsc::Receiver<Request>,
    on_event: &impl Fn(Event),
) -> io::Result<ExitStatus> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let (mut stdin, stdout) = (child.stdin.take(), child.stdout.take());
    let child = Arc::new(Mutex::new(child));
    thread::Builder::new().name("plugin-stop".into()).spawn({
        let child = child.clone();
        move || {
            // `Running` が破棄されると、終わる。
            for request in requests {
                if let Some(stdin) = &mut stdin {
                    // 失敗するのは、追加機能がもう終わっているときだけ。
                    let _ = request.write_to(stdin);
                }
            }
            drop(stdin);
            if wait(&child, Some(GRACE)).is_err() {
                log::warn!("追加機能が終わらないので、強制的に終わらせます");
                let mut child = child.lock().unwrap_or_else(PoisonError::into_inner);
                // 失敗するのは、その間に終わったときだけ。
                let _ = child.kill();
            }
        }
    })?;
    for line in stdout
        .into_iter()
        .flat_map(|stdout| BufReader::new(stdout).lines())
    {
        match line.and_then(|line| Message::parse(&line)) {
            Ok(message) => on_event(Event::Said(message)),
            // 届いた行には、曲の名前があるかもしれない。ログには書かない。
            Err(error) => log::warn!("追加機能から届いたものを読めません: {:?}", error.kind()),
        }
    }
    wait(&child, None)
}

/// 終わるのを待つ。`limit` を過ぎたら `Err`。
///
/// 待つ間も、ほかのスレッドが終わらせられるように、ロックしたままにしない。
fn wait(child: &Mutex<Child>, limit: Option<Duration>) -> io::Result<ExitStatus> {
    let started = Instant::now();
    loop {
        let ended = child
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .try_wait()?;
        match ended {
            Some(status) => return Ok(status),
            None if limit.is_some_and(|limit| started.elapsed() > limit) => {
                return Err(io::ErrorKind::TimedOut.into());
            }
            None => thread::sleep(Duration::from_millis(20)),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::Receiver;

    use super::*;

    const LIMIT: Duration = Duration::from_secs(10);

    /// PowerShell の `script` を、追加機能の代わりに動かす。
    fn start(script: &str) -> (Running, Receiver<Event>) {
        let mut command = hidden("powershell.exe".into());
        command.args(["-NoProfile", "-Command", script]);
        let (sender, received) = mpsc::channel();
        let running = Running::start(command, move |event| {
            let _ = sender.send(event);
        });
        (running.unwrap(), received)
    }

    #[track_caller]
    fn code(received: &Receiver<Event>, limit: Duration) -> Option<i32> {
        match received.recv_timeout(limit) {
            Ok(Event::Ended(status)) => status.unwrap().code(),
            Ok(Event::Said(_)) => panic!("終わる前に、ほかのものが届いた"),
            Err(error) => panic!("{error}"),
        }
    }

    #[test]
    fn messages_arrive_and_dropping_it_closes_the_input() {
        let (running, received) = start(
            "Write-Output 'これは読めない'; Write-Output '{\"track\":null}'; \
             while ($null -ne [Console]::In.ReadLine()) {}; exit 7",
        );
        let first = received.recv_timeout(LIMIT);
        assert!(matches!(first, Ok(Event::Said(Message::Track(None)))));
        assert!(received.recv_timeout(Duration::from_millis(200)).is_err());
        drop(running);
        assert_eq!(code(&received, LIMIT), Some(7), "自分で終わる");
    }

    #[test]
    fn requests_reach_the_plugin() {
        let (running, received) = start(
            "$line = [Console]::In.ReadLine(); \
             if ($line -eq '{\"open\":\"a\"}') { exit 5 } else { exit 6 }",
        );
        running.ask(Request::Open("a".into()));
        assert_eq!(code(&received, LIMIT), Some(5));
    }

    #[test]
    fn one_that_ignores_the_closed_input_is_ended() {
        let (running, received) = start("Write-Output '{\"track\":null}'; Start-Sleep 60; exit 7");
        assert!(matches!(received.recv_timeout(LIMIT), Ok(Event::Said(_))));
        let stopped = Instant::now();
        drop(running);
        assert_eq!(code(&received, LIMIT), Some(1));
        assert!(stopped.elapsed() >= GRACE);
    }

    #[test]
    fn missing_file_and_early_end_are_told() {
        let (sender, received) = mpsc::channel();
        let command = hidden(r"C:\Skimado-no-such-dir\plugin.exe".into());
        let _running = Running::start(command, move |event| {
            let _ = sender.send(event);
        })
        .unwrap();
        let ended = received.recv_timeout(LIMIT);
        let Ok(Event::Ended(Err(error))) = ended else {
            panic!("起動できた");
        };
        assert_eq!(error.kind(), io::ErrorKind::NotFound);

        let (_running, received) = start("exit 3");
        assert_eq!(code(&received, LIMIT), Some(3));
    }
}
