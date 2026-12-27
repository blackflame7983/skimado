//! 時間になったことを知らせる音。

use std::{env, ffi::OsString, os::windows::ffi::OsStringExt as _, path::PathBuf};

use windows::{
    Win32::{
        Foundation::ERROR_FILE_NOT_FOUND,
        Media::Audio::{PlaySoundW, SND_ASYNC, SND_FILENAME, SND_FLAGS, SND_LOOP, SND_NODEFAULT},
        System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW},
    },
    core::{HSTRING, PCWSTR, Result, w},
};

/// 鳴らし続けている音。破棄すると止まる。中身は、鳴らしているファイルの場所。
pub struct Alarm(#[expect(dead_code, reason = "鳴り終わるまで生かす")] HSTRING);

impl Alarm {
    /// Windows の「アラーム」の音を、くり返し鳴らす。利用者がサウンドの設定で変えていれば、その音になる。
    ///
    /// 鳴らし始めるだけで、すぐに戻る。1つのプロセスで、1つだけ鳴らせる。
    pub fn start() -> Result<Self> {
        // `PlaySoundW` は、鳴らすものがなくても成功したと答えるので、先に確かめる。
        let file = [chosen(), standard()]
            .into_iter()
            .flatten()
            .find(|file| file.is_file())
            .ok_or(ERROR_FILE_NOT_FOUND.to_hresult())?;
        Ok(Self::play(HSTRING::from(file.as_path())))
    }

    fn play(file: HSTRING) -> Self {
        let how = SND_FILENAME | SND_ASYNC | SND_LOOP | SND_NODEFAULT;
        // SAFETY: 場所の文字列は、止めるまで Alarm が持つ。
        let _ = unsafe { PlaySoundW(&file, None, how) };
        Self(file)
    }
}

impl Drop for Alarm {
    fn drop(&mut self) {
        // SAFETY: 名前を渡さなければ、このプロセスで鳴っている音を止める。
        let _ = unsafe { PlaySoundW(PCWSTR::null(), None, SND_FLAGS(0)) };
    }
}

/// 利用者がサウンドの設定で選んだ、アラームの音。「サウンドなし」なら `None`。
fn chosen() -> Option<PathBuf> {
    let key = w!(r"AppEvents\Schemes\Apps\.Default\Notification.Looping.Alarm\.Current");
    let mut text = [0_u16; 1024];
    let mut size = size_of_val(&text) as u32;
    // SAFETY: key は NUL で終わる定数。書き込み先は、size が表す大きさのローカル変数。
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            None,
            RRF_RT_REG_SZ,
            None,
            Some(text.as_mut_ptr().cast()),
            Some(&mut size),
        )
    }
    .ok()
    .ok()?;
    let length = text.iter().position(|&unit| unit == 0)?;
    (length > 0).then(|| OsString::from_wide(&text[..length]).into())
}

/// 選んだ音がないときの、Windows の初めの音。
fn standard() -> Option<PathBuf> {
    let windows = PathBuf::from(env::var_os("SystemRoot")?);
    Some(windows.join("Media").join("Alarm01.wav"))
}

#[cfg(test)]
mod tests {
    use std::{
        fs, process, ptr, thread,
        time::{Duration, Instant},
    };

    use windows::Win32::{
        Media::Audio::{
            AUDCLNT_SHAREMODE_SHARED, AudioSessionStateActive, IAudioClient, IAudioSessionControl,
            IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator, eConsole, eRender,
        },
        System::Com::{CLSCTX_ALL, CoCreateInstance},
    };

    use super::*;
    use crate::platform::com::Apartment;

    /// 1秒の、音のない WAV。
    fn silence() -> Vec<u8> {
        let (rate, bytes) = (8000_u32, 8000_u32);
        let mut wav = Vec::new();
        wav.extend(b"RIFF");
        wav.extend((36 + bytes).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16_u32.to_le_bytes());
        wav.extend([1_u16, 1].map(u16::to_le_bytes).concat());
        wav.extend([rate, rate].map(u32::to_le_bytes).concat());
        wav.extend([1_u16, 8].map(u16::to_le_bytes).concat());
        wav.extend(b"data");
        wav.extend(bytes.to_le_bytes());
        wav.extend(vec![0x80; bytes as usize]);
        wav
    }

    #[test]
    fn windows_has_an_alarm_sound_to_fall_back_on() {
        assert!(standard().is_some_and(|file| file.is_file()));
        // 変数の入った場所も、開いて返る。
        assert!(chosen().is_none_or(|file| file.is_absolute()));
    }

    /// 自分のプロセスを消音してから鳴らすので、聞こえない。
    ///
    /// 実行: `cargo test alarm -- --ignored`
    #[test]
    #[ignore = "音の出力先が要る"]
    fn alarm_plays_until_it_is_dropped() {
        let _com = Apartment::enter_shared().unwrap();
        // SAFETY: 形式は GetMixFormat が返したもの。口は、このテストが終わるまで生きている。
        let (_client, volume, session) = unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).unwrap();
            let device = devices.GetDefaultAudioEndpoint(eRender, eConsole).unwrap();
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None).unwrap();
            let format = client.GetMixFormat().unwrap();
            client
                .Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 0, 0, format, None)
                .unwrap();
            let volume: ISimpleAudioVolume = client.GetService().unwrap();
            let session: IAudioSessionControl = client.GetService().unwrap();
            volume.SetMute(true, ptr::null()).unwrap();
            (client, volume, session)
        };
        // SAFETY: ポインターを渡さない。
        let is_playing = || unsafe { session.GetState() }.unwrap() == AudioSessionStateActive;
        let settles = |expected: bool| {
            let started = Instant::now();
            while is_playing() != expected {
                assert!(started.elapsed() < Duration::from_secs(5), "{expected}");
                thread::sleep(Duration::from_millis(1));
            }
            started.elapsed().as_millis()
        };

        // 消音した口で鳴ることを、音のないファイルで先に確かめる。
        let path = env::temp_dir().join(format!("skimado-silence-{}.wav", process::id()));
        fs::write(&path, silence()).unwrap();
        let silent = Alarm::play(HSTRING::from(path.as_path()));
        settles(true);
        drop(silent);
        settles(false);
        fs::remove_file(path).unwrap();

        let started = Instant::now();
        let alarm = Alarm::start().unwrap();
        println!("呼び出し: {} ms", started.elapsed().as_millis());
        println!("鳴り始めるまで: {} ms", settles(true));
        // Alarm01.wav は、約 5 秒。くり返しても途切れない。
        for _ in 0..60 {
            thread::sleep(Duration::from_millis(100));
            assert!(is_playing());
        }
        let started = Instant::now();
        drop(alarm);
        println!("止める: {} ms", started.elapsed().as_millis());
        println!("止まるまで: {} ms", settles(false));
        // SAFETY: 印のない変更には、null を渡す。
        unsafe { volume.SetMute(false, ptr::null()) }.unwrap();
    }
}
