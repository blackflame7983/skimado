//! 起動先や画像ファイルから、アイコンの画素を取り出す。

use crate::text;

use std::path::Path;

use windows::{
    Win32::{
        Foundation::{E_FAIL, SIZE},
        Graphics::Gdi::{
            BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, GetDC, GetDIBits,
            GetObjectW, HBITMAP, ReleaseDC,
        },
        UI::Shell::{
            AssocGetPerceivedType, Common::PERCEIVED_TYPE_IMAGE, IShellItemImageFactory,
            SHCreateItemFromParsingName, SIIGBF, SIIGBF_ICONONLY, SIIGBF_RESIZETOFIT,
            SIIGBF_THUMBNAILONLY,
        },
    },
    core::{Error, HSTRING, Interface, Owned, Result},
};

use super::com::Apartment;

/// 上の行から並べた画素。1画素は青、緑、赤、アルファの順で、アルファは掛けられていない。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Icon {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

/// `source` は、`launch` に渡す起動先か、画像か `.ico` のパス。
///
/// `size` は一辺の物理ピクセル。画像は縦横比を保ち、`size` より小さければ元の大きさのまま返す。
/// 時間がかかることがあるので、バックグラウンドのスレッドから呼ぶ。
pub fn load(source: &str, size: u32) -> Result<Icon> {
    // 画像のアイコンは、中身ではなく、ファイルの種類を表す絵になる。反対にストアアプリの縮小版は
    // 44 px しかない。
    let flags = if is_image(source) {
        SIIGBF_RESIZETOFIT
    } else {
        SIIGBF_ICONONLY
    };
    read(source, size, flags)
}

/// `path` が、`load` で中身の絵を取り出せる画像か。
///
/// `load` は、読めない画像でも、ファイルの種類を表す絵を返す。
pub fn is_readable_image(path: &str) -> bool {
    is_image(path) && read(path, 256, SIIGBF_THUMBNAILONLY).is_ok()
}

fn read(source: &str, size: u32, flags: SIIGBF) -> Result<Icon> {
    let _com = Apartment::enter()?;
    let item: IShellItemImageFactory = shell_item(source)?;
    let size = SIZE {
        cx: size as i32,
        cy: size as i32,
    };
    // SAFETY: 返るビットマップの持ち主は呼び出し側で、ほかに解放する人はいない。
    let bitmap = unsafe { Owned::new(item.GetImage(size, flags)?) };
    pixels(&bitmap)
}

