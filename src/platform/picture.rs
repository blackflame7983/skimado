//! 画像のファイルを、要る大きさに縮めて読む。

use std::{fs, io, path::Path};

use windows::{
    Graphics::Imaging::{
        BitmapAlphaMode, BitmapBounds, BitmapDecoder, BitmapInterpolationMode, BitmapPixelFormat,
        BitmapTransform, ColorManagementMode, ExifOrientationMode,
    },
    Storage::Streams::{DataWriter, IRandomAccessStream, InMemoryRandomAccessStream},
    core::{Interface as _, Result},
};

use super::{icon::Icon, media::block_on};

/// 読む大きさと、その中の使う所。どれも、向きを直したあとの物理ピクセル。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Plan {
    /// 絵の全体の、幅と高さ。
    pub scaled: [u32; 2],
    /// 切り取る、幅と高さ。`scaled` を超えない。
    pub crop: [u32; 2],
    /// 切り取る所の、左上。
    pub from: [u32; 2],
}

/// 開くファイルの大きさの上限。バイト。
const LIMIT: u64 = 256 * 1024 * 1024;

/// `path` の画像。`plan` には、もとの幅と高さを渡す。読み終えるまで戻らない。
///
/// 写真に書かれた向きに直し、色は sRGB に合わせる。
pub fn read(path: &Path, plan: impl FnOnce([u32; 2]) -> Plan) -> Result<Icon> {
    if fs::metadata(path)?.len() > LIMIT {
        return Err(io::Error::from(io::ErrorKind::FileTooLarge).into());
    }
    let stream = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&stream)?;
    writer.WriteBytes(&fs::read(path)?)?;
    writer.StoreAsync()?.join()?;
    stream.Seek(0)?;
    block_on(decode(&stream.cast()?, plan))
}

async fn decode(stream: &IRandomAccessStream, plan: impl FnOnce([u32; 2]) -> Plan) -> Result<Icon> {
    let decoder = BitmapDecoder::CreateAsync(stream)?.await?;
    let raw = [decoder.PixelWidth()?, decoder.PixelHeight()?];
    let shown = [
        decoder.OrientedPixelWidth()?,
        decoder.OrientedPixelHeight()?,
    ];
    let Plan { scaled, crop, from } = plan(shown);
    // 縮める大きさは、向きを直す前の幅と高さで、切り取る所は、直したあとの位置で決める【実測】。
    let [width, height] = match raw == shown {
        true => scaled,
        false => [scaled[1], scaled[0]],
    };
    let transform = BitmapTransform::new()?;
    transform.SetScaledWidth(width)?;
    transform.SetScaledHeight(height)?;
    transform.SetBounds(BitmapBounds {
        X: from[0],
        Y: from[1],
        Width: crop[0],
        Height: crop[1],
    })?;
    transform.SetInterpolationMode(BitmapInterpolationMode::Fant)?;
    let pixels = decoder
        .GetPixelDataTransformedAsync(
            BitmapPixelFormat::Bgra8,
            BitmapAlphaMode::Straight,
            &transform,
            ExifOrientationMode::RespectExifOrientation,
            ColorManagementMode::ColorManageToSRgb,
        )?
        .await?;
    Ok(Icon {
        width: crop[0],
        height: crop[1],
        bgra: pixels.DetachPixelData()?.to_vec(),
    })
}

#[cfg(test)]
mod tests {
    use windows::{
        Foundation::PropertyValue,
        Graphics::Imaging::{BitmapEncoder, BitmapPropertySet, BitmapTypedValue},
        core::h,
    };

    use super::*;
    use crate::test_dir::TestDir;

    /// 上の半分が赤、下の半分が青の、幅 40、高さ 20 の JPEG。`turn` は、写真に書く向きの番号。
    fn photo(turn: u16) -> Vec<u8> {
        let stream = InMemoryRandomAccessStream::new().unwrap();
        let jpeg = BitmapEncoder::JpegEncoderId().unwrap();
        let encoder = BitmapEncoder::CreateAsync(jpeg, &stream).unwrap();
        let encoder = encoder.join().unwrap();
        let [red, blue] =
            [[0, 0, 255, 255_u8], [255, 0, 0, 255]].map(|color| color.repeat(40 * 10));
        let (pixel, alpha) = (BitmapPixelFormat::Bgra8, BitmapAlphaMode::Ignore);
        let pixels = [red, blue].concat();
        encoder
            .SetPixelData(pixel, alpha, 40, 20, 96., 96., &pixels)
            .unwrap();
        let about = BitmapPropertySet::new().unwrap();
        let turn = PropertyValue::CreateUInt16(turn).unwrap();
        let kind = windows::Foundation::PropertyType::UInt16;
        let turn = BitmapTypedValue::Create(&turn, kind).unwrap();
        about.Insert(h!("System.Photo.Orientation"), &turn).unwrap();
        let writing = encoder
            .BitmapProperties()
            .unwrap()
            .SetPropertiesAsync(&about);
        writing.unwrap().join().unwrap();
        encoder.FlushAsync().unwrap().join().unwrap();
        let size = stream.Size().unwrap() as u32;
        let reader = windows::Storage::Streams::DataReader::CreateDataReader(
            &stream.GetInputStreamAt(0).unwrap(),
        );
        let reader = reader.unwrap();
        reader.LoadAsync(size).unwrap().join().unwrap();
        let mut bytes = vec![0; size as usize];
        reader.ReadBytes(&mut bytes).unwrap();
        bytes
    }

    #[test]
    fn photo_is_turned_upright_before_it_is_cut() {
        let dir = TestDir::new("photo-turned");
        let file = dir.path().join("a.jpg");
        // 6 は、右に 90 度回して見る。上の赤が、右へ来る。
        for (turn, shown, red_at, blue_at) in [
            (1, [40, 20], (10, 1), (10, 8)),
            (6, [20, 40], (8, 5), (1, 5)),
            (3, [40, 20], (10, 8), (10, 1)),
        ] {
            fs::write(&file, photo(turn)).unwrap();
            let icon = read(&file, |own| {
                assert_eq!(own, shown, "向き {turn}");
                let scaled = own.map(|side| side / 2);
                let crop = [scaled[0], scaled[1].min(10)];
                let from = [0, (scaled[1] - crop[1]) / 2];
                Plan { scaled, crop, from }
            })
            .unwrap();
            assert_eq!([icon.width, icon.height], [shown[0] / 2, 10]);
            let color = |(x, y): (u32, u32)| {
                let at = ((y * icon.width + x) * 4) as usize;
                (icon.bgra[at] > 200, icon.bgra[at + 2] > 200)
            };
            assert_eq!(color(red_at), (false, true), "向き {turn} の赤");
            assert_eq!(color(blue_at), (true, false), "向き {turn} の青");
        }
    }

    #[test]
    fn large_photo_is_cut_and_a_broken_one_is_an_error() {
        let icon = read(Path::new("assets/skimado.ico"), |[width, height]| Plan {
            scaled: [width, height],
            crop: [width, height / 2],
            from: [0, height / 2],
        });
        let icon = icon.unwrap();
        assert_eq!(icon.width, icon.height * 2);
        assert_eq!(icon.bgra.len(), (icon.width * icon.height * 4) as usize);
        let whole = |own| Plan {
            scaled: own,
            crop: own,
            from: [0, 0],
        };
        assert!(read(Path::new("Cargo.toml"), whole).is_err());
        assert!(read(Path::new("assets/no-such-file"), whole).is_err());
    }
}
