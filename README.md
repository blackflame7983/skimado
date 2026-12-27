<div align="center">

<img src="assets/icon/64.svg" width="96" height="96" alt="画面のすき間から、猫がのぞいているアイコン">

# Skimado

**手を止めずに、横目でわかる。**

サブモニターの端に常駐する、Windows 11 のドックとウィジェットです。<br>
指で触っても、打ちかけの文字は途切れません。

[できること](#できること) ・ [3つの約束](#3つの約束) ・ [はじめる](#はじめる) ・ [プライバシー](#プライバシー) ・ [今の制限](#今の制限) ・ [English](#english)

<sub>Windows 11 ・ Rust + GPUI ・ MIT License ・ 無料</sub>

<br>

<picture>
  <source media="(prefers-reduced-motion: reduce)" srcset="docs/images/hero-still.webp">
  <img src="docs/images/hero.webp" width="100%" alt="上の画面で文字を打っている間に、下のサブモニターで Skimado を指で払い、ページを変えて、ダッシュボードを開いて閉じる。文字の入力は最後まで途切れない">
</picture>

<sub>下のサブモニターは、実際の画面を動かして撮ったものです。上の画面は、説明のための絵です。</sub>

</div>

<br>

> [!NOTE]
> **インストーラーは準備中です。** Microsoft Store で配る予定です。今は、[ソースからビルド](#はじめる)して使えます。

## なぜ作ったか

サブモニターに音楽やチャットを並べても、見たいのは一瞬だけです。それでも、触るたびに手前のウィンドウが入れ替わり、元の場所へ戻る手間がかかります。

Skimado は、サブモニターの端に細い帯を置きます。よく使うボタンと、ちらっと見たい情報だけを並べます。ドックに触っても、今使っているウィンドウは手前のままです。もっと見たいときは、上へ払うとダッシュボードが開きます。

## 3つの約束

<table>
<tr>
<td width="33%" valign="top">

### 手を止めない

ドックは、フォーカスを受け取りません。タップしても、払っても、文字を打っているウィンドウが手前のままです。アプリなどを開くボタンでは、開いたものが手前に出ます。

同じモニターでゲームや動画を全画面にすると、後ろへ下がって譲ります。

</td>
<td width="33%" valign="top">

### 場所を返す

ドックの分だけ画面を空けるので、最大化したウィンドウと重なりません。終わると、元の広さに戻します。

強制終了やクラッシュのあとも戻ることを、実機で繰り返し確かめています。

</td>
<td width="33%" valign="top">

### 軽く保つ

ブラウザーの部品は使っていません。画面の中身を作り直すのは、変わったときだけです。

メモリは約 20 MB です。[測り方と、ほかの数字](#軽さ)も載せています。

</td>
</tr>
</table>

## できること

### 左右に払うと、次のページ

<img src="docs/images/pages.webp" width="100%" alt="ドックの3つのページ。アプリのボタンと再生中の曲と音量と時計、AI エージェントと使用量と予定、カレンダーと PC のリソースとタイマー">

タイルは10種類です。大きさも、置く場所も、枚数も自由に選べます。

| タイル | 出すもの | 触ると |
| --- | --- | --- |
| **ボタン** | アイコンと名前 | アプリ、ファイル、Web ページを開く。キーを送る。ページを移る |
| **再生中の曲** | ジャケット、曲名、歌手 | 前へ、再生と一時停止、次へ |
| **音量** | 全体と、音を出しているアプリごとの音量 | 帯をなぞって変える。絵を押して消音 |
| **時計** | 時刻、日付、秒 | 見るだけ |
| **タイマー** | 残り時間 | 1回押すだけで始まる |
| **カレンダー** | 今月と、日本の祝日、予定のある日の印 | 見るだけ |
| **予定** | Google カレンダーの、この先の予定 | 見るだけ |
| **リソース** | CPU、GPU、メモリ、VRAM、通信、ドライブ | 見るだけ |
| **AI エージェント** | 動いている会話の、返答待ち、作業中、完了 | 会話を開く（開けるものだけ） |
| **AI の使用量** | 使った割合と、リセットの時刻 | 見るだけ |

### 上へ払うと、ダッシュボード

<img src="docs/images/dashboard.webp" width="100%" alt="ガラス（朝）のテーマのダッシュボード。カレンダー、タイマー、AI エージェント、使用量、予定、リソースが並び、下にドックが残っている">

残りの画面いっぱいに、大きなタイルを広げます。ドックは同じ場所に残るので、ボタンの位置は変わりません。下へ払えば、元のウィンドウが、そのままの大きさで見えます。

### AI の返答待ちに、すぐ気づく

<img src="docs/images/agents.webp" width="100%" alt="AI エージェントのタイル。返答待ちの会話が色つきで先頭に出て、作業中の会話が続く。右に Claude と Codex の使用量">

Claude Code、Codex、[Orca](https://orca.dev/)、T3 Code で動いている会話を、1つの一覧にまとめます。人の返事を待っているものは、いちばん上に色つきで出ます。Orca と T3 Code の中の会話と、Codex のアプリの会話は、行を押すと開きます。

### 並べ替えは、ことばで頼める

<picture>
  <source media="(prefers-reduced-motion: reduce)" srcset="docs/images/ai-still.webp">
  <img src="docs/images/ai.webp" width="100%" alt="「作業用に並べて」「夜の海みたいな色にして」と打つと、ドックの並びと色が変わり、「元に戻す」が出る">
</picture>

Claude Code や Codex をつなぐと、並びと色を頼めます。変わったあとは、ドックに「元に戻す」が出ます。

任せる範囲は、並びと見た目だけです。AI は、コマンドの実行、キーの送信、Web ページを開くボタンを足せません。予定の URL も読めません。初めはオフです。

<sub>ドックの並びと色は、実際に頼んで変えた画面です。上の入力欄は、説明のための絵です。</sub>

### 壁紙に合わせて、着替える

<img src="docs/images/themes.webp" width="100%" alt="10種類のテーマ。ガラス、やわらか、グレー、ブラック、ネイビー、紙、森、桜">

テーマは15種類です。壁紙が透ける「ガラス」と、影で浮かせる「やわらか」もあります。色、角の丸み、間隔、フォントを変えて、自分のテーマとして取っておけます。

### 設定は、触りながら決める

<img src="docs/images/settings.webp" width="100%" alt="設定画面。左はドックの並びの見本、右はテーマの一覧">

タイルは、見本の上で引っぱって並べます。変えるとすぐにドックへ反映するので、保存ボタンはありません。違ったら、「元に戻す」で1つずつ戻せます。

設定は、1つの TOML ファイルです。エディターで書き換えても、保存した瞬間に反映します。

## 操作

ドックを画面の下に置いたときの操作です。上と左右の端にも置けます。

| したいこと | 指 | マウス |
| --- | --- | --- |
| ページを変える | 左右に払う | 左右に引っぱる、ホイールを回す |
| ダッシュボードを開く、閉じる | 上に払う、下に払う | 上下に引っぱる |
| 音量を変える | 帯をなぞる | 帯を引っぱる |
| ドックの厚さを変える | 縁を 0.5 秒押さえてから引く | 縁を引っぱる |

ダッシュボードは、ボタンでも開けます。好きなホットキーも決められます。払う操作が要らなければ、設定で切れます。

## 軽さ

| 測ったもの | 値 |
| --- | --- |
| メモリ | 約 20 MB（専有ワーキングセット。タスク マネージャーの「メモリ」とほぼ同じ） |
| CPU | 1コアの 2〜3%。16 スレッドの CPU 全体では、0.2% 以下 |
| GPU のメモリ | 約 60 MB |
| 実行ファイル | 約 32 MB。ほかに、追加機能が1つ 0.4〜1.1 MB |

<sub>2026年12月に、Windows 11、Ryzen 7 7800X3D、メモリ 32 GB の PC で、毎日使っているドックを、触らずに測りました。ほかの作業も動いている間の値です。画面は 1920×1200、テーマは「ガラス（夜）」です。別のプログラムとして動く追加機能は、含んでいません。AI エージェントを読むものは、作業中の会話がある間、ほかに1コアの約 4% を使います。測り方は<a href="docs/architecture.md#付録-a-実測の条件">設計書の付録</a>にあります。</sub>

## 追加機能

特定の製品だけに関わる機能は、本体と別の小さなプログラムにしています。初めはすべてオフで、オフのものは起動しません。

| 追加機能 | すること | 読むもの |
| --- | --- | --- |
| **Claude Code** | 会話の状態を出す | 公式のコマンド `claude agents` の答え。会話のファイルは、更新の時刻だけを見る |
| **Codex** | 会話の状態と使用量を出す | 公式のコマンド `codex app-server` の答え |
| **Orca** | 会話の状態と、各社の使用量を出す | 公式のコマンド `orca` の答え |
| **T3 Code** | 会話の状態と使用量を出す | この PC で動いている T3 Code の答え |
| **Amazon Music** | Windows に渡されない曲名とジャケットを補う | Windows の通知と、通知のための画像 |

どれも、各製品のサインインの情報は読みません。T3 Code だけは、公式のコマンドで、読み取りだけの鍵を期限1時間で作ります。必要なことと、読むものの詳しい説明は、設定画面の「追加機能」にあります。

## プライバシー

**Skimado は、使い方の記録を集めません。** 更新の確認や、広告のための通信もありません。

| もの | 置き場所と、送り先 |
| --- | --- |
| 設定 | `%APPDATA%\Skimado\config.toml`。この PC の中だけ |
| 予定の URL | 設定の中に、Windows の機能で暗号化して書く。ほかの PC やほかのユーザーでは戻せない |
| 予定の中身 | メモリの中だけ。ファイルには書かない |
| ログ | `%LOCALAPPDATA%\Skimado\`。曲名、予定の題名と場所、AI との会話は書かない。開けなかったものの場所や URL は書く |

外と通信するのは、次のときだけです。

- **カレンダーを足すとき、足したあと。** 決めた URL から、予定を読みます。タイルが見えている間は、15 分おきです。
- **追加機能をオンにしたとき。** 使用量は、Codex のコマンド、Orca、T3 Code が、各社から取ってきます。Skimado は、その答えだけを受け取ります。
- **AI からの変更をオンにしたとき。** AI に見せたページとタイルの並び、タイルの設定、ボタンの名前、テーマ、入っているアプリの名前は、その AI の会社に届きます。

Amazon Music の追加機能には、Windows の通知を読む許可が要ります。この許可は、ほかのアプリの通知も含みます。曲を探すためだけに使い、保存も送信もしません。

## はじめる

### 必要なもの

- Windows 11
- メインのほかに、モニターが1台以上。タッチに対応していると便利ですが、マウスでも使えます
- [Rust](https://rustup.rs/)。使う版は、ビルドのときに自動で入ります
- [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) の「C++ によるデスクトップ開発」

### ビルドして動かす

```powershell
git clone https://github.com/blackflame7983/skimado.git
cd skimado
cargo build --release
.\target\release\skimado.exe
```

サブモニターの下の端に、ドックが出ます。タッチに対応したモニターがあれば、それを選びます。

タスクバーの通知領域にある猫のアイコンから、設定を開けます。終わるときも、そこから「終了」を選びます。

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

書けるものは、最初に書き出される `config.toml` の説明と、[設計書の4章](docs/architecture.md#4-設定ファイル)にあります。誤りがあれば、ドックに行番号と理由が出ます。直すまで、前の画面のまま動きます。

</details>

<details>
<summary><b>Claude Code や Codex をつなぐ</b></summary>

<br>

1. 設定画面の「追加機能」で、「AI からの変更」をオンにします。
2. 出てきた「コマンドをコピー」を押し、ターミナルに貼り付けて実行します。
3. AI の新しい会話で、「ドックを作業用に並べて」のように頼みます。

Skimado は、[MCP](https://modelcontextprotocol.io/) のサーバーとして答えます。ドックに出る「元に戻す」は 15 秒で消えますが、24 時間以内のものは、設定画面からも戻せます。

</details>

<details>
<summary><b>やめるとき</b></summary>

<br>

1. 自動起動をオンにしていれば、設定画面の「全般」でオフにします。
2. 通知領域のアイコンから「終了」を選びます。
3. AI をつないでいれば、その登録も外します。`claude mcp remove skimado`、`codex mcp remove skimado` です。
4. 実行ファイルと、`%APPDATA%\Skimado`、`%LOCALAPPDATA%\Skimado` のフォルダーを消します。

</details>

## 今の制限

- 画面の言葉は、日本語だけです。
- モニターが1台だけのときは、ドックの代わりに設定画面が開きます。「表示するモニター」で「メインモニター」を選ぶと、ドックが出ます。
- 管理者として動いているアプリには、キーを送れません。ゲームは、送られたキーを無視することがあります。
- 画面のいちばん端から払うと、Windows のスタートや通知が先に開きます。少し内側から払ってください。
- Google カレンダーは、非公開の iCal の URL で読みます。変更が届くまで、数時間かかることがあります。
- Codex の会話は、許可を待っているときも「作業中」と出ます。
- 端末や VS Code で始めた Claude Code と Codex の会話は、行を押しても開けません。
- 使い込んで確かめたのは、14 インチのタッチモニター（1920×1200、拡大率 100%）です。ほかの拡大率と、タッチのないモニターだけの PC では、まだ十分に試していません。

## 開発する

| 読むもの | 書いてあること |
| --- | --- |
| [docs/architecture.md](docs/architecture.md) | しくみと、そう決めた理由。実機で測った結果 |
| [DESIGN.md](DESIGN.md) | 画面の決まり。余白、色、文字、動き |
| [AGENTS.md](AGENTS.md) | 守ることと、フォルダーの役割 |

変更したら、次の3つを通します。

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

画面は [GPUI](https://gpui.rs/)、設定画面の部品は [gpui-kit](https://github.com/longbridge/gpui-kit) で作っています。Windows の API は [windows-rs](https://github.com/microsoft/windows-rs) で呼びます。

## 名前とアイコン

<img src="docs/images/icon.webp" width="100%" alt="6色の背景に置いたアイコン。猫の色が、背景の色に変わっている">

**Skimado（スキマド）** は、「すき間」と「窓」、そして、さっと目を通すという意味の英語 skim を合わせた名前です。

画面とドックのすき間から、猫がのぞいています。猫の所は透けているので、タスクバーの色が、そのまま猫の色になります。

## ライセンス

[MIT License](LICENSE) です。使っている部品と、それぞれのライセンスは [THIRD-PARTY-LICENSES.md](THIRD-PARTY-LICENSES.md) にあります。

Skimado は個人が作っているもので、Microsoft、Google、Amazon、Anthropic、OpenAI など、ここに名前の出る会社とは関係ありません。製品の名前は、それぞれの会社の商標です。画面の絵に出るアプリのアイコン、曲、予定、会話は、見本のために作ったものです。

## English

Skimado is a quiet dock and widget board for Windows 11 that lives at the edge of your second screen. Tap it, swipe it, or open the full dashboard: the window you are typing in stays in front, because the dock never takes focus. (An app you launch from it does come to the front.) It reserves its own strip of the screen so maximized windows do not overlap it, and gives that space back when it exits.

It is written in Rust with GPUI, has no web view, and uses about 20 MB of memory at rest. Nothing about how you use it is collected. The interface is in Japanese only for now, and there is no installer yet, so you need to [build it from source](#はじめる). MIT licensed.
