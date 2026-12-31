# Microsoft Store に載せる文（下書き）

「ソースコードを公開しています」は、GitHub を先に公開する決まりなので書いている。順番が変わったら外す。

Partner Center の欄ごとに書く。文を変えたら、アプリの動きと合っているかを確かめる。

[英語](listing.en.md)と[中国語](listing.zh-CN.md)の文は、別のファイルにある。日本語を直したら、そちらも直す。

## 製品名

Skimado

## 短い説明（270 字まで）

Skimado（スキマド）は、サブモニターの端に置く、ドックとウィジェットです。アプリのボタン、再生中の曲、音量、時計、予定、PC の様子を、横目で見て、指やマウスで操作できます。ドックに触っても、入力中のウィンドウは手前のままです。

## 説明

Skimado（スキマド）は、サブモニターの端に置く、Windows 11 用のドックとウィジェットです。タッチ対応のサブモニターに向けて作りました。マウスでも使えます。

■ 触っても、手が止まらない
ドックはフォーカスを受け取りません。ボタンを押しても、ページをスワイプしても、文字を打っているウィンドウが手前のままです。アプリやファイル、Web ページを開くボタンでは、開いたものが手前に出ます。

■ ちらっと見て、すぐ戻れる
左右にスワイプするとページが変わり、上へスワイプするとダッシュボードが開きます。最大化したウィンドウとは重なりません。同じモニターでゲームや動画を全画面にすると、後ろへ下がります。

■ 置けるもの
・アプリ、ファイル、Web ページを開くボタン。ショートカットキーも送れます
・再生中の曲と、アプリごとの音量
・時計、タイマー、カレンダー、予定
・マイク、モニター輝度、画像
・CPU、GPU、メモリなどのリソース
・AI エージェントの状態と使用量

■ 自分の画面に合わせる
テーマは15種類です。壁紙が透ける「ガラス」もあります。タイルは、見本の上でドラッグして並べます。変えるとすぐに反映し、「元に戻す」で戻せます。

■ 無料で、広告もありません
Skimado が使い方の記録を集めて送ることはありません。ソースコードを公開しています。

【お使いになる前に】
・画面の言葉は、日本語、英語、中国語（簡体字）です。英語と中国語は AI で訳しました。
・モニターが2台以上ある PC に向いています。1台だけのときは、設定画面の「表示モニター」で「メインモニター」を選ぶと、ドックが出ます。
・予定は、Google カレンダーの非公開 URL（iCal 形式）を登録すると出ます。変更が届くまで、数時間かかることがあります。
・モニター輝度は、DDC/CI に対応した外付けのモニターで使えます。
・AI エージェントと使用量は、Claude Code、Codex、Orca、T3 Code を別に入れて使っている場合に出ます。
・Amazon Music の曲名を補う追加機能には、Windows の通知を読む許可が要ります。
・管理者として動いているアプリには、キーを送れません。

各製品の名前は、それぞれの会社の商標または登録商標です。Skimado は、各社が提供や承認をしたものではありません。

## 製品の機能（1つ 200 字まで）

- ドックに触っても、入力中のウィンドウが手前のまま（開いたアプリは手前に出ます）
- 左右にスワイプしてページを変え、上へスワイプしてダッシュボードを開く
- アプリ、ファイル、Web ページ、ショートカットキーのボタン
- 再生中の曲の操作と、アプリごとの音量
- 時計、タイマー、カレンダー、予定
- マイク、モニター輝度、画像
- CPU、GPU、メモリ、通信、ドライブの表示
- Claude Code や Codex などの、返答待ちと使用量の表示
- 15 種類のテーマと、自分で作るテーマ

## 検索の言葉（7つまで）

スキマド、サブモニター、ドック、ウィジェット、ランチャー、タッチモニター、ダッシュボード

## ロゴ（300×300）

`assets/store/Square150x150Logo.scale-200.png` を使う。

## スクリーンショットの説明（200 字まで）

画像は、言語ごとに `ja`、`en`、`zh-CN` のフォルダーにある。画面を変えたら、3つとも撮り直す。曲、予定、会話、アプリのアイコンは、見本のために作ったもの。

1. `1-pages.png`: ドックの3つのページ。アプリのボタン、再生中の曲、AI エージェント、予定、リソースなどを並べた例です。
2. `2-dashboard.png`: ダッシュボードを開いたところ。テーマは「ガラス（朝）」です。
3. `3-focus.png`: 上の画面で文字を打ちながら、下のサブモニターでドックを使えます。上の画面は説明のための画像です。
4. `4-themes.png`: テーマの例。壁紙が透けるものもあります。
5. `5-settings.png`: 設定画面。左はダッシュボードの並び、右は見た目のページです。

## リンク

- Web サイト: https://www.kuro7983.com/apps/skimado
- サポート: https://www.kuro7983.com/contact
- プライバシーポリシー: https://www.kuro7983.com/apps/skimado/privacy

## 個人情報を扱うか

はい。開発者へは送らないが、予定や通知を PC の中で読むため。

## runFullTrust を使う理由（審査の担当者へ。英語）

Skimado is a Win32 desktop app written in Rust. It needs full trust to reserve screen space as an app bar (SHAppBarMessage), stay on top without taking focus, launch apps chosen by the user, send keyboard shortcuts chosen by the user (SendInput), and control per-app volume (Core Audio). It does not require administrator rights and installs no drivers or services.

## 審査の担当者へ（英語）

The UI follows the display language of Windows: Japanese, Simplified Chinese, or English for all other languages. It can also be changed on the first page of the settings.

Skimado shows a dock at the edge of a secondary monitor. If the PC has only one monitor, the settings window opens instead. To show the dock there, choose "Main monitor" in the "Monitor" row on the first page. The dock then appears at the bottom of the screen.

To quit, right-click the cat icon in the notification area and choose "Quit".

No account is needed. All add-ons are off by default. The userNotificationListener capability is used only by the optional Amazon Music add-on, to find the title and artist of the current song. Notifications are neither stored nor sent anywhere.
