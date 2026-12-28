//! WinHTTP で、カレンダーと天気の本文を取ってくる。同期なので、専用のスレッドから呼ぶ。
//!
//! URL は、戻り値にもログにも出さない。WinHTTP は WinINet と違って、ディスクにキャッシュを残さない。

use std::{
    ffi::c_void,
    ptr, slice,
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::GetLastError,
        Networking::WinHttp::{
            ERROR_WINHTTP_INVALID_URL, ERROR_WINHTTP_TIMEOUT, ERROR_WINHTTP_UNRECOGNIZED_SCHEME,
            URL_COMPONENTS, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_DECOMPRESSION_FLAG_GZIP,
            WINHTTP_DISABLE_COOKIES, WINHTTP_FLAG_SECURE, WINHTTP_INTERNET_SCHEME_HTTP,
            WINHTTP_INTERNET_SCHEME_HTTPS, WINHTTP_OPEN_REQUEST_FLAGS,
            WINHTTP_OPTION_DECOMPRESSION, WINHTTP_OPTION_DISABLE_FEATURE,
            WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP,
            WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle,
            WinHttpConnect, WinHttpCrackUrl, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders,
            WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption,
            WinHttpSetTimeouts,
        },
    },
    core::{Error, HRESULT, PCWSTR, PWSTR, w},
};

/// 取ってくる本文の上限。
///
/// Google の非公開 URL には過去の予定も全部入るので、20 MB では足りないことがある。
pub const MAX_BODY: usize = 50 * 1024 * 1024;

/// 取ってくるのにかける時間の目安。段の切れ目でこれを過ぎていたら、そこでやめる。
/// すでに始まっている段は待つので、最悪は `STEP_TIMEOUT` の分だけ延びる。
const TIMEOUT: Duration = Duration::from_secs(30);

/// JSON の応答の上限。天気も地名の検索も、数 KB で済む。
const MAX_JSON: usize = 1024 * 1024;

/// 1つ1つの段にかける時間。ミリ秒。
const STEP_TIMEOUT: i32 = 10_000;

/// 1回に読むバイト数。
const CHUNK: usize = 64 * 1024;

/// 名乗る名前。利用者の名前も PC の名前も入れない。
const AGENT: PCWSTR = w!("Skimado");

/// 取ってこられなかった理由。URL を含まない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FetchError {
    /// つながらない。
    Unreachable,
    /// 時間切れ。
    Timeout,
    /// サーバーが断った。404 なら、URL が古いかリセットされた。
    Status(u16),
    /// 本文が大きすぎる。
    TooLarge,
    /// URL の形が違うか、本文が求めた形でない。
    Malformed,
}

impl FetchError {
    /// カレンダーを読めなかったときに、利用者に見せる1行。URL を含まない。
    pub fn reason(self) -> String {
        match self {
            Self::Unreachable => "カレンダーのサーバーにつながりません".to_owned(),
            Self::Timeout => "カレンダーのサーバーが時間内に答えませんでした".to_owned(),
            Self::Status(404) => {
                "カレンダーが見つかりません。Google カレンダーで URL をコピーし直してください"
                    .to_owned()
            }
            Self::Status(401 | 403) => {
                "カレンダーを読む許可がありません。Google カレンダーで URL をコピーし直してください"
                    .to_owned()
            }
            Self::Status(code) => format!("カレンダーのサーバーが断りました（{code}）"),
            Self::TooLarge => "カレンダーが大きすぎて読めません".to_owned(),
            Self::Malformed => "URL か、返ってきた中身が、カレンダーの形ではありません".to_owned(),
        }
    }
}

/// `url` から本文を取ってくる。URL は、戻り値にもログにも出さない。
pub fn fetch(url: &str) -> Result<String, FetchError> {
    fetch_within(url, MAX_BODY)
}

/// `url` から、JSON の本文を取ってくる。URL は、戻り値にもログにも出さない。
pub fn fetch_json(url: &str) -> Result<String, FetchError> {
    let body = body_within(url, MAX_JSON)?;
    String::from_utf8(body).map_err(|_| FetchError::Malformed)
}

