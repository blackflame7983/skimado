//! ボタンに描ける絵の一覧。

/// Segoe Fluent Icons の文字。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Symbol {
    pub glyph: char,
    pub name: &'static str,
    /// 探すときの、別の言葉。空白で区切る。
    pub words: &'static str,
}

const fn symbol(glyph: char, name: &'static str, words: &'static str) -> Symbol {
    Symbol { glyph, name, words }
}

/// 種類ごとの見出しと、絵。
pub const SYMBOLS: [(&str, &[Symbol]); 7] = [
    (
        "音と再生",
        &[
            symbol('\u{E768}', "再生", "スタート play"),
            symbol('\u{E769}', "一時停止", "ポーズ pause"),
            symbol('\u{E71A}', "停止", "ストップ stop"),
            symbol('\u{E892}', "前へ", "前の曲 戻る previous"),
            symbol('\u{E893}', "次へ", "次の曲 スキップ next"),
            symbol('\u{EB9E}', "巻き戻し", "早戻し rewind"),
            symbol('\u{EB9D}', "早送り", "fast forward"),
            symbol('\u{E8B1}', "シャッフル", "ランダム shuffle"),
            symbol('\u{E8EE}', "繰り返し", "リピート ループ repeat"),
            symbol('\u{E767}', "音量", "音 スピーカー ボリューム volume"),
            symbol('\u{E74F}', "ミュート", "消音 音量 スピーカー オフ mute"),
            symbol('\u{E720}', "マイク", "声 録音 mic"),
            symbol('\u{F781}', "マイクをミュート", "消音 オフ mute mic"),
            symbol('\u{E7F6}', "ヘッドホン", "イヤホン 音 headphones"),
            symbol('\u{E95B}', "ヘッドセット", "マイク 通話 headset"),
            symbol('\u{E7F5}', "スピーカー", "音 speaker"),
            symbol('\u{E8D6}', "音楽", "曲 音符 music"),
            symbol('\u{E93C}', "アルバム", "曲 レコード album"),
            symbol(
                '\u{E9E9}',
                "ミキサー",
                "イコライザー 調整 つまみ mixer equalizer",
            ),
            symbol('\u{E7C8}', "録画", "録音 record"),
        ],
    ),
    (
        "映像と配信",
        &[
            symbol('\u{E714}', "ビデオカメラ", "動画 録画 video"),
            symbol('\u{E722}', "カメラ", "写真 撮影 camera"),
            symbol('\u{E8AA}', "ビデオ通話", "動画 会議 video call"),
            symbol('\u{E8B2}', "映画", "動画 フィルム movie"),
            symbol('\u{E786}', "動画", "再生 スライドショー video"),
            symbol(
                '\u{E7F4}',
                "テレビ",
                "モニター 画面 ディスプレイ tv monitor",
            ),
            symbol('\u{EC05}', "配信", "電波 アンテナ 放送 live"),
            symbol('\u{E7B3}', "見る", "目 視聴 表示 view eye"),
            symbol(
                '\u{E931}',
                "範囲を撮影",
                "切り取り スクリーンショット 画面 screenshot",
            ),
            symbol('\u{EB9F}', "画像", "写真 絵 picture"),
            symbol('\u{E8B9}', "写真", "画像 アルバム photo"),
            symbol('\u{E81E}', "レイヤー", "重ねる シーン layer"),
        ],
    ),
    (
        "連絡と人",
        &[
            symbol('\u{E717}', "電話", "通話 かける phone"),
            symbol('\u{E778}', "通話を切る", "電話 終了 hang up"),
            symbol('\u{E8BD}', "メッセージ", "チャット 会話 message chat"),
            symbol('\u{E90A}', "吹き出し", "コメント 会話 チャット comment"),
            symbol('\u{E715}', "メール", "手紙 封筒 mail"),
            symbol('\u{E77B}', "人", "連絡先 ユーザー アカウント person"),
            symbol('\u{E716}', "2人", "連絡先 友だち people"),
            symbol('\u{E902}', "グループ", "人 会議 チーム group"),
            symbol('\u{EA8F}', "通知", "ベル 鈴 知らせ bell"),
            symbol('\u{E789}', "お知らせ", "メガホン 拡声器 宣伝 megaphone"),
            symbol('\u{E72D}', "共有", "送る シェア share"),
            symbol('\u{ED54}', "笑顔", "顔 絵文字 スタンプ smile"),
            symbol('\u{F4AA}', "ステッカー", "スタンプ シール sticker"),
            symbol('\u{E8E1}', "いいね", "高評価 親指 like"),
            symbol('\u{E8E0}', "よくない", "低評価 親指 dislike"),
            symbol('\u{EB51}', "ハート", "好き お気に入り heart"),
            symbol('\u{EB52}', "塗ったハート", "好き お気に入り heart"),
            symbol('\u{E734}', "星", "お気に入り star"),
            symbol('\u{E735}', "塗った星", "お気に入り star"),
        ],
    ),
    (
        "ファイルと編集",
        &[
            symbol('\u{E8B7}', "フォルダー", "書類 folder"),
            symbol('\u{E8A5}', "書類", "ファイル ページ 文書 document"),
            symbol('\u{E70F}', "編集", "鉛筆 書く ペン edit"),
            symbol('\u{E70B}', "メモ", "付箋 ノート note"),
            symbol('\u{E82D}', "本", "辞書 ノート book"),
            symbol('\u{E8FD}', "箇条書き", "一覧 リスト list"),
            symbol(
                '\u{EADF}',
                "チェックリスト",
                "やること タスク todo checklist",
            ),
            symbol('\u{E9F9}', "レポート", "グラフ 表 report"),
            symbol('\u{E74E}', "保存", "フロッピー save"),
            symbol('\u{E74D}', "削除", "ごみ箱 捨てる delete trash"),
            symbol('\u{E8C8}', "コピー", "写す copy"),
            symbol('\u{E77F}', "貼り付け", "ペースト クリップボード paste"),
            symbol('\u{E8C6}', "切り取り", "はさみ カット cut"),
            symbol('\u{E7A7}', "元に戻す", "取り消し undo"),
            symbol('\u{E7A6}', "やり直す", "進める redo"),
            symbol('\u{E721}', "検索", "探す 虫めがね search"),
            symbol('\u{E749}', "印刷", "プリンター print"),
            symbol('\u{E8FE}', "スキャン", "読み取り scan"),
            symbol('\u{E71B}', "リンク", "つなぐ 鎖 link"),
            symbol('\u{E896}', "ダウンロード", "保存 下 download"),
            symbol('\u{E898}', "アップロード", "送る 上 upload"),
            symbol('\u{E718}', "ピン留め", "固定 画びょう pin"),
            symbol('\u{E8EC}', "タグ", "札 値段 ラベル tag"),
            symbol('\u{E790}', "パレット", "色 絵 デザイン color"),
            symbol('\u{E771}', "ブラシ", "筆 絵 ペイント brush"),
            symbol('\u{E8C1}', "翻訳", "言語 英語 日本語 translate"),
        ],
    ),
    (
        "アプリと PC",
        &[
            symbol('\u{E71D}', "すべてのアプリ", "一覧 メニュー apps"),
            symbol('\u{E8EF}', "電卓", "計算 calculator"),
            symbol('\u{E787}', "カレンダー", "予定 日付 calendar"),
            symbol('\u{E823}', "時計", "時刻 時間 clock"),
            symbol('\u{E916}', "ストップウォッチ", "タイマー 時間 timer"),
            symbol('\u{E81C}', "履歴", "最近 時間 history"),
            symbol('\u{E756}', "ターミナル", "コマンド 黒い画面 terminal"),
            symbol('\u{E943}', "コード", "プログラム 開発 code"),
            symbol('\u{EC7A}', "開発の道具", "工具 ドライバー tools"),
            symbol('\u{E90F}', "レンチ", "修理 工具 wrench repair"),
            symbol('\u{E713}', "設定", "歯車 settings"),
            symbol('\u{E7FC}', "ゲーム", "コントローラー game"),
            symbol('\u{EA86}', "拡張機能", "パズル プラグイン puzzle plugin"),
            symbol('\u{E9D9}', "診断", "波形 負荷 パフォーマンス performance"),
            symbol('\u{E950}', "CPU", "チップ メモリ chip"),
            symbol('\u{EDA2}', "ディスク", "ドライブ 保存 disk"),
            symbol('\u{E88E}', "USB メモリ", "ドライブ usb"),
            symbol('\u{E7F8}', "ノート PC", "パソコン laptop"),
            symbol('\u{E977}', "パソコン", "デスクトップ pc computer"),
            symbol('\u{E765}', "キーボード", "入力 打つ keyboard"),
            symbol('\u{E962}', "マウス", "入力 mouse"),
            symbol('\u{E701}', "Wi-Fi", "無線 ネットワーク wifi"),
            symbol('\u{E702}', "Bluetooth", "無線 ブルートゥース"),
            symbol('\u{E72E}', "ロック", "鍵 南京錠 lock"),
            symbol('\u{E785}', "ロックを解除", "鍵 南京錠 unlock"),
            symbol('\u{E8D7}', "鍵", "パスワード キー key"),
            symbol('\u{EA18}', "盾", "守る セキュリティ shield security"),
            symbol('\u{E83F}', "電池", "バッテリー 充電 battery"),
            symbol('\u{E7E8}', "電源", "シャットダウン オフ power"),
            symbol('\u{F3B1}', "出口", "サインアウト ログアウト ドア exit"),
            symbol('\u{E72C}', "更新", "再読み込み 再起動 リロード refresh"),
        ],
    ),
    (
        "ウィンドウと矢印",
        &[
            symbol('\u{E740}', "全画面", "最大 広げる full screen"),
            symbol('\u{E8A7}', "新しいウィンドウ", "開く 別の画面 open"),
            symbol('\u{E7C4}', "タスクビュー", "ウィンドウ 切り替え task view"),
            symbol('\u{E8A9}', "並べて表示", "タイル 一覧 格子 grid"),
            symbol('\u{E700}', "メニュー", "三本線 一覧 menu"),
            symbol('\u{E711}', "閉じる", "ばつ 消す やめる close"),
            symbol('\u{E710}', "追加", "プラス 足す add"),
            symbol('\u{E73E}', "チェック", "完了 はい check"),
            symbol('\u{E72B}', "左", "矢印 戻る left back"),
            symbol('\u{E72A}', "右", "矢印 進む right"),
            symbol('\u{E74A}', "上", "矢印 up"),
            symbol('\u{E74B}', "下", "矢印 down"),
            symbol('\u{E8AB}', "入れ替え", "交換 切り替え 矢印 swap"),
            symbol('\u{E8CB}', "並べ替え", "上下 順番 矢印 sort"),
            symbol('\u{E7AD}', "回転", "回す rotate"),
        ],
    ),
    (
        "場所と暮らし",
        &[
            symbol('\u{E80F}', "ホーム", "家 最初 home"),
            symbol(
                '\u{E774}',
                "ウェブ",
                "地球 ブラウザー インターネット web browser",
            ),
            symbol('\u{E753}', "クラウド", "雲 天気 cloud"),
            symbol('\u{E706}', "太陽", "昼 明るさ 天気 晴れ sun brightness"),
            symbol('\u{E708}', "月", "夜 おやすみ 暗い moon night"),
            symbol('\u{E9CA}', "温度", "天気 暑さ 温度計 temperature"),
            symbol('\u{E82F}', "電球", "照明 明かり ひらめき light"),
            symbol('\u{E945}', "稲妻", "電気 雷 速い lightning"),
            symbol('\u{E707}', "地図", "場所 位置 map"),
            symbol('\u{E804}', "車", "移動 運転 car"),
            symbol('\u{E7C0}', "電車", "移動 駅 train"),
            symbol('\u{E709}', "飛行機", "旅行 移動 airplane"),
            symbol('\u{E7BF}', "買い物", "カート ショッピング cart"),
            symbol('\u{E719}', "ショップ", "買い物 袋 店 shop"),
            symbol('\u{E8C7}', "カード", "支払い お金 クレジット card"),
            symbol('\u{EC32}', "コーヒー", "休憩 カップ カフェ coffee"),
            symbol('\u{E95E}', "健康", "心拍 ハート health"),
            symbol('\u{E7BE}', "学習", "勉強 学校 帽子 study"),
            symbol('\u{E731}', "ビル", "会社 仕事 建物 office"),
            symbol('\u{E7C1}', "旗", "目印 flag"),
            symbol('\u{F272}', "的", "目標 ねらい target"),
            symbol('\u{F4A5}', "きらめき", "新しい 魔法 AI sparkle"),
            symbol('\u{E7BA}', "警告", "注意 三角 warning"),
            symbol('\u{E897}', "質問", "ヘルプ はてな help"),
        ],
    ),
];

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn every_symbol_is_listed_once_under_its_own_name() {
        let all: Vec<_> = SYMBOLS.iter().flat_map(|(_, symbols)| *symbols).collect();
        let glyphs: HashSet<_> = all.iter().map(|symbol| symbol.glyph).collect();
        let names: HashSet<_> = all.iter().map(|symbol| symbol.name).collect();
        assert_eq!(
            (glyphs.len(), names.len()),
            (all.len(), all.len()),
            "番号と名前は重ならない"
        );
    }
}
