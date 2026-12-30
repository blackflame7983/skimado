<div align="center">

<h1><img src="assets/icon/64.svg" width="64" height="64" alt="画面のすき間から猫がのぞいているアイコン"><br>Skimado</h1>

**触ってもフォーカスを奪わない、サブモニター用のドック**

時計や音量、再生中の曲、予定などをサブモニターの端に並べておく、Windows 11 用の無料アプリです。

<picture>
  <source media="(prefers-reduced-motion: reduce)" srcset="docs/images/hero-still.webp">
  <img src="docs/images/hero.webp" width="100%" alt="上の画面で文字を入力している間に、下のサブモニターで Skimado を指でスワイプし、ダッシュボードを開いて閉じる。文字の入力は途切れない">
</picture>

<sub>下のサブモニターは、実際のアプリを動かして撮影したものです。上の画面は説明用のイメージです。</sub>

</div>

> [!NOTE]
> インストーラーはまだありません。Microsoft Store で配布する予定で、今は[ソースからビルド](#はじめる)すると使えます。

[できること](#できること) · [はじめる](#はじめる) · [プライバシー](#プライバシー) · [今の制限](#今の制限) · [English](#english)

## なぜ作ったか

サブモニターに音楽やチャットを開いていても、見たいのはたいてい一瞬です。それなのに触るたびに手前のウィンドウが切り替わり、作業に戻るひと手間がかかります。

Skimado はサブモニターの端に細いドックを置いて、よく使うボタンと、ちょっと確認したい情報だけを並べます。触っても、作業中のウィンドウは手前のままです。

- **フォーカスを受け取りません。** 押しても、スワイプしても、文字の入力は続けられます。アプリなどを開くボタンを押したときだけは、開いたものが手前に出ます。同じモニターでゲームや動画を全画面にすると、ドックはその後ろに隠れます。
- **最大化したウィンドウと重なりません。** ドックの分の場所を画面に確保するので、最大化してもドックのところで止まります。終了すると元の広さに戻ります。強制終了やクラッシュのあとも戻ることを、実機で繰り返し確認しています。
- **メモリは約 20 MB です。** Rust と [GPUI](https://gpui.rs/) で書いていて、WebView などのブラウザー部品は使っていません。画面を描き直すのは、内容が変わったときだけです。測り方は[軽さ](#軽さ)に書きました。

## できること

### ドック

<img src="docs/images/pages.webp" width="100%" alt="ドックの3つのページ。1つ目はアプリのボタンと再生中の曲と音量と時計、2つ目は AI エージェントと使用量と予定、3つ目はカレンダーと PC のリソースとタイマー">

ドックは何ページかに分けられて、左右のスワイプで切り替わります。上の画像は、3ページ分を縦に並べたものです。置けるタイルは13種類で、大きさ、位置、枚数は自由に決められます。

<details>
<summary><b>タイルの一覧</b></summary>

<br>

| タイル | 表示するもの | 触ったとき |
| --- | --- | --- |
| **ボタン** | アイコンと名前 | アプリ、ファイル、Web ページを開く。キーを送る。ページを移る |
| **再生中の曲** | ジャケット、曲名、歌手、再生位置（アプリが渡すとき） | 前へ、再生と一時停止、次へ、なぞって再生位置を変更 |
| **音量** | 全体と、音を出しているアプリごとの音量 | バーをなぞって調整。アイコンを押して消音 |
| **マイク** | マイクのオンとオフ | 押して切り替え。オンの間は、なぞって音量を調整 |
| **モニター輝度** | モニターごとの明るさ（DDC/CI に対応した外付けのモニター。HDR の間は変わらないものもある） | バーをなぞって調整 |
| **時計** | 時刻、日付、秒 | なし |
| **タイマー** | 残り時間 | 1回押すと始まる |
| **カレンダー** | 今月の日付、日本の祝日、予定のある日の印 | なし |
| **予定** | Google カレンダーのこれからの予定 | なし |
| **画像** | 好きな画像を1枚か、フォルダーの中の画像を順に。模様のように並べることもできる。動く WebP、GIF、PNG、SVG は、動いたまま出る | フォルダーなら、次の画像に進む |
| **リソース** | CPU、GPU、メモリ、VRAM、通信、ドライブ | なし |
| **AI エージェント** | 動いている会話の状態（返答待ち、作業中、完了） | 会話を開く（開けるものだけ） |
| **AI の使用量** | 使った割合とリセットの時刻 | なし |

</details>

### ダッシュボード

<img src="docs/images/dashboard.webp" width="100%" alt="ガラス（朝）のテーマのダッシュボード。カレンダー、タイマー、AI エージェント、使用量、予定、リソースが並び、下にドックが残っている">

ドックを上にスワイプすると、残りの画面全体にダッシュボードが開きます。ドックは同じ場所に残るので、ボタンの位置は変わりません。下にスワイプして閉じると、元のウィンドウがそのままの大きさで出てきます。

### AI エージェントの返答待ち

<p>
<picture>
  <source media="(prefers-reduced-motion: reduce)" srcset="docs/images/agents-still.webp">
  <img src="docs/images/agents.webp" width="100%" alt="AI エージェントのタイル。作業中だった会話が返答待ちになり、色がついて先頭に移る">
</picture>
</p>

Claude Code、Codex、[Orca](https://orca.dev/)、T3 Code で動いている会話を1つの一覧にまとめます。こちらの返事を待っている会話は、色がついて先頭に来ます。Orca と T3 Code の中の会話と、Codex のアプリの会話は、行を押すと開きます。

### AI に並べ替えを頼む

頼む前のドックです。

<img src="docs/images/ai-before.webp" width="100%" alt="アプリのボタン、再生中の曲、音量、時計が並んだドック">

「作業用に並べて。AI の様子とタイマーを前に」と頼むと、こう変わりました。

<img src="docs/images/ai-after.webp" width="100%" alt="AI エージェント、再生中の曲、タイマー、時計が並んだドック">

使うには Claude Code や Codex をつなぎます。「夜の海みたいな色にして」のように、色も頼めます。変わったあとは、ドックに「元に戻す」が出ます。

<img src="docs/images/ai-undo.webp" width="400" alt="「AI が並びを変えました」という表示と「元に戻す」のボタン">

AI が変えられるのは並びと見た目だけです。コマンドを実行するボタン、キーを送るボタン、Web ページを開くボタンは追加できませんし、予定の URL も読めません。この機能は、最初はオフになっています。

### テーマ

<img src="docs/images/themes.webp" width="100%" alt="4種類のテーマ。ガラス（夜）、ガラス（朝）、森、桜">

テーマは15種類あります。「ガラス」は壁紙が透けて見え、「やわらか」はタイルが影で浮いて見えます。色、角の丸み、間隔、フォントを自分で変えて、名前をつけて取っておくこともできます。

<details>
<summary><b>残りの11種類</b></summary>

<br>

<img src="docs/images/themes-more.webp" width="100%" alt="残りのテーマ。やわらか（暗）、やわらか（明）、グレー、ブラック、ネイビー、夕焼け、珈琲、ホワイト、霧、紙、藤">

</details>

### 設定

<img src="docs/images/settings.webp" width="100%" alt="設定画面の「ドック」。上の見本で再生中の曲のタイルを選ぶと、下に大きさや色の設定が出る">

タイルは、設定画面の見本の空いている所をドラッグして追加し、ドラッグで並べ替えます。ファイル、フォルダー、ショートカットを見本に落とすと、開くボタンになります。画像のタイルの上に落とすと、その画像を出します。変えるとすぐドックに反映されるので、保存ボタンはありません。気に入らなければ「元に戻す」で1つずつ戻せます。

設定は1つの TOML ファイルに入っています。エディターで書き換えて保存しても、すぐに反映されます。

## はじめる

### 必要なもの

- Windows 11
- メインのほかにモニターが1台以上（タッチ対応だと便利ですが、マウスでも使えます）
- [Rust](https://rustup.rs/)（必要なバージョンはビルドのときに自動で入ります）
- [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) の「C++ によるデスクトップ開発」

### ビルドして動かす

```powershell
git clone https://github.com/blackflame7983/skimado.git
cd skimado
cargo build --release
.\target\release\skimado.exe
```

起動すると、サブモニターの下端にドックが出ます。タッチ対応のモニターがあれば、そちらに出ます。

設定は、タスクバーの通知領域にある猫のアイコンから開けます。終わるときも、同じところから「終了」を選びます。

<details>
<summary><b>設定ファイルの例</b></summary>

<br>

```toml
version = 1

[dock]
edge = "bottom"                     # bottom / top / left / right
thickness = 240

[look]
colors = "night"                    # 壁紙が透けるテーマ

[[pages]]
id = "main"

[[pages.tiles]]
widget = "button"
pos = [1, 1]                        # 列、行
span = [1, 2]                       # 幅、高さ
label = "メモ帳"
action = { type = "launch", path = 'C:\Windows\System32\notepad.exe' }

[[pages.tiles]]
widget = "button"
pos = [2, 1]
span = [1, 2]
label = "範囲を撮影"
icon = { glyph = "E722" }
action = { type = "keys", keys = "Win+Shift+S" }

[[pages.tiles]]
widget = "media"
pos = [3, 1]
span = [5, 2]
```

書ける項目は、最初に作られる `config.toml` の中の説明と、[設計書の4章](docs/architecture.md#4-設定ファイル)にあります。間違いがあると、ドックに行番号と理由が出ます。直すまでは前の画面のまま動きます。

</details>

<details>
<summary><b>Claude Code や Codex をつなぐ</b></summary>

<br>

1. 設定画面の「追加機能」で「AI からの変更」をオンにします。
2. 出てきた「コマンドをコピー」を押して、ターミナルに貼り付けて実行します。
3. AI の新しい会話で「ドックを作業用に並べて」のように頼みます。

Skimado は [MCP](https://modelcontextprotocol.io/) サーバーとして動きます。ドックに出る「元に戻す」は15秒で消えますが、24時間以内なら設定画面からも戻せます。

</details>

<details>
<summary><b>やめるとき</b></summary>

<br>

1. 自動起動をオンにしていれば、設定画面の「全般」でオフにします。
2. 通知領域のアイコンから「終了」を選びます。
3. AI をつないでいれば、その登録も外します。コマンドは `claude mcp remove skimado` と `codex mcp remove skimado` です。
4. 実行ファイルと、`%APPDATA%\Skimado`、`%LOCALAPPDATA%\Skimado` のフォルダーを削除します。

</details>

## 操作

ドックを画面の下に置いた場合の操作です。上や左右の端にも置けます。

| したいこと | タッチ | マウス |
| --- | --- | --- |
| ページを切り替える | 左右にスワイプ | 左右にドラッグ、またはホイール |
| ダッシュボードを開く、閉じる | 上にスワイプ、下にスワイプ | 上下にドラッグ |
| 音量や再生位置を変える | バーをなぞる | バーをドラッグ |
| ドックの厚さを変える | 縁を 0.5 秒押さえてからドラッグ | 縁をドラッグ |

ダッシュボードはボタンでも開けますし、好きなショートカットキーも割り当てられます。スワイプが要らなければ設定でオフにできます。

## 軽さ

| 項目 | 値 |
| --- | --- |
| メモリ | 約 20 MB（専有ワーキングセット。タスク マネージャーの「メモリ」とほぼ同じ） |
| CPU | 1コアの 2〜3%（16 スレッドの CPU 全体では 0.2% 以下） |
| GPU のメモリ | 約 60 MB |
| 実行ファイル | 約 32 MB（追加機能は別に、1つ 0.4〜1.1 MB） |

2026年12月に、毎日使っているドックを操作せずに測った値です。ほかの作業も動いている PC で測りました。追加機能は別のプログラムなので、この表には入れていません。AI エージェントの状態を読む追加機能は、作業中の会話がある間、これとは別に1コアの約 4% を使います。

測った PC は Windows 11、Ryzen 7 7800X3D、メモリ 32 GB で、画面は 1920×1200、テーマは「ガラス（夜）」です。詳しい条件は[設計書の付録](docs/architecture.md#付録-a-実測の条件)にあります。

## 追加機能

特定の製品にだけ関わる機能は、本体とは別の小さなプログラムに分けています。最初はすべてオフで、オフのものは起動しません。

どの追加機能も、各製品のサインインの情報は読みません。T3 Code だけは、公式のコマンドを使って、1時間で期限が切れる読み取り専用の鍵を作ります。

<details>
<summary><b>追加機能の一覧と、それぞれが読むもの</b></summary>

<br>

| 追加機能 | すること | 読むもの |
| --- | --- | --- |
| **Claude Code** | 会話の状態を出す | 公式コマンド `claude agents` の出力。会話のファイルは更新時刻だけを見る |
| **Codex** | 会話の状態と使用量を出す | 公式コマンド `codex app-server` の出力 |
| **Orca** | 会話の状態と各社の使用量を出す | 公式コマンド `orca` の出力 |
| **T3 Code** | 会話の状態と使用量を出す | この PC で動いている T3 Code の応答 |
| **Amazon Music** | Windows に渡されない曲名とジャケットを補う | Windows の通知と、通知に使われる画像 |

使うために必要なことと、読むものの詳しい説明は、設定画面の「追加機能」にあります。

</details>

## プライバシー

使い方の記録は集めていません。更新の確認や広告のための通信もしません。

| データ | 保存先 |
| --- | --- |
| 設定 | `%APPDATA%\Skimado\config.toml`。この PC の中だけ |
| 予定の URL | 設定ファイルの中に、Windows の機能で暗号化して保存。ほかの PC やほかのユーザーでは元に戻せない |
| 予定の中身 | メモリの中だけ。ファイルには書かない |
| ログ | `%LOCALAPPDATA%\Skimado\`。曲名、予定の題名と場所、AI との会話は書かない。開けなかったものの場所や URL は書く |

外部と通信するのは次の場合だけです。

- **カレンダーを追加するときと、追加したあと。** 登録した URL から予定を読みます。タイルが見えている間は15分おきです。
- **追加機能をオンにしたとき。** 使用量は Codex のコマンド、Orca、T3 Code が各社から取得し、Skimado はその結果だけを受け取ります。
- **「AI からの変更」をオンにしたとき。** AI に見せたページとタイルの並び、タイルの設定、ボタンの名前、テーマ、入っているアプリの名前は、その AI の会社に届きます。

Amazon Music の追加機能には、Windows の通知を読む許可が必要です。この許可にはほかのアプリの通知も含まれますが、曲を探すためだけに使い、保存も送信もしません。

## 今の制限

- 画面の言語は、日本語、英語、中国語（簡体字）です。Windows の表示言語に合わせ、設定画面の「全般」でも選べます。英語と中国語は AI で訳したものです。不自然な所があれば、[Issue](https://github.com/blackflame7983/skimado/issues) で教えてください。
- モニターが1台だけのときは、ドックの代わりに設定画面が開きます。「表示するモニター」で「メインモニター」を選ぶとドックが出ます。
- 管理者として動いているアプリにはキーを送れません。ゲームによっては、送ったキーが無視されることがあります。
- 画面のいちばん端からスワイプすると、Windows のスタートや通知が先に開きます。少し内側から始めてください。
- Google カレンダーは非公開の iCal URL で読みます。変更が届くまで数時間かかることがあります。
- Codex の会話は、許可を待っているときも「作業中」と出ます。
- ターミナルや VS Code で始めた Claude Code と Codex の会話は、行を押しても開けません。
- しっかり使って確かめたのは、14 インチのタッチモニター（1920×1200、拡大率 100%）です。ほかの拡大率や、タッチ対応のモニターがない PC では、まだ十分に試せていません。

## 開発

- [docs/architecture.md](docs/architecture.md)：仕組みと、そう決めた理由。実機で測った結果
- [DESIGN.md](DESIGN.md)：余白、色、文字、動きなど、画面の決まり
- [AGENTS.md](AGENTS.md)：開発で守ることと、フォルダーの役割

変更したら、次の3つを通します。

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

画面は [GPUI](https://gpui.rs/)、設定画面の部品は [gpui-kit](https://github.com/longbridge/gpui-kit) で作っています。Windows の API は [windows-rs](https://github.com/microsoft/windows-rs) から呼んでいます。

## 名前とアイコン

<img src="docs/images/icon.webp" width="100%" alt="5色の背景に置いたアイコン。猫の色が背景の色に変わっている">

Skimado（スキマド）は、「すき間」と「窓」に、ざっと目を通すという意味の英語 skim を重ねた名前です。

アイコンでは、画面とドックのすき間から猫がのぞいています。猫の部分は透けているので、タスクバーの色がそのまま猫の色になります。

## ライセンス

[MIT License](LICENSE) です。使っている部品とそれぞれのライセンスは [THIRD-PARTY-LICENSES.md](THIRD-PARTY-LICENSES.md) にまとめています。

Skimado は個人で作っているアプリで、Microsoft、Google、Amazon、Anthropic、OpenAI など、ここに名前の出る会社とは関係ありません。製品名は各社の商標です。画像に写っているアプリのアイコン、曲、予定、会話は、見本用に作ったものです。

## English

Skimado is a dock and widget board for Windows 11 that sits at the edge of your second screen. You can tap it, swipe it, or open the full dashboard, and the window you are typing in stays in front, because the dock never takes focus. (An app you launch from it does come to the front.) It reserves its own strip of the screen so maximized windows do not overlap it, and gives that space back when it exits.

It is written in Rust with GPUI, has no web view, and uses about 20 MB of memory at rest. It does not collect anything about how you use it. The interface is available in English, Japanese, and Simplified Chinese. There is no installer yet, so you need to [build it from source](#はじめる). MIT licensed.
