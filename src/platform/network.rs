//! 通信の速さ。

use std::{ptr, slice, time::Instant};

use windows::{
    Win32::NetworkManagement::{
        IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_ROW2, MIB_IF_TABLE2},
        Ndis::IfOperStatusUp,
    },
    core::Result,
};

use super::system::{Probe, Reading};

/// 受信と送信の速さ。つながっているアダプターがなければ、値がない。
pub fn traffic() -> Result<Probe> {
    let mut last = (Instant::now(), links()?);
    Ok(Box::new(move || {
        let now = (Instant::now(), links()?);
        let seconds = (now.0 - last.0).as_secs_f64();
        let reading = speed(&last.1, &now.1, seconds);
        last = now;
        Ok(reading)
    }))
}

/// つながっているアダプターの、ある時点の値。
#[derive(Debug, Clone, Copy)]
struct Link {
    id: u64,
    /// 受信、送信の順に並べた、バイト数の合計。
    bytes: [u64; 2],
    /// 同じ順に並べた、回線の速さ。1秒あたりのビット数。
    capacity: [u64; 2],
}

/// `seconds` 秒の間の速さ。アダプターが変わるか、合計が戻っていれば、差に意味がないので `None`。
fn speed(last: &[Link], now: &[Link], seconds: f64) -> Option<Reading> {
    if now.is_empty()
        || !last
            .iter()
            .map(|link| link.id)
            .eq(now.iter().map(|link| link.id))
    {
        return None;
    }
    let (mut bytes, mut capacity) = ([0.; 2], [0.; 2]);
    for (last, now) in last.iter().zip(now) {
        for way in 0..2 {
            bytes[way] += now.bytes[way].checked_sub(last.bytes[way])? as f64;
            capacity[way] += now.capacity[way] as f64;
        }
    }
    let [received, sent] = bytes.map(|bytes| bytes / seconds);
    let share = |speed: f64, capacity: f64| match capacity {
        0. => 0.,
        _ => (speed * 8. / capacity).min(1.) as f32,
    };
    Some(Reading::Traffic {
        received,
        sent,
        share: share(received, capacity[0]).max(share(sent, capacity[1])),
    })
}

/// 物理のアダプターのうち、つながっているもの。
///
/// 仮想スイッチや VPN のアダプターは、物理のアダプターを通るので、足すと二重に数える。
fn links() -> Result<Vec<Link>> {
    const HARDWARE: u8 = 1;
    let table = Table::read()?;
    let mut links: Vec<_> = table
        .rows()
        .iter()
        .filter(|row| {
            row.InterfaceAndOperStatusFlags._bitfield & HARDWARE != 0
                && row.OperStatus == IfOperStatusUp
        })
        .map(|row| Link {
            // SAFETY: 8バイトの値で、どの読み方でも、すべてのビットが有効。
            id: unsafe { row.InterfaceLuid.Value },
            bytes: [row.InOctets, row.OutOctets],
            capacity: [row.ReceiveLinkSpeed, row.TransmitLinkSpeed],
        })
        .collect();
    links.sort_unstable_by_key(|link| link.id);
    Ok(links)
}

/// Windows が確保した、アダプターの一覧。
struct Table(*mut MIB_IF_TABLE2);

impl Table {
    fn read() -> Result<Self> {
        let mut table = ptr::null_mut();
        // SAFETY: 書き込み先は、ローカル変数。
        unsafe { GetIfTable2(&mut table) }.ok()?;
        Ok(Self(table))
    }

    fn rows(&self) -> &[MIB_IF_ROW2] {
        // SAFETY: GetIfTable2 が成功したときの値で、解放するのは Drop だけ。
        // 行は、Table の続きに NumEntries 個並んでいる。
        unsafe {
            let rows = (&raw const (*self.0).Table).cast();
            slice::from_raw_parts(rows, (*self.0).NumEntries as usize)
        }
    }
}

impl Drop for Table {
    fn drop(&mut self) {
        // SAFETY: GetIfTable2 で得た値で、解放するのはここだけ。
        unsafe { FreeMibTable(self.0.cast()) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn link(id: u64, received: u64, sent: u64) -> Link {
        Link {
            id,
            bytes: [received, sent],
            capacity: [1_000_000_000, 100_000_000],
        }
    }

    #[test]
    fn speeds_of_all_links_are_added() {
        let last = [link(1, 1_000, 500), link(2, 0, 0)];
        let now = [link(1, 25_001_000, 2_500_500), link(2, 25_000_000, 0)];
        let Some(Reading::Traffic {
            received,
            sent,
            share,
        }) = speed(&last, &now, 2.)
        else {
            panic!("値がない");
        };
        assert_eq!((received, sent), (25_000_000., 1_250_000.));
        // 受信は 2 Gbps のうち 200 Mbps、送信は 200 Mbps のうち 10 Mbps。
        assert!((share - 0.1).abs() < 1e-6, "{share}");
    }

    #[test]
    fn bar_follows_the_busier_way() {
        let Some(Reading::Traffic { share, .. }) =
            speed(&[link(1, 0, 0)], &[link(1, 1_000, 6_250_000)], 1.)
        else {
            panic!("値がない");
        };
        assert!((share - 0.5).abs() < 1e-6, "{share}");
    }

    #[test]
    fn share_is_zero_when_the_link_does_not_tell_its_speed() {
        let unknown = |received| Link {
            capacity: [0; 2],
            ..link(1, received, 0)
        };
        let reading = speed(&[unknown(0)], &[unknown(1_000)], 1.);
        assert!(
            matches!(
                reading,
                Some(Reading::Traffic {
                    received: 1_000.,
                    share: 0.,
                    ..
                })
            ),
            "{reading:?}"
        );
    }

    #[test]
    fn there_is_no_value_when_the_links_change_or_count_back() {
        let one = [link(1, 1_000, 1_000)];
        for (now, case) in [
            (vec![], "切れた"),
            (vec![link(2, 2_000, 2_000)], "別のアダプターになった"),
            (vec![link(1, 2_000, 2_000), link(2, 0, 0)], "増えた"),
            (vec![link(1, 999, 2_000)], "受信の合計が戻った"),
            (vec![link(1, 2_000, 999)], "送信の合計が戻った"),
        ] {
            assert_eq!(speed(&one, &now, 1.), None, "{case}");
        }
    }
}