/// 取ってくる先。URL を、WinHTTP に渡せる形に分けたもの。
///
/// `Debug` を試験のときしか導出しないのは、ログに1行足しただけで URL が漏れないようにするため。
#[cfg_attr(test, derive(Debug, PartialEq, Eq))]
struct Target {
    host: String,
    port: u16,
    /// パスとクエリをつないだもの。`#` から後ろは落とす。
    path: String,
    /// https で話すなら真。
    secure: bool,
}

/// 戻した URL の写しを、どの終わり方でも残さない。
impl Drop for Target {
    fn drop(&mut self) {
        erase_text(&mut self.host);
        erase_text(&mut self.path);
    }
}

/// `url` を分ける。`https` だけを通し、`http` は自分の PC のときだけ通す。
///
/// `webcal://` は、カレンダーの URL の書き方で、中身は `https`。
fn target(url: &str) -> Result<Target, FetchError> {
    const WEBCAL: &str = "webcal://";
    let mut fixed = match url.get(..WEBCAL.len()) {
        Some(head) if head.eq_ignore_ascii_case(WEBCAL) => {
            format!("https://{}", &url[WEBCAL.len()..])
        }
        _ => url.to_owned(),
    };
    let wide = Wide::new(&fixed);
    // UTF-16 に写し終えたので、こちらは残さない。`wide` は Drop が 0 で埋める。
    erase_text(&mut fixed);
    cracked(&wide)
}

/// `WinHttpCrackUrl` で分ける。返るポインターは `wide` の中を指すので、写してから返す。
fn cracked(wide: &Wide) -> Result<Target, FetchError> {
    // 長さ 0 を渡すと、WinHttpCrackUrl は NUL で終わる文字列とみなし、渡していない先を読む。
    if wide.words().is_empty() {
        return Err(FetchError::Malformed);
    }
    let mut parts = URL_COMPONENTS {
        dwStructSize: size_of::<URL_COMPONENTS>() as u32,
        // 長さに -1 を入れた項目は、ポインターと長さが、渡した文字列の中を指して返る。
        dwSchemeLength: u32::MAX,
        dwHostNameLength: u32::MAX,
        dwUrlPathLength: u32::MAX,
        dwExtraInfoLength: u32::MAX,
        ..Default::default()
    };
    // SAFETY: wide は呼び出しの間ずっと生きている。書き込み先はローカル変数。
    unsafe { WinHttpCrackUrl(wide.words(), 0, &mut parts) }.map_err(|_| FetchError::Malformed)?;
    // `lpszExtraInfo` はクエリと `#` から後ろの両方を持つ。`#` から後ろはサーバーに送るものではなく、
    // そのまま渡すと WinHTTP が `%23` に直して要求行に載せてしまう。
    let mut extra = text_of(parts.lpszExtraInfo, parts.dwExtraInfoLength);
    let mut head = text_of(parts.lpszUrlPath, parts.dwUrlPathLength);
    let path = format!("{head}{}", extra.split('#').next().unwrap_or_default());
    erase_text(&mut head);
    erase_text(&mut extra);
    // 誤りで返るときも写しを残さないように、先に Target に入れてから確かめる。
    let found = Target {
        host: text_of(parts.lpszHostName, parts.dwHostNameLength),
        port: parts.nPort,
        path: match path.is_empty() {
            true => "/".to_owned(),
            false => path,
        },
        secure: parts.nScheme == WINHTTP_INTERNET_SCHEME_HTTPS,
    };
    // 自分の PC の中だけは、暗号なしでも通す。試験のため。
    let plain_is_fine = parts.nScheme == WINHTTP_INTERNET_SCHEME_HTTP && is_own_pc(&found.host);
    if found.host.is_empty() || !(found.secure || plain_is_fine) {
        return Err(FetchError::Malformed);
    }
    Ok(found)
}

/// 自分の PC を指すホストか。`WinHttpCrackUrl` は `[::1]` の角かっこを外して返す。
fn is_own_pc(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "::1" | "[::1]") || host.eq_ignore_ascii_case("localhost")
}

