//! AI が書き換える前の設定を、取っておく。元に戻すときに使う。
//!
//! AI は別のプロセスから書くので、ドックと設定画面は、設定ファイルの隣に置いた控えを読む。

use crate::text;

use std::{
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use super::{
    Config, ConfigError, parse,
    watch::{exclusively, folder, read, replace},
};

/// これより間を空けずに続けて書いたものは、1つの頼みでしたことにして、まとめて戻す。
const PAUSE: Duration = Duration::from_secs(3 * 60);

/// 書いてからこれだけの間は、たった今のこととして知らせる。
const FRESH: Duration = Duration::from_secs(10);

/// これより前のものは、もう戻さない。覚えていない変更まで、戻してしまう。
const KEPT: Duration = Duration::from_secs(24 * 60 * 60);

/// 取っておく数。
const LIMIT: usize = 20;

/// AI が変えたところ。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Touched {
    /// ページとタイル。
    Layout,
    /// 色や質感。
    Look,
}

/// 続けて書き換えたひとまとまり。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Burst {
    pub count: usize,
    /// 並びを変えたか。
    pub layout: bool,
    /// 見た目を変えたか。
    pub look: bool,
}

#[derive(Debug, Serialize, Deserialize)]
struct Trace {
    /// 最後に書いた中身。今の中身と違えば、そのあとで、ほかの何かが変わっている。
    after: String,
    /// 新しいものほど後ろ。
    steps: Vec<Step>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Step {
    /// 書き換える前の中身。
    before: String,
    /// 書いた時刻。UNIX 時間の秒。
    at: u64,
    touched: Touched,
}

impl Trace {
    /// 今の中身が `text` の設定ファイル `path` の控え。AI が書いたままでなければ `None`。
    fn read(path: &Path, text: &str) -> Option<Self> {
        // 控えがないか壊れていれば、戻すものがないのと同じ。
        let trace: Self = serde_json::from_slice(&fs::read(file(path)).ok()?).ok()?;
        (trace.after == text && !trace.steps.is_empty()).then_some(trace)
    }

    /// 古いものを捨てる。続けて書いているものの、最初の1つは残す。捨てると、始める前に戻せなくなる。
    fn shorten(&mut self) {
        while self.steps.len() > LIMIT {
            let oldest = usize::from(self.burst() == 0);
            self.steps.remove(oldest);
        }
    }

    /// 最後のものと続けて書いたうちの、最初のものの番号。
    fn burst(&self) -> usize {
        let pairs = self.steps.windows(2).rev();
        let close =
            pairs.take_while(|pair| pair[1].at.saturating_sub(pair[0].at) <= PAUSE.as_secs());
        self.steps.len() - 1 - close.count()
    }
}

/// 設定ファイル `path` の、控えのファイル。
fn file(path: &Path) -> PathBuf {
    path.with_extension("ai-undo.json")
}

fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.unwrap_or_default().as_secs()
}

/// 設定ファイル `path` の中身を、`before` から `after` にする。`before` は、控えに取っておく。
pub fn rewrite(
    path: &Path,
    before: &str,
    after: &str,
    touched: Touched,
) -> Result<(), ConfigError> {
    rewrite_at(now(), path, before, after, touched)
}

fn rewrite_at(
    now: u64,
    path: &Path,
    before: &str,
    after: &str,
    touched: Touched,
) -> Result<(), ConfigError> {
    exclusively(path, || put(now, path, before, after, touched))
}

fn put(
    now: u64,
    path: &Path,
    before: &str,
    after: &str,
    touched: Touched,
) -> Result<(), ConfigError> {
    let failed = |error: io::Error| ConfigError::new(text::config::write_failed(&error));
    if read(path).map_err(failed)? != before {
        return Err(ConfigError::new(text::config::changed_since_read()));
    }
    let mut steps = Trace::read(path, before).map_or_else(Vec::new, |trace| trace.steps);
    steps.push(Step {
        before: before.into(),
        at: now,
        touched,
    });
    let after = after.to_owned();
    let mut trace = Trace { after, steps };
    trace.shorten();
    // 先に書く。設定が変わったのを見たドックが、すぐに読む。
    store(path, &trace).map_err(failed)?;
    replace(path, &trace.after).map_err(failed)
}