/// `source` を、シェルの項目として開く。
pub(super) fn shell_item<T: Interface>(source: &str) -> Result<T> {
    // ShellExecuteExW と違い、区切りが斜線のパスを受け付けない。
    let name = if Path::new(source).is_absolute() {
        HSTRING::from(source.replace('/', r"\"))
    } else {
        HSTRING::from(source)
    };
    // SAFETY: 渡す文字列は、呼び出しのあとまで生きている。
    unsafe { SHCreateItemFromParsingName(&name, None) }
}

/// 拡張子が、画像として登録されているか。
fn is_image(source: &str) -> bool {
    let Some(extension) = Path::new(source).extension().and_then(|text| text.to_str()) else {
        return false;
    };
    let (mut kind, mut flags) = Default::default();
    // SAFETY: 渡す文字列は、呼び出しのあとまで生きている。書き込み先は2つともローカル変数。
    let known = unsafe {
        AssocGetPerceivedType(
            &HSTRING::from(format!(".{extension}")),
            &mut kind,
            &mut flags,
            None,
        )
    };
    known.is_ok() && kind == PERCEIVED_TYPE_IMAGE
}

/// `bitmap` の画素。
pub(super) fn pixels(bitmap: &HBITMAP) -> Result<Icon> {
    let failed = || Error::new(E_FAIL, text::platform::picture_pixels());
    let mut shape = BITMAP::default();
    // SAFETY: 渡す大きさは、書き込み先の shape の大きさと同じ。
    let written = unsafe {
        GetObjectW(
            (*bitmap).into(),
            size_of::<BITMAP>() as i32,
            Some((&raw mut shape).cast()),
        )
    };
    if written == 0 {
        return Err(failed());
    }
    let (width, height) = (shape.bmWidth as u32, shape.bmHeight as u32);
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: shape.bmWidth,
            // 負の高さは、上の行から並べる指定。
            biHeight: -shape.bmHeight,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bgra = vec![0; width as usize * height as usize * 4];
    // SAFETY: bgra は、info が表す 32 ビットの画素 height 行分の大きさ。画面の DC は、失敗しても
    // ここで返す。
    let lines = unsafe {
        let screen = GetDC(None);
        let lines = GetDIBits(
            screen,
            *bitmap,
            0,
            height,
            Some(bgra.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, screen);
        lines
    };
    if lines as u32 != height {
        return Err(failed());
    }
    fill_missing_alpha(&mut bgra);
    Ok(Icon {
        width,
        height,
        bgra,
    })
}

/// アルファを持たない古い形式は、すべて 0 で返る。透明ではなく不透明として扱う。
fn fill_missing_alpha(bgra: &mut [u8]) {
    let mut alphas = bgra.iter_mut().skip(3).step_by(4);
    if alphas.all(|alpha| *alpha == 0) {
        bgra.iter_mut()
            .skip(3)
            .step_by(4)
            .for_each(|alpha| *alpha = 255);
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::Threading::{GR_GDIOBJECTS, GetCurrentProcess, GetGuiResources};

    use super::*;
    use crate::test_dir::TestDir;

    /// 灰色の画面から猫の形を抜き、下に帯を置いた絵。
    const SAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), r"\assets\skimado.ico");

    fn pixel(icon: &Icon, x: u32, y: u32) -> [u8; 4] {
        let start = ((y * icon.width + x) * 4) as usize;
        icon.bgra[start..start + 4].try_into().unwrap()
    }

    #[test]
    fn ico_file_keeps_its_colors_and_orientation() {
        let icon = load(SAMPLE, 48).unwrap();
        assert_eq!((icon.width, icon.height), (48, 48));
        assert_eq!(pixel(&icon, 0, 0), [0, 0, 0, 0], "角は透明");
        assert_eq!(pixel(&icon, 24, 10), [145, 135, 126, 255], "画面は灰色");
        assert_eq!(pixel(&icon, 30, 26), [0, 0, 0, 0], "猫は透明");
        assert_eq!(pixel(&icon, 25, 29), [21, 132, 201, 255], "目は琥珀色");
    }

    #[test]
    fn path_with_slashes_works_like_in_launch() {
        assert!(load(&SAMPLE.replace('\\', "/"), 48).is_ok());
    }

    #[test]
    fn only_files_with_a_picture_inside_are_readable_images() {
        assert!(is_readable_image(SAMPLE));
        let folder = TestDir::new("icon");
        let file = |name: &str, bytes: &[u8]| {
            let path = folder.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            is_readable_image(path.to_str().unwrap())
        };
        // 1×1 の、赤い点だけの絵。
        let bitmap = [
            &b"BM\x3a\0\0\0\0\0\0\0\x36\0\0\0"[..],
            b"\x28\0\0\0\x01\0\0\0\x01\0\0\0\x01\0\x18\0",
            &[0; 24],
            b"\0\0\xff\0",
        ]
        .concat();
        assert!(file("絵.bmp", &bitmap));
        assert!(!file("絵.txt", &bitmap));
        assert!(!file("壊れた絵.png", b"text"));
        assert!(!is_readable_image(r"C:\Skimado-no-such-dir\a.png"));
    }

    #[test]
    fn missing_source_is_an_error() {
        assert!(load(r"C:\Skimado-no-such-dir\app.exe", 96).is_err());
    }

    #[test]
    fn icon_without_alpha_becomes_opaque() {
        let mut old = [1, 2, 3, 0, 4, 5, 6, 0];
        fill_missing_alpha(&mut old);
        assert_eq!(old, [1, 2, 3, 255, 4, 5, 6, 255]);

        let mut partly_clear = [0, 0, 0, 0, 4, 5, 6, 9];
        fill_missing_alpha(&mut partly_clear);
        assert_eq!(partly_clear, [0, 0, 0, 0, 4, 5, 6, 9]);
    }

    #[test]
    fn repeated_loads_do_not_leak_gdi_objects() {
        // SAFETY: 自分のプロセスを表す疑似ハンドルを渡す。
        let count = || unsafe { GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS) };
        load(SAMPLE, 48).unwrap();
        let before = count();
        for _ in 0..200 {
            load(SAMPLE, 48).unwrap();
        }
        // ほかのテストが同時に使う分は見逃す。1回に1つ漏れれば 200 増える。
        assert!(count() < before + 50, "{before} から {} に増えた", count());
    }
}