/// Win32 に渡す、NUL で終わる UTF-16 の写し。使い終わったら 0 で埋める。
///
/// `HSTRING` を使わないのは、参照を数える不変の文字列で、中身を 0 で埋められないため。
/// WinHTTP は、渡した文字列を呼び出しの中で写すので、返ったあとは捨ててよい。
struct Wide(Vec<u16>);

impl Wide {
    fn new(text: &str) -> Self {
        Self(text.encode_utf16().chain([0]).collect())
    }

    /// NUL を除いた中身。長さで渡す API に使う。
    fn words(&self) -> &[u16] {
        &self.0[..self.0.len() - 1]
    }

    /// NUL で終わる先頭。`self` が生きている間だけ使える。
    fn text(&self) -> PCWSTR {
        PCWSTR(self.0.as_ptr())
    }
}

impl Drop for Wide {
    fn drop(&mut self) {
        erase(&mut self.0);
    }
}

/// 文字の中身を 0 で埋める。
fn erase_text(text: &mut str) {
    // SAFETY: 0 は正しい UTF-8 なので、String の約束を壊さない。
    unsafe { erase(text.as_bytes_mut()) };
}

/// 使い終わった写しを 0 で埋める。読まれないようにするだけで、戻り値はない。
///
/// `protect.rs` の `erase` と同じ。最適化で消されないように、1つずつ volatile で書く。
fn erase<T: Copy + Default>(items: &mut [T]) {
    for item in items {
        // SAFETY: 書き込み先は、借りている1つ分。
        unsafe { ptr::write_volatile(item, T::default()) };
    }
}

/// `WinHttpCrackUrl` が返した、UTF-16 の切れ端を文字にする。
fn text_of(pointer: PWSTR, length: u32) -> String {
    if pointer.is_null() || length == 0 {
        return String::new();
    }
    // SAFETY: WinHttpCrackUrl が返した、渡した文字列の中を指すポインターと、その長さ。
    String::from_utf16_lossy(unsafe { slice::from_raw_parts(pointer.0, length as usize) })
}

/// `fetch` の中身。上限を選べるのは、試験のためだけ。
fn fetch_within(url: &str, max_body: usize) -> Result<String, FetchError> {
    calendar(body_within(url, max_body)?)
}

fn body_within(url: &str, max_body: usize) -> Result<Vec<u8>, FetchError> {
    let target = target(url)?;
    let started = Instant::now();
    let session = session()?;
    let host = Wide::new(&target.host);
    // SAFETY: host は呼び出しの間ずっと生きていて、NUL で終わる。失敗すれば null が返る。
    let connect = Handle::new(unsafe { WinHttpConnect(session.0, host.text(), target.port, 0) })?;
    let request = open_request(&connect, &target)?;
    // クッキーを持たない。要求のハンドルにしか書けない設定。
    set_option(
        &request,
        WINHTTP_OPTION_DISABLE_FEATURE,
        WINHTTP_DISABLE_COOKIES,
    )?;
    // SAFETY: 追加の見出しも本文も送らない。request は呼び出しの間ずっと生きている。
    unsafe { WinHttpSendRequest(request.0, None, None, 0, 0, 0) }.map_err(fault)?;
    in_time(started)?;
    // SAFETY: 予約の引数には null を渡す。request は呼び出しの間ずっと生きている。
    unsafe { WinHttpReceiveResponse(request.0, ptr::null_mut()) }.map_err(fault)?;
    in_time(started)?;
    match status(&request)? {
        200 => body(&request, started, max_body),
        code => Err(FetchError::Status(code)),
    }
}

/// `TIMEOUT` を過ぎていれば `Timeout`。`WinHttpSetTimeouts` は段ごとにしかかからないので、
/// 段の切れ目と、本文を読む繰り返しの中で見る。
fn in_time(started: Instant) -> Result<(), FetchError> {
    match started.elapsed() > TIMEOUT {
        true => Err(FetchError::Timeout),
        false => Ok(()),
    }
}

