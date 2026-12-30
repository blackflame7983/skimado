//! 実行ファイルに、アイコンと製品名を入れる。画面の文を、`locales/` から Rust の関数にする。

mod text;

use std::{env, fs, path::Path};

const TEXT: &str = "locales/ja.toml";

fn main() {
    println!("cargo::rerun-if-changed=build");
    println!("cargo::rerun-if-changed=assets/skimado.ico");
    let version = [
        concat!("MAJOR=", env!("CARGO_PKG_VERSION_MAJOR")),
        concat!("MINOR=", env!("CARGO_PKG_VERSION_MINOR")),
        concat!("PATCH=", env!("CARGO_PKG_VERSION_PATCH")),
        concat!("VERSION=\"", env!("CARGO_PKG_VERSION"), "\""),
    ];
    embed_resource::compile("assets/skimado.rc", version)
        .manifest_required()
        .expect("アイコンと製品名を入れられません");

    println!("cargo::rerun-if-changed={TEXT}");
    let source = fs::read_to_string(TEXT).expect("画面の文を読めません");
    let code = text::functions(&source).unwrap_or_else(|error| panic!("{TEXT}: {error}"));
    let dir = env::var_os("OUT_DIR").expect("Cargo が渡す");
    fs::write(Path::new(&dir).join("text.rs"), code).expect("画面の文を書けません");
}
