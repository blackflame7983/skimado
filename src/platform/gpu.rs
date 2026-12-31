//! GPU の使用率、温度、専用メモリ。タスク マネージャーと同じ所から読む。

use crate::text;

use std::time::Instant;

use windows::{
    Wdk::Graphics::Direct3D::{
        D3DKMT_ADAPTER_PERFDATA, D3DKMT_CLOSEADAPTER, D3DKMT_OPENADAPTERFROMLUID,
        D3DKMT_QUERYADAPTERINFO, D3DKMT_QUERYSTATISTICS, D3DKMT_QUERYSTATISTICS_0,
        D3DKMT_QUERYSTATISTICS_ADAPTER, D3DKMT_QUERYSTATISTICS_ADAPTER_INFORMATION,
        D3DKMT_QUERYSTATISTICS_NODE, D3DKMT_QUERYSTATISTICS_QUERY_NODE,
        D3DKMT_QUERYSTATISTICS_QUERY_SEGMENT, D3DKMT_QUERYSTATISTICS_RESULT,
        D3DKMT_QUERYSTATISTICS_SEGMENT, D3DKMT_QUERYSTATISTICS_TYPE, D3DKMTCloseAdapter,
        D3DKMTOpenAdapterFromLuid, D3DKMTQueryAdapterInfo, D3DKMTQueryStatistics,
        KMTQAITYPE_ADAPTERPERFDATA,
    },
    Win32::{
        Foundation::LUID,
        Graphics::Dxgi::{
            CreateDXGIFactory1, DXGI_ADAPTER_DESC1, DXGI_ADAPTER_FLAG_SOFTWARE,
            DXGI_ERROR_NOT_FOUND, IDXGIFactory1,
        },
    },
    core::{Error, Result},
};

use super::system::{Probe, Reading};

/// 使用率と温度。
pub fn load() -> Result<Probe> {
    let luid = find()?.AdapterLuid;
    let adapter = Adapter::open(luid)?;
    let mut engines = (0..counts(luid)?.NodeCount)
        .map(|node| Engine::read(luid, node))
        .collect::<Result<Vec<_>>>()?;
    Ok(Box::new(move || {
        // タスク マネージャーと同じで、いちばん忙しいエンジンを、GPU の使用率とする。
        let mut percent = 0_f32;
        for (node, last) in (0..).zip(&mut engines) {
            let now = Engine::read(luid, node)?;
            percent = percent.max(now.busy_since(*last));
            *last = now;
        }
        Ok(Some(Reading::Load {
            percent,
            temperature: adapter.temperature(),
        }))
    }))
}

/// 専用メモリの使用量。
pub fn memory() -> Result<Probe> {
    let found = find()?;
    let luid = found.AdapterLuid;
    let segments = counts(luid)?.NbSegments;
    Ok(Box::new(move || {
        let mut used = 0;
        for segment in 0..segments {
            used += dedicated_bytes(luid, segment)?;
        }
        Ok(Some(Reading::Amount {
            used,
            total: found.DedicatedVideoMemory as u64,
        }))
    }))
}

/// 専用メモリが最も多い、ハードウェアの GPU。
fn find() -> Result<DXGI_ADAPTER_DESC1> {
    adapters()?
        .into_iter()
        .filter(|adapter| adapter.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0)
        .max_by_key(|adapter| adapter.DedicatedVideoMemory)
        .ok_or_else(|| Error::new(DXGI_ERROR_NOT_FOUND, text::platform::no_gpu()))
}

/// エンジンとメモリの区画の数。
fn counts(luid: LUID) -> Result<D3DKMT_QUERYSTATISTICS_ADAPTER_INFORMATION> {
    let result = statistics(luid, D3DKMT_QUERYSTATISTICS_ADAPTER, Default::default())?;
    // SAFETY: D3DKMT_QUERYSTATISTICS_ADAPTER の答えは、この形で入る。
    Ok(unsafe { result.AdapterInformation })
}

/// 3D や動画のデコードなどの、GPU のエンジンを読んだ値。
#[derive(Debug, Clone, Copy)]
struct Engine {
    at: Instant,
    /// 動いていた時間の合計。100 ナノ秒単位。
    running: i64,
}

impl Engine {
    fn read(luid: LUID, node: u32) -> Result<Self> {
        let engine = D3DKMT_QUERYSTATISTICS_0 {
            QueryNode: D3DKMT_QUERYSTATISTICS_QUERY_NODE { NodeId: node },
        };
        let result = statistics(luid, D3DKMT_QUERYSTATISTICS_NODE, engine)?;
        Ok(Self {
            at: Instant::now(),
            // SAFETY: D3DKMT_QUERYSTATISTICS_NODE の答えは、この形で入る。
            running: unsafe { result.NodeInformation }
                .GlobalInformation
                .RunningTime,
        })
    }