/// プロキシを自動で決め、gzip を展開し、https から http への転送を禁じたセッション。
///
/// deflate は頼まない。zlib の形で返すサーバー（Open-Meteo）があり、WinHTTP はそれを展開できない。
fn session() -> Result<Handle, FetchError> {
    // SAFETY: AGENT は静的な文字列。自動のプロキシでは、名前と除外の一覧に null を渡す。
    let session = Handle::new(unsafe {
        WinHttpOpen(
            AGENT,
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        )
    })?;
    // SAFETY: ポインターを渡さない。session は呼び出しの間ずっと生きている。
    unsafe {
        WinHttpSetTimeouts(
            session.0,
            STEP_TIMEOUT,
            STEP_TIMEOUT,
            STEP_TIMEOUT,
            STEP_TIMEOUT,
        )
    }
    .map_err(fault)?;
    set_option(
        &session,
        WINHTTP_OPTION_DECOMPRESSION,
        WINHTTP_DECOMPRESSION_FLAG_GZIP,
    )?;
    set_option(
        &session,
        WINHTTP_OPTION_REDIRECT_POLICY,
        WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP,
    )?;
    Ok(session)
}

fn open_request(connect: &Handle, target: &Target) -> Result<Handle, FetchError> {
    let path = Wide::new(&target.path);
    let flags = match target.secure {
        true => WINHTTP_FLAG_SECURE,
        false => WINHTTP_OPEN_REQUEST_FLAGS(0),
    };
    // 受け入れる型。null で終わる並びで渡す。付けないと Accept の見出しが出ず、
    // 型で出し分けるサーバーが HTML を返すことがある。
    let accept = [w!("text/calendar"), w!("*/*"), PCWSTR::null()];
    // SAFETY: path と accept は、どちらも呼び出しの間ずっと生きている。path は NUL で終わる。
    // accept が指す文字列は静的で、並びは null で終わっている。失敗すれば null が返る。
    Handle::new(unsafe {
        WinHttpOpenRequest(
            connect.0,
            w!("GET"),
            path.text(),
            PCWSTR::null(),
            PCWSTR::null(),
            accept.as_ptr(),
            flags,
        )
    })
}

/// 返ってきた状態。HTTP の状態は3桁なので、`u16` に収まる。
fn status(request: &Handle) -> Result<u16, FetchError> {
    let mut code = 0_u32;
    let mut length = size_of::<u32>() as u32;
    // SAFETY: 書き込み先は2つともローカル変数で、length は code の大きさと同じ。
    // FLAG_NUMBER を付けたので、WinHTTP は 4 バイトの数を書く。見出しの名前と番号は使わない。
    unsafe {
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&raw mut code).cast()),
            &mut length,
            ptr::null_mut(),
        )
    }
    .map_err(fault)?;
    Ok(u16::try_from(code).unwrap_or(u16::MAX))
}

/// 本文を読む。`max_body` を超えたら `TooLarge`、`TIMEOUT` を過ぎたら `Timeout`。
fn body(request: &Handle, started: Instant, max_body: usize) -> Result<Vec<u8>, FetchError> {
    let mut body = Vec::new();
    let mut chunk = vec![0_u8; CHUNK];
    loop {
        // WinHttpSetTimeouts は1つ1つの段にしかかからないので、繰り返しの中でも見る。
        if started.elapsed() > TIMEOUT {
            return Err(FetchError::Timeout);
        }
        let mut read = 0_u32;
        // SAFETY: 書き込み先は chunk で、渡す長さと同じ大きさ。read はローカル変数。
        unsafe {
            WinHttpReadData(
                request.0,
                chunk.as_mut_ptr().cast(),
                CHUNK as u32,
                &mut read,
            )
        }
        .map_err(fault)?;
        let read = read as usize;
        if read == 0 {
            return Ok(body);
        }
        if body.len() + read > max_body {
            return Err(FetchError::TooLarge);
        }
        body.extend_from_slice(&chunk[..read]);
    }
}

/// 本文を UTF-8 として読み、カレンダーの形か確かめる。
fn calendar(body: Vec<u8>) -> Result<String, FetchError> {
    let mut text = String::from_utf8(body).map_err(|_| FetchError::Malformed)?;
    // BOM は、読む側が気にしなくていいように、ここで捨てる。
    if text.starts_with('\u{feff}') {
        text.remove(0);
    }
    match text.trim_start().starts_with("BEGIN:VCALENDAR") {
        true => Ok(text),
        false => Err(FetchError::Malformed),
    }
}