fn store(path: &Path, trace: &Trace) -> io::Result<()> {
    let text = serde_json::to_string(trace)?;
    replace(&file(path), &text)
}

/// AI が最後に書き換えたところを、元に戻す。`whole` なら、続けて書いたものを、まとめて戻す。
pub fn undo(path: &Path, whole: bool) -> Result<Config, ConfigError> {
    exclusively(path, || take_back(path, whole))
}

fn take_back(path: &Path, whole: bool) -> Result<Config, ConfigError> {
    let failed = |error: io::Error| ConfigError::new(text::config::undo_failed(&error));
    let text = read(path).map_err(failed)?;
    let Some(mut trace) = Trace::read(path, &text) else {
        return Err(ConfigError::new(text::config::undo_too_late()));
    };
    let first = match whole {
        true => trace.burst(),
        false => trace.steps.len() - 1,
    };
    let undone = trace.steps.split_off(first);
    trace.after = undone.into_iter().next().map_or(text, |step| step.before);
    let config = parse(&trace.after, folder(path))?;
    replace(path, &trace.after).map_err(failed)?;
    // 書けなくても、設定はもう戻っている。
    let _ = store(path, &trace);
    Ok(config)
}

/// 設定ファイル `path` を AI がたった今書いたところなら、続けて書いた分。
pub fn just_now(path: &Path) -> Option<Burst> {
    let trace = Trace::read(path, &read(path).ok()?)?;
    let last = trace.steps.last()?;
    let steps = &trace.steps[trace.burst()..];
    let has = |touched| steps.iter().any(|step| step.touched == touched);
    (now().abs_diff(last.at) <= FRESH.as_secs()).then(|| Burst {
        count: steps.len(),
        layout: has(Touched::Layout),
        look: has(Touched::Look),
    })
}

/// 今の `text` になるまでに、AI が書き換えてきた中身。古い順。
pub fn befores(path: &Path, text: &str) -> Vec<String> {
    let steps = Trace::read(path, text).map_or_else(Vec::new, |trace| trace.steps);
    let is_old = |step: &Step| now().saturating_sub(step.at) > KEPT.as_secs();
    let steps = steps.into_iter().skip_while(is_old);
    steps.map(|step| step.before).collect()
}

/// `history` は、今の `text` になる前の中身。`last` は、そのあとで最後に知っていた中身。
///
/// `last` から `text` までを AI が書いたのなら、その途中を `history` に足す。ほかの何かが変えていれば、
/// 続けて戻すことはできないので、AI の分だけにする。
pub fn extend(history: &mut Vec<String>, last: Option<&str>, path: &Path, text: &str) {
    let befores = befores(path, text);
    let known = last.and_then(|last| befores.iter().position(|before| before == last));
    if known.is_none() {
        history.clear();
    }
    history.extend(befores.into_iter().skip(known.unwrap_or(0)));
}

#[cfg(test)]
mod tests {
    use std::thread;

    use super::*;
    use crate::test_dir::TestDir;

    /// 厚さだけが違う設定。
    fn text(thickness: u32) -> String {
        format!("version = 1\n[dock]\nthickness = {thickness}\n[[pages]]\nid = \"main\"\n")
    }

    struct Saved {
        path: PathBuf,
        _dir: TestDir,
    }

    impl Saved {
        fn new(name: &str) -> Self {
            let dir = TestDir::new(name);
            let path = dir.path().join("config.toml");
            fs::write(&path, text(200)).unwrap();
            Self { path, _dir: dir }
        }

        /// `now` に、AI が厚さを変える。
        fn change(&self, now: u64, from: u32, to: u32) -> Result<(), ConfigError> {
            rewrite_at(now, &self.path, &text(from), &text(to), Touched::Layout)
        }

        fn thickness(&self) -> u32 {
            let text = read(&self.path).unwrap();
            parse(&text, folder(&self.path)).unwrap().dock.thickness
        }
    }

