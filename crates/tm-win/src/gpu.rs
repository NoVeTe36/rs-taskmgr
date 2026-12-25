//! Graphics adapters, from the kernel's side of DirectX, which Task Manager asks too.

use std::ffi::c_void;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tm_core::{GpuMemory, RawGpu};
use windows::Wdk::Graphics::Direct3D::{
    D3DKMT_ADAPTER_PERFDATA, D3DKMT_ADAPTERADDRESS, D3DKMT_ADAPTERINFO, D3DKMT_ADAPTERREGISTRYINFO,
    D3DKMT_ADAPTERTYPE, D3DKMT_CLOSEADAPTER, D3DKMT_ENUMADAPTERS2, D3DKMT_QUERYADAPTERINFO,
    D3DKMT_QUERYSTATISTICS, D3DKMT_QUERYSTATISTICS_0, D3DKMT_QUERYSTATISTICS_ADAPTER,
    D3DKMT_QUERYSTATISTICS_NODE, D3DKMT_QUERYSTATISTICS_QUERY_NODE,
    D3DKMT_QUERYSTATISTICS_QUERY_SEGMENT, D3DKMT_QUERYSTATISTICS_RESULT,
    D3DKMT_QUERYSTATISTICS_SEGMENT, D3DKMT_QUERYSTATISTICS_TYPE, D3DKMT_SEGMENTSIZEINFO,
    D3DKMTCloseAdapter, D3DKMTEnumAdapters2, D3DKMTQueryAdapterInfo, D3DKMTQueryStatistics,
    KMTQAITYPE_ADAPTERADDRESS, KMTQAITYPE_ADAPTERPERFDATA, KMTQAITYPE_ADAPTERREGISTRYINFO,
    KMTQAITYPE_ADAPTERTYPE, KMTQAITYPE_GETSEGMENTSIZE, KMTQUERYADAPTERINFOTYPE,
};
use windows::Win32::Foundation::LUID;

/// How often to look for adapters that came. One that went is noticed at once.
const SEARCH_INTERVAL: Duration = Duration::from_secs(60);
/// How often at most. Opening every adapter costs more than reading them.
const SHORTEST_INTERVAL: Duration = Duration::from_secs(5);
/// Far more than a computer has; a wrong count must not make this read forever.
const MOST_PARTS: u32 = 256;

// Bits of D3DKMT_ADAPTERTYPE.
const RENDERS: u32 = 1 << 0;
const IN_SOFTWARE: u32 = 1 << 2;

#[derive(Debug, Default)]
pub(crate) struct GpuReader {
    adapters: Vec<Adapter>,
    searched: Option<Instant>,
    /// Whether the last search failed, or an adapter went since then.
    is_outdated: bool,
}

impl GpuReader {
    pub(crate) fn read(&mut self) -> Vec<RawGpu> {
        let rest = if self.is_outdated {
            SHORTEST_INTERVAL
        } else {
            SEARCH_INTERVAL
        };
        if self.searched.is_none_or(|at| at.elapsed() >= rest) {
            self.searched = Some(Instant::now());
            let found = adapters();
            self.is_outdated = found.is_none();
            self.adapters = found.unwrap_or_default();
        }
        let gpus: Vec<_> = self.adapters.iter().filter_map(Adapter::read).collect();
        if gpus.len() < self.adapters.len() {
            // Unplugged, or its driver was replaced.
            self.is_outdated = true;
        }
        gpus
    }
}

/// Closes the adapter when dropped.
#[derive(Debug)]
struct Handle(u32);

impl Drop for Handle {
    fn drop(&mut self) {
        let close = D3DKMT_CLOSEADAPTER { hAdapter: self.0 };
        // SAFETY: the handle came from D3DKMTEnumAdapters2 and is closed only here.
        // Nothing can be done about a failure.
        let _ = unsafe { D3DKMTCloseAdapter(&close) };
    }
}

#[derive(Debug)]
struct Adapter {
    handle: Handle,
    luid: LUID,
    name: Arc<str>,
    /// Bus, device and function. `None` if it does not say.
    address: Option<[u32; 3]>,
    /// How many engines it has.
    nodes: u32,
    /// How many parts its memory has.
    segments: u32,
    dedicated_total: u64,
    shared_total: u64,
}

