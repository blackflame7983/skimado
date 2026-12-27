//! 実行ファイルに、アイコンと製品名を入れる。

fn main() {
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
}