/// `u32` ひとつの設定を書き込む。
fn set_option(handle: &Handle, option: u32, value: u32) -> Result<(), FetchError> {
    // SAFETY: value の4バイトは呼び出しの間ずっと生きていて、WinHTTP が待つ大きさと同じ。
    unsafe { WinHttpSetOption(Some(handle.0), option, Some(&value.to_ne_bytes())) }.map_err(fault)
}

/// Win32 の誤りを、利用者に見せる理由に直す。URL は持たない。
fn fault(error: Error) -> FetchError {
    let code = error.code();
    let is = |win32| code == HRESULT::from_win32(win32);
    let reason = if is(ERROR_WINHTTP_TIMEOUT) {
        FetchError::Timeout
    } else if is(ERROR_WINHTTP_INVALID_URL) || is(ERROR_WINHTTP_UNRECOGNIZED_SCHEME) {
        FetchError::Malformed
    } else {
        FetchError::Unreachable
    };
    log::warn!("本文を取ってこられません（{reason:?}）: {error}");
    reason
}

/// WinHTTP のハンドル。どの終わり方でも閉じる。
struct Handle(*mut c_void);

impl Handle {
    /// null は失敗。理由は、直前の Win32 の誤りから読む。
    fn new(handle: *mut c_void) -> Result<Self, FetchError> {
        if !handle.is_null() {
            return Ok(Self(handle));
        }
        // SAFETY: ポインターを渡さない。
        let code = unsafe { GetLastError() }.0;
        Err(fault(Error::from_hresult(HRESULT::from_win32(code))))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: WinHTTP が返したハンドルで、閉じるのはここだけ。
        if let Err(error) = unsafe { WinHttpCloseHandle(self.0) } {
            log::warn!("WinHTTP のハンドルを閉じられません: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io::{Read, Write},
        net::TcpListener,
        sync::mpsc::{self, Receiver},
        thread,
    };

    use super::*;

    #[test]
    fn https_is_split_into_its_parts() {
        assert_eq!(
            target("https://example.com/calendar/basic.ics").unwrap(),
            Target {
                host: "example.com".to_owned(),
                port: 443,
                path: "/calendar/basic.ics".to_owned(),
                secure: true,
            }
        );
    }

    #[test]
    fn webcal_is_read_as_https() {
        for url in [
            "webcal://example.com/basic.ics",
            "WEBCAL://example.com/basic.ics",
        ] {
            assert_eq!(
                target(url).unwrap(),
                target("https://example.com/basic.ics").unwrap(),
                "{url}"
            );
        }
    }

    #[test]
    fn the_query_stays_but_the_fragment_goes() {
        let target = target("https://example.com/ical/x%40y/basic.ics?key=1&a=2#top").unwrap();
        assert_eq!(target.path, "/ical/x%40y/basic.ics?key=1&a=2");
        assert_eq!(target.host, "example.com");
    }

    #[test]
    fn a_port_in_the_url_is_kept() {
        let target = target("https://example.com:8443/basic.ics").unwrap();
        assert_eq!((target.port, target.secure), (8443, true));
    }

    /// Win32 に渡す写しは NUL で終わり、長さで渡すほうには NUL を入れない。
    #[test]
    fn a_wide_copy_ends_with_a_nul() {
        let text = "ab予定";
        let wide = Wide::new(text);
        assert_eq!(wide.words(), text.encode_utf16().collect::<Vec<_>>());
        assert_eq!(wide.0.last(), Some(&0));
        assert!(Wide::new("").words().is_empty());
        let mut bytes = *b"https://x";
        erase(&mut bytes);
        assert_eq!(bytes, [0; 9]);
    }

    #[test]
    fn a_url_without_a_path_asks_for_the_root() {
        assert_eq!(target("https://example.com").unwrap().path, "/");
    }

    #[test]
    fn plain_http_is_only_for_this_pc() {
        for host in ["127.0.0.1", "localhost", "LocalHost", "[::1]"] {
            let target = target(&format!("http://{host}/basic.ics")).unwrap();
            assert_eq!((target.port, target.secure), (80, false), "{host}");
        }
        assert_eq!(
            target("http://127.0.0.1:9000/basic.ics").unwrap().port,
            9000
        );
    }

    #[test]
    fn a_url_we_do_not_talk_to_is_malformed() {
        for url in [
            "http://example.com/basic.ics",
            "http://127.0.0.2/basic.ics",
            "http://localhost.example.com/basic.ics",
            "ftp://example.com/basic.ics",
            "webcal://",
            "file:///C:/basic.ics",
            "example.com/basic.ics",
            "https://",
            "",
            "   ",
        ] {
            assert_eq!(target(url), Err(FetchError::Malformed), "{url}");
        }
    }

    /// 試験のための、1回だけ答えるサーバー。
    struct Server {
        /// 取りにいく URL。`path` を足して使う。
        base: String,
        /// サーバーが受け取った見出し。
        head: Receiver<String>,
    }

    /// `extra` は答えに足す見出し。`\r\n` で終わらせる。
    fn serve(status: &'static str, extra: &'static str, body: Vec<u8>) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (sender, head) = mpsc::channel();
        thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            // 見出しの終わりまで読む。
            let mut request = Vec::new();
            let mut byte = [0_u8; 1];
            while !request.ends_with(b"\r\n\r\n") {
                match stream.read(&mut byte) {
                    Ok(1) => request.extend_from_slice(&byte),
                    _ => break,
                }
            }
            let _ = sender.send(String::from_utf8_lossy(&request).into_owned());
            let answer = format!(
                "HTTP/1.1 {status}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            // 途中で読むのをやめられることがあるので、書けなくても構わない。
            let _ = stream.write_all(answer.as_bytes());
            let _ = stream.write_all(&body);
            let _ = stream.flush();
        });
        Server {
            base: format!("http://127.0.0.1:{port}"),
            head,
        }
    }

