# Skimado

タッチ対応サブモニターに常駐する、Windows 11 用のドック兼ウィジェットアプリです。Rust と GPUI で書きます。設計と判断の理由は [docs/architecture.md](docs/architecture.md) に、画面の決まりは [DESIGN.md](DESIGN.md) にあります。画面を足すか直すときは、先に `DESIGN.md` を読みます。利用者が読む文の言葉は、`DESIGN.md` の用語の表にそろえます。

## 絶対に守ること

- WebView2 やブラウザエンジンを入れない。
- ドックはフォーカスを奪わない。ウィンドウを前面化する API を呼ばない。例外は、トレイのメニューを開くときに、見えない専用のウィンドウを前面にすることだけ。設定画面は別のプロセスのふつうのウィンドウなので、利用者が開いたときは前面に出してよい。
- 予約した作業領域は、どの終わり方でも必ず解放する。
- メイン画面には日常的に触る操作だけを、グリッドにそろえて置く。設定や編集は別の画面に分ける。

## ディレクトリの責務

| 場所 | 責務 |
| --- | --- |
| `src/platform/` | Win32 と WinRT。`unsafe` を書けるのは、ここと `tests/` の実機テストだけ |
| `src/ui/` | GPUI の描画。`HWND` や Win32 の型を持ち込まない |
| `src/widgets/` | 各ウィジェット |
| `src/config/` | 設定の読み込み、検証、書き換え。GPUI と Win32 に依存しない |
| `src/settings/` | 設定画面。別のプロセスで動く。`gpui-kit` を使うのは、ここだけ |
| `locales/` | 画面の文。コードに直に書かず、ここに足して `text::` で使う。足すときは、すべての言語のファイルに足す |
| `src/plugin/` | 追加機能の起動と、届いたデータの受け取り |
| `plugins/` | 追加機能。必要な人だけがオンにする、別のプログラム。ドックに渡すのはデータだけで、画面は描かない |

Win32 に渡す座標は物理ピクセル、GPUI の中は論理ピクセルです。

## 実装後に必ず通す検証

```sh
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test
```

ウィンドウ、AppBar、タッチ、フォーカスを変えたときは、実機でも動作を確かめます。確かめていない点は、そう報告します。

## 版

`年.月.その月の何回目か`（例: `2027.1.0`）。`Cargo.toml` の `[workspace.package]` だけを書き換えます。決まりは [docs/architecture.md](docs/architecture.md) の 5.6 にあります。

## 依存クレート

- 足すか版を上げたら、`cargo test --test licenses -- --ignored` で `THIRD-PARTY-LICENSES.md` を作り直す。
- `gpui` と `gpui_platform` は同じ版に完全固定する。`windows` は GPUI が使う版に合わせる。
- UI 部品は `gpui-kit`（longbridge）を使う。1文字違いの `gpuikit` は GPUI の版が合わないので入れない。