/// The adapters that draw in hardware. `None` if Windows does not say, or if one came meanwhile.
fn adapters() -> Option<Vec<Adapter>> {
    let mut list = D3DKMT_ENUMADAPTERS2::default();
    // SAFETY: `list` is live, and without an array Windows only writes the count.
    let status = unsafe { D3DKMTEnumAdapters2(&mut list) };
    status.is_ok().then_some(())?;
    let mut infos = vec![D3DKMT_ADAPTERINFO::default(); list.NumAdapters.min(MOST_PARTS) as usize];
    list.NumAdapters = infos.len() as u32;
    list.pAdapters = infos.as_mut_ptr();
    // SAFETY: `pAdapters` is writable for `NumAdapters` entries.
    let status = unsafe { D3DKMTEnumAdapters2(&mut list) };
    status.is_ok().then_some(())?;
    infos.truncate(list.NumAdapters as usize);
    // First all of them, so that each one is closed whatever happens to the others.
    let opened: Vec<_> = infos
        .iter()
        .map(|info| (Handle(info.hAdapter), info.AdapterLuid))
        .collect();
    let adapters = opened.into_iter();
    let adapters = adapters.filter_map(|(handle, luid)| Adapter::new(handle, luid));
    let mut adapters: Vec<_> = adapters.collect();
    adapters.sort_by_key(|adapter| place(adapter.address));
    Some(adapters)
}

/// The place in the list. By address, a computer keeps its order from one start to the next, and
/// the graphics of the processor come before a card. One without an address comes last.
fn place(address: Option<[u32; 3]>) -> (bool, Option<[u32; 3]>) {
    (address.is_none(), address)
}

impl Adapter {
    /// `None` for one that is not a graphics card, and for one that does not answer.
    fn new(handle: Handle, luid: LUID) -> Option<Self> {
        let mut kind = D3DKMT_ADAPTERTYPE::default();
        // SAFETY: this question is answered with a D3DKMT_ADAPTERTYPE.
        unsafe { ask(&handle, KMTQAITYPE_ADAPTERTYPE, &mut kind) }?;
        // SAFETY: both views of this union cover the same 32 bits, and any bits are a u32.
        let kind = unsafe { kind.Anonymous.Value };
        if kind & RENDERS == 0 || kind & IN_SOFTWARE != 0 {
            return None;
        }
        let nothing = D3DKMT_QUERYSTATISTICS_0::default();
        let parts = statistics(luid, D3DKMT_QUERYSTATISTICS_ADAPTER, nothing)?;
        // SAFETY: Windows answered the question about the adapter, so this is the view it wrote,
        // and any bits are fine for its numbers.
        let parts = unsafe { parts.AdapterInformation };

        let mut sizes = D3DKMT_SEGMENTSIZEINFO::default();
        // SAFETY: this question is answered with a D3DKMT_SEGMENTSIZEINFO.
        let _ = unsafe { ask(&handle, KMTQAITYPE_GETSEGMENTSIZE, &mut sizes) };
        let mut names = D3DKMT_ADAPTERREGISTRYINFO::default();
        // SAFETY: this question is answered with a D3DKMT_ADAPTERREGISTRYINFO.
        let _ = unsafe { ask(&handle, KMTQAITYPE_ADAPTERREGISTRYINFO, &mut names) };
        let mut address = D3DKMT_ADAPTERADDRESS::default();
        // SAFETY: this question is answered with a D3DKMT_ADAPTERADDRESS.
        let has_address = unsafe { ask(&handle, KMTQAITYPE_ADAPTERADDRESS, &mut address) };
        let address = [
            address.BusNumber,
            address.DeviceNumber,
            address.FunctionNumber,
        ];
        Some(Self {
            handle,
            luid,
            address: has_address.map(|()| address),
            name: until_nul(&names.AdapterString).into(),
            nodes: parts.NodeCount.min(MOST_PARTS),
            segments: parts.NbSegments.min(MOST_PARTS),
            dedicated_total: sizes.DedicatedVideoMemorySize,
            shared_total: sizes.SharedSystemMemorySize,
        })
    }

    /// `None` once the adapter is gone.
    fn read(&self) -> Option<RawGpu> {
        let engines = (0..self.nodes).map(|node| self.running_time(node));
        let engines = engines.collect::<Option<_>>()?;
        let mut dedicated = GpuMemory {
            used: 0,
            total: self.dedicated_total,
        };
        let mut shared = GpuMemory {
            used: 0,
            total: self.shared_total,
        };
        for segment in 0..self.segments {
            // One that does not answer must not hide the rest.
            let Some((used, is_shared)) = self.segment(segment) else {
                continue;
            };
            let memory = if is_shared {
                &mut shared
            } else {
                &mut dedicated
            };
            memory.used = memory.used.saturating_add(used);
        }
        Some(RawGpu {
            luid: u64::from(self.luid.HighPart.cast_unsigned()) << 32
                | u64::from(self.luid.LowPart),
            name: self.name.clone(),
            engines,
            dedicated,
            shared,
            temperature: self.temperature(),
        })
    }