    /// カレンダーを返すサーバー。
    fn serve_calendar() -> Server {
        serve(
            "200 OK",
            "Content-Type: text/calendar\r\n",
            CALENDAR.as_bytes().to_vec(),
        )
    }

    const CALENDAR: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:1\r\nSUMMARY:x\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    /// `CALENDAR` を gzip で固めたもの。`gzip -9 -n` で作った。
    const CALENDAR_GZIP: [u8; 85] = [
        31, 139, 8, 0, 0, 0, 0, 0, 2, 3, 115, 114, 117, 247, 244, 179, 10, 115, 118, 244, 113, 245,
        115, 113, 12, 226, 229, 10, 115, 13, 10, 246, 244, 247, 179, 50, 210, 51, 224, 229, 114,
        130, 200, 186, 134, 185, 250, 133, 240, 114, 133, 122, 186, 88, 25, 242, 114, 5, 135, 250,
        250, 58, 6, 69, 90, 85, 240, 114, 1, 245, 192, 101, 193, 108, 132, 57, 0, 225, 159, 219,
        94, 89, 0, 0, 0,
    ];

    #[test]
    fn a_calendar_is_read_whole() {
        let server = serve_calendar();
        assert_eq!(
            fetch(&format!("{}/basic.ics", server.base)).unwrap(),
            CALENDAR
        );
    }

    #[test]
    fn the_request_asks_for_the_path_and_the_query_but_not_the_fragment() {
        let server = serve_calendar();
        let url = format!("{}/ical/x%40y/basic.ics?key=1&a=2#top", server.base);
        assert_eq!(fetch(&url).unwrap(), CALENDAR);
        let head = server.head.recv().unwrap();
        let line = head.lines().next().unwrap_or_default();
        assert_eq!(
            line, "GET /ical/x%40y/basic.ics?key=1&a=2 HTTP/1.1",
            "{head}"
        );
        assert!(head.contains("Accept: text/calendar"), "{head}");
        assert!(!head.contains("deflate"), "{head}");
        // 利用者の名前も PC の名前も名乗らない。
        assert!(head.contains("User-Agent: Skimado\r\n"), "{head}");
        assert!(!head.to_lowercase().contains("cookie"), "{head}");
    }