    fn busy_since(self, last: Self) -> f32 {
        let elapsed = (self.at - last.at).as_secs_f32() * 1e7;
        ((self.running - last.running) as f32 / elapsed * 100.).clamp(0., 100.)
    }
}

/// `segment` に載っているバイト数。専用メモリでなければ 0。
fn dedicated_bytes(luid: LUID, segment: u32) -> Result<u64> {
    let segment = D3DKMT_QUERYSTATISTICS_0 {
        QuerySegment: D3DKMT_QUERYSTATISTICS_QUERY_SEGMENT { SegmentId: segment },
    };
    let result = statistics(luid, D3DKMT_QUERYSTATISTICS_SEGMENT, segment)?;
    // SAFETY: D3DKMT_QUERYSTATISTICS_SEGMENT の答えは、この形で入る。
    let segment = unsafe { result.SegmentInformation };
    // Aperture は、PC のメモリを GPU から見えるようにした所。
    Ok(match segment.Aperture {
        0 => segment.BytesResident,
        _ => 0,
    })
}

fn statistics(
    luid: LUID,
    kind: D3DKMT_QUERYSTATISTICS_TYPE,
    target: D3DKMT_QUERYSTATISTICS_0,
) -> Result<D3DKMT_QUERYSTATISTICS_RESULT> {
    let mut query = D3DKMT_QUERYSTATISTICS {
        Type: kind,
        AdapterLuid: luid,
        Anonymous: target,
        ..Default::default()
    };
    // SAFETY: 渡す構造体は、種類によらず、どの答えも入る大きさ。ほかのポインターを含まない。
    // 引数の型は `*const` でも、答えを書き込むので、書ける場所を渡す。
    unsafe { D3DKMTQueryStatistics(&raw mut query) }.ok()?;
    Ok(query.QueryResult)
}

fn adapters() -> Result<Vec<DXGI_ADAPTER_DESC1>> {
    // SAFETY: 引数のない関数。
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }?;
    let mut adapters = Vec::new();
    loop {
        // SAFETY: ポインターを渡さない。番号が大きすぎれば、エラーが返る。
        match unsafe { factory.EnumAdapters1(adapters.len() as u32) } {
            // SAFETY: 引数はなく、答えを値で返す。
            Ok(adapter) => adapters.push(unsafe { adapter.GetDesc1() }?),
            Err(error) if error.code() == DXGI_ERROR_NOT_FOUND => return Ok(adapters),
            Err(error) => return Err(error),
        }
    }
}

/// 温度の問い合わせに使う、GPU のハンドル。
struct Adapter(u32);

impl Adapter {
    fn open(luid: LUID) -> Result<Self> {
        let mut request = D3DKMT_OPENADAPTERFROMLUID {
            AdapterLuid: luid,
            hAdapter: 0,
        };
        // SAFETY: 渡す構造体は、ほかのポインターを含まない。
        unsafe { D3DKMTOpenAdapterFromLuid(&mut request) }.ok()?;
        Ok(Self(request.hAdapter))
    }

    /// 測れない GPU と、値を渡さないドライバーでは `None`。
    fn temperature(&self) -> Option<f32> {
        let mut data = D3DKMT_ADAPTER_PERFDATA::default();
        let mut query = D3DKMT_QUERYADAPTERINFO {
            hAdapter: self.0,
            Type: KMTQAITYPE_ADAPTERPERFDATA,
            pPrivateDriverData: (&raw mut data).cast(),
            PrivateDriverDataSize: size_of_val(&data) as u32,
        };
        // SAFETY: 渡す大きさは、指している data の大きさと同じで、その形は Type のとおり。
        unsafe { D3DKMTQueryAdapterInfo(&mut query) }.ok().ok()?;
        // 10 分の 1 度の単位で届く。
        (data.Temperature > 0).then_some(data.Temperature as f32 / 10.)
    }
}

impl Drop for Adapter {
    fn drop(&mut self) {
        let request = D3DKMT_CLOSEADAPTER { hAdapter: self.0 };
        // SAFETY: open で得たハンドルで、閉じるのはここだけ。
        let closed = unsafe { D3DKMTCloseAdapter(&request) };
        if closed.is_err() {
            log::warn!("GPU のハンドルを閉じられません: {:#x}", closed.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn gpu_engine_usage_is_the_share_of_the_elapsed_time() {
        let at = Instant::now();
        let last = Engine { at, running: 500 };
        let after = |milliseconds, running| {
            let at = at + Duration::from_millis(milliseconds);
            Engine { at, running }.busy_since(last)
        };
        assert!((after(1_000, 2_500_500) - 25.).abs() < 0.01);
        assert_eq!(after(1_000, 500), 0.);
        assert_eq!(after(100, 2_000_500), 100., "100% は超えない");
    }
}
