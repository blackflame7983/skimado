//! `THIRD-PARTY-LICENSES.md` に、配る実行ファイルに入る部品がすべて載っているかを確かめる。
//!
//! 部品を足すか版を上げたら、`cargo test --test licenses -- --ignored` で作り直す。

use std::{collections::BTreeMap, env, fmt::Write as _, fs, path::Path, process::Command};

use serde_json::Value;

const LIST: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/THIRD-PARTY-LICENSES.md");
const TARGET: &str = "x86_64-pc-windows-msvc";
/// 著作権の行を除いた、MIT License の文。
const MIT: &str = r#"Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE."#;

/// 配る実行ファイルに入る部品。
struct Part {
    name: String,
    version: String,
    license: String,
    /// 部品に付いている、ライセンスの全文。
    texts: Vec<String>,
}

impl Part {
    fn row(&self) -> String {
        format!("| {} | {} | {} |", self.name, self.version, self.license)
    }
}

fn cargo(arguments: &[&str]) -> String {
    let output = Command::new(env!("CARGO"))
        .args(arguments)
        .args(["--locked", "--offline"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

/// 名前の順に並べた部品。ビルドのときだけ使うものは入れない。
fn parts() -> Vec<Part> {
    let metadata = cargo(&[
        "metadata",
        "--format-version=1",
        "--filter-platform",
        TARGET,
    ]);
    let metadata: Value = serde_json::from_str(&metadata).unwrap();
    let packages: BTreeMap<_, _> = metadata["packages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|package| !package["source"].is_null())
        .map(|package| ((text(package, "name"), text(package, "version")), package))
        .collect();
    let tree = cargo(&[
        "tree",
        "--workspace",
        "--target",
        TARGET,
        "--edges=normal,no-proc-macro",
        "--prefix=none",
        "--format={p}",
    ]);
    let mut lines: Vec<_> = tree.lines().filter(|line| !line.is_empty()).collect();
    lines.sort_unstable();
    lines.dedup();
    let key = |line: &str| {
        let mut words = line.split(' ');
        let name = words.next()?.to_owned();
        Some((name, words.next()?.strip_prefix('v')?.to_owned()))
    };
    let mut parts: Vec<_> = lines
        .into_iter()
        .filter_map(|line| packages.get(&key(line)?).copied())
        .map(part)
        .collect();
    parts.sort_by(|a, b| (&a.name, &a.version).cmp(&(&b.name, &b.version)));
    parts.dedup_by(|a, b| (&a.name, &a.version) == (&b.name, &b.version));
    parts
}

fn text(package: &Value, key: &str) -> String {
    package[key].as_str().unwrap_or_default().to_owned()
}

fn part(package: &Value) -> Part {
    let license = text(package, "license");
    let manifest = text(package, "manifest_path");
    let mut files: Vec<_> = fs::read_dir(Path::new(&manifest).parent().unwrap())
        .unwrap()
        .map(|file| file.unwrap().path())
        .filter(|path| path.is_file())
        .map(|path| {
            let name = path.file_name().unwrap().to_string_lossy().to_lowercase();
            (name, path)
        })
        .filter(|(name, _)| {
            let starts = ["license", "licence", "copying", "copyright", "notice"];
            starts.iter().any(|start| name.starts_with(start))
        })
        .collect();
    files.sort();
    // 選べるなら MIT を選ぶ。
    let is_mit = |(name, _): &(String, _)| name.contains("mit");
    if !license.contains("AND") && files.iter().any(is_mit) {
        files.retain(is_mit);
    }
    let read = |(_, path): &(String, _)| {
        let text = String::from_utf8_lossy(&fs::read(path).unwrap()).replace("\r\n", "\n");
        // 部品の文の中の ``` で、囲みが終わらないようにする。
        text.trim().replace("```", "'''")
    };
    let mut texts: Vec<_> = files.iter().map(read).collect();
    // 部品にライセンスのファイルが付いていなければ、`Cargo.toml` の作者から作る。
    if texts.is_empty() && license.contains("MIT") {
        let authors: Vec<_> = package["authors"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|author| author.as_str()?.split(" <").next())
            .collect();
        let holder = match authors.is_empty() {
            true => format!("The {} authors", text(package, "name")),
            false => authors.join(", "),
        };
        texts.push(format!("Copyright (c) {holder}\n\n{MIT}"));
    }
    Part {
        name: text(package, "name"),
        version: text(package, "version"),
        license,
        texts,
    }
}

#[test]
fn list_has_every_part_that_ships() {
    let list = fs::read_to_string(LIST).unwrap().replace("\r\n", "\n");
    let listed: Vec<_> = list
        .lines()
        .filter(|line| line.starts_with("| "))
        .skip(2)
        .collect();
    let rows: Vec<_> = parts().iter().map(Part::row).collect();
    assert_eq!(
        listed, rows,
        "`cargo test --test licenses -- --ignored` で作り直す"
    );
}

#[test]
#[ignore = "一覧を書き直す"]
fn write_the_list() {
    let parts = parts();
    let mut rows = String::new();
    let mut texts: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for part in &parts {
        writeln!(rows, "{}", part.row()).unwrap();
        for text in &part.texts {
            let users = texts.entry(text).or_default();
            users.push(format!("{} {}", part.name, part.version));
        }
    }
    let mut texts: Vec<_> = texts.into_iter().collect();
    texts.sort_by(|a, b| a.1.cmp(&b.1));
    // Apache License の文が付いていない部品は、同じ文なので、名前だけを挙げる。
    let is_bare = |part: &&Part| {
        part.license == "Apache-2.0"
            && !part
                .texts
                .iter()
                .any(|text| text.contains("Apache License"))
    };
    let bare: Vec<_> = parts
        .iter()
        .filter(is_bare)
        .map(|part| part.name.as_str())
        .collect();
    for part in &parts {
        let has_text = !part.texts.is_empty() || is_bare(&part);
        assert!(has_text, "{} の文がない", part.name);
    }

    let mut list = format!(
        "# 使っている部品のライセンス\n\n\
         配る実行ファイルに入る {} 個の部品と、それぞれのライセンスです。\
         `tests/licenses.rs` が作ります。手では直しません。\n\n\
         This file lists the third-party software included in the distributed binaries.\n\n\
         ## 一覧\n\n| 部品 | 版 | ライセンス |\n| --- | --- | --- |\n{rows}\n\
         このほかに、Rust の標準ライブラリ（MIT OR Apache-2.0）が入ります。\n\n\
         ## 全文\n\n### Rust standard library\n\n\
         ```text\nCopyright (c) The Rust Project Contributors\n\n{MIT}\n```\n",
        parts.len()
    );
    if !bare.is_empty() {
        writeln!(
            list,
            "\n{} は Apache License 2.0 で、文は gpui のものと同じです。",
            bare.join("、")
        )
        .unwrap();
    }
    for (text, users) in texts {
        write!(list, "\n### {}\n\n```text\n{text}\n```\n", users.join(", ")).unwrap();
    }
    fs::write(LIST, list).unwrap();
}