    #[test]
    fn changes_made_in_a_row_are_undone_together() {
        let saved = Saved::new("trace-burst");
        saved.change(1000, 200, 210).unwrap();
        saved.change(2000, 210, 220).unwrap();
        saved.change(2100, 220, 230).unwrap();
        saved.change(2200, 230, 240).unwrap();
        undo(&saved.path, true).unwrap();
        assert_eq!(saved.thickness(), 210, "間を空けずに書いた3回");
        undo(&saved.path, true).unwrap();
        assert_eq!(saved.thickness(), 200);
        assert!(undo(&saved.path, true).is_err(), "もう戻すものがない");
    }

    #[test]
    fn last_change_can_be_undone_alone() {
        let saved = Saved::new("trace-last");
        saved.change(2000, 200, 210).unwrap();
        saved.change(2001, 210, 220).unwrap();
        undo(&saved.path, false).unwrap();
        assert_eq!(saved.thickness(), 210);
        saved.change(2002, 210, 230).unwrap();
        undo(&saved.path, true).unwrap();
        assert_eq!(saved.thickness(), 200, "戻したあとの変更も、同じまとまり");
    }

    #[test]
    fn nothing_is_overwritten_when_something_else_has_changed() {
        let saved = Saved::new("trace-other");
        assert!(saved.change(1000, 210, 220).is_err(), "今と違う中身から");
        saved.change(1000, 200, 210).unwrap();
        fs::write(&saved.path, text(300)).unwrap();
        assert!(undo(&saved.path, true).is_err());
        assert_eq!(saved.thickness(), 300);
        assert_eq!(just_now(&saved.path), None);
    }

    #[test]
    fn only_fresh_changes_are_announced() {
        let saved = Saved::new("trace-fresh");
        assert_eq!(just_now(&saved.path), None, "控えがない");
        saved.change(now() - 60, 200, 210).unwrap();
        assert_eq!(just_now(&saved.path), None);
        saved.change(now(), 210, 220).unwrap();
        let burst = Burst {
            count: 2,
            layout: true,
            look: false,
        };
        assert_eq!(just_now(&saved.path), Some(burst));
    }

    #[test]
    fn history_grows_only_by_what_the_ai_wrote() {
        let saved = Saved::new("trace-history");
        let grown = |history: &[u32], last: Option<u32>| {
            let mut history: Vec<_> = history.iter().copied().map(text).collect();
            let last = last.map(text);
            let now = fs::read_to_string(&saved.path).unwrap();
            extend(&mut history, last.as_deref(), &saved.path, &now);
            history
        };
        assert!(grown(&[100], Some(150)).is_empty(), "AI は書いていない");
        saved.change(now() - KEPT.as_secs() * 2, 200, 205).unwrap();
        saved.change(now() - 1, 205, 210).unwrap();
        saved.change(now(), 210, 220).unwrap();
        let texts = |list: &[u32]| list.iter().copied().map(text).collect::<Vec<_>>();
        assert_eq!(grown(&[100], Some(205)), texts(&[100, 205, 210]));
        assert_eq!(grown(&[100, 205], Some(210)), texts(&[100, 205, 210]));
        assert_eq!(grown(&[100], Some(150)), texts(&[205, 210]));
        assert_eq!(grown(&[], None), texts(&[205, 210]), "開いたとき");
    }

    #[test]
    fn only_so_many_steps_are_kept() {
        let saved = Saved::new("trace-limit");
        for step in 0..30 {
            saved.change(now(), 200 + step, 201 + step).unwrap();
        }
        assert_eq!(befores(&saved.path, &text(230)).len(), LIMIT);
        undo(&saved.path, true).unwrap();
        assert_eq!(saved.thickness(), 200, "続けて書いたものは、始める前に戻る");
    }

    #[test]
    fn writers_wait_for_each_other() {
        let saved = Saved::new("trace-together");
        let (writers, times) = (4, 15);
        thread::scope(|scope| {
            for _ in 0..writers {
                scope.spawn(|| {
                    let mut left = times;
                    while left > 0 {
                        let now = saved.thickness();
                        // 読んでから書くまでに、ほかが書いていたら断られるので、読み直す。
                        left -= u32::from(saved.change(1000, now, now + 1).is_ok());
                    }
                });
            }
        });
        assert_eq!(saved.thickness(), 200 + writers * times);
        undo(&saved.path, true).unwrap();
        assert_eq!(saved.thickness(), 200);
    }
}