    /// How long an engine has worked, in 100 ns units.
    fn running_time(&self, node: u32) -> Option<u64> {
        let which = D3DKMT_QUERYSTATISTICS_0 {
            QueryNode: D3DKMT_QUERYSTATISTICS_QUERY_NODE { NodeId: node },
        };
        let result = statistics(self.luid, D3DKMT_QUERYSTATISTICS_NODE, which)?;
        // SAFETY: Windows answered the question about a node, so this is the view it wrote, and
        // any bits are fine for its numbers.
        let node = unsafe { result.NodeInformation };
        Some(node.GlobalInformation.RunningTime.cast_unsigned())
    }

    /// The bytes in use, and whether they are in the memory of the computer.
    fn segment(&self, segment: u32) -> Option<(u64, bool)> {
        let which = D3DKMT_QUERYSTATISTICS_0 {
            QuerySegment: D3DKMT_QUERYSTATISTICS_QUERY_SEGMENT { SegmentId: segment },
        };
        let result = statistics(self.luid, D3DKMT_QUERYSTATISTICS_SEGMENT, which)?;
        // SAFETY: Windows answered the question about a segment, so this is the view it wrote,
        // and any bits are fine for its numbers.
        let segment = unsafe { result.SegmentInformation };
        Some((segment.BytesResident, segment.Aperture != 0))
    }

    fn temperature(&self) -> Option<u32> {
        let mut state = D3DKMT_ADAPTER_PERFDATA::default();
        // SAFETY: this question is answered with a D3DKMT_ADAPTER_PERFDATA.
        unsafe { ask(&self.handle, KMTQAITYPE_ADAPTERPERFDATA, &mut state) }?;
        // Drivers that do not know it leave 0.
        (state.Temperature > 0).then_some(state.Temperature)
    }
}

/// Asks about an open adapter. `None` if Windows or the driver does not answer.
///
/// # Safety
///
/// `Answer` must be the type that Windows writes for `question`.
unsafe fn ask<Answer>(
    handle: &Handle,
    question: KMTQUERYADAPTERINFOTYPE,
    answer: &mut Answer,
) -> Option<()> {
    let mut query = D3DKMT_QUERYADAPTERINFO {
        hAdapter: handle.0,
        Type: question,
        pPrivateDriverData: (&raw mut *answer).cast::<c_void>(),
        PrivateDriverDataSize: size_of::<Answer>() as u32,
    };
    // SAFETY: `query` is live, and `answer` is writable for the size given. The caller answers for
    // its type.
    let status = unsafe { D3DKMTQueryAdapterInfo(&mut query) };
    status.is_ok().then_some(())
}

/// The counters of a part of an adapter. The view to read is the one that `kind` asked for.
fn statistics(
    luid: LUID,
    kind: D3DKMT_QUERYSTATISTICS_TYPE,
    which: D3DKMT_QUERYSTATISTICS_0,
) -> Option<D3DKMT_QUERYSTATISTICS_RESULT> {
    let mut query = D3DKMT_QUERYSTATISTICS {
        Type: kind,
        AdapterLuid: luid,
        Anonymous: which,
        ..D3DKMT_QUERYSTATISTICS::default()
    };
    // SAFETY: `query` is live and writable: Windows puts the answer in it, although the type of
    // the parameter does not say so. Hence the pointer that is made from a `&raw mut`.
    let status = unsafe { D3DKMTQueryStatistics((&raw mut query).cast_const()) };
    status.is_ok().then_some(query.QueryResult)
}

fn until_nul(text: &[u16]) -> String {
    let end = text.iter().position(|&unit| unit == 0);
    String::from_utf16_lossy(&text[..end.unwrap_or(text.len())])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The size that Windows' own header gives on 64-bit computers. A question of any other size
    /// would be answered beyond its end.
    #[test]
    fn question_has_the_size_that_windows_expects() {
        assert_eq!(size_of::<D3DKMT_QUERYSTATISTICS>(), 0x328);
    }

    #[test]
    fn adapters_are_in_the_order_of_their_address() {
        let (built_in, card) = (Some([0, 2, 0]), Some([1, 0, 0]));
        let mut found = [None, card, built_in];
        found.sort_by_key(|&address| place(address));
        assert_eq!(found, [built_in, card, None]);
    }

    #[test]
    fn names_end_at_the_nul() {
        let text: Vec<u16> = "Intel\0rest".encode_utf16().collect();
        assert_eq!(until_nul(&text), "Intel");
        assert_eq!(until_nul(&text[..5]), "Intel");
        assert_eq!(until_nul(&[]), "");
    }
}