    #[test]
    fn a_gzip_body_is_unpacked() {
        let server = serve(
            "200 OK",
            "Content-Type: text/calendar\r\nContent-Encoding: gzip\r\n",
            CALENDAR_GZIP.to_vec(),
        );
        let got = fetch(&format!("{}/basic.ics", server.base)).unwrap();
        assert_eq!(got, CALENDAR);
    }

    #[test]
    fn a_bom_at_the_start_is_dropped() {
        let server = serve(
            "200 OK",
            "Content-Type: text/calendar\r\n",
            format!("\u{feff}{CALENDAR}").into_bytes(),
        );
        assert_eq!(
            fetch(&format!("{}/basic.ics", server.base)).unwrap(),
            CALENDAR
        );
    }

    #[test]
    fn a_missing_calendar_is_a_404() {
        let server = serve("404 Not Found", "", b"Not Found".to_vec());
        assert_eq!(
            fetch(&format!("{}/basic.ics", server.base)),
            Err(FetchError::Status(404))
        );
    }

    #[test]
    fn a_body_that_is_not_a_calendar_is_malformed() {
        for body in [
            b"<html>no</html>".to_vec(),
            b"".to_vec(),
            // UTF-8 として読めない並び。
            vec![0xff, 0xfe, 0x00, 0x42],
            // 題名だけで、始まりの行がない。
            b"VERSION:2.0\r\nBEGIN:VCALENDAR\r\n".to_vec(),
        ] {
            let server = serve("200 OK", "", body.clone());
            assert_eq!(
                fetch(&format!("{}/basic.ics", server.base)),
                Err(FetchError::Malformed),
                "{body:?}"
            );
        }
    }

    #[test]
    fn a_body_over_the_limit_is_too_large() {
        let body = format!("{CALENDAR}{}", "X".repeat(4_000)).into_bytes();
        let server = serve("200 OK", "", body.clone());
        let url = format!("{}/basic.ics", server.base);
        assert_eq!(fetch_within(&url, 1_000), Err(FetchError::TooLarge));
        let server = serve("200 OK", "", body);
        let url = format!("{}/basic.ics", server.base);
        assert!(fetch_within(&url, 1_000_000).is_ok(), "上限の中なら読める");
    }

    #[test]
    fn a_port_that_nobody_listens_on_is_unreachable() {
        // 港を1つ借りて、すぐ返す。だれも聞いていない港の番号が分かる。
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let url = format!("http://127.0.0.1:{port}/basic.ics");
        assert_eq!(fetch(&url), Err(FetchError::Unreachable));
    }

    #[test]
    fn every_reason_is_one_line_without_a_url() {
        for error in [
            FetchError::Unreachable,
            FetchError::Timeout,
            FetchError::Status(404),
            FetchError::Status(403),
            FetchError::Status(500),
            FetchError::TooLarge,
            FetchError::Malformed,
        ] {
            let reason = error.reason();
            assert!(!reason.contains('\n'), "{reason}");
            assert!(!reason.contains("http"), "{reason}");
            assert!(!reason.is_empty(), "{error:?}");
        }
    }

    /// 本物の通信をする。公開されている「日本の祝日」のカレンダーだけを読む。
    #[test]
    #[ignore = "本物の通信をする"]
    fn the_public_japanese_holidays_calendar_is_read() {
        let url = "https://calendar.google.com/calendar/ical/ja.japanese%23holiday%40group.v.calendar.google.com/public/basic.ics";
        let body = fetch(url).unwrap();
        assert!(body.starts_with("BEGIN:VCALENDAR"), "{:?}", &body[..40]);
        let events = body.matches("BEGIN:VEVENT").count();
        assert!(events >= 200, "{events} 件");
    }

    /// 本物の通信をする。存在しない非公開の URL。
    #[test]
    #[ignore = "本物の通信をする"]
    fn a_private_url_that_does_not_exist_is_a_404() {
        let url = "https://calendar.google.com/calendar/ical/example%40example.com/private-0000/basic.ics";
        assert_eq!(fetch(url), Err(FetchError::Status(404)));
    }
}
