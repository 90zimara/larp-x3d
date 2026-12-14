//! The copy queue's making, and the retirement of a send's upload buffers.

use windows::Win32::Graphics::Direct3D12::*;

use super::{CopyUp, retire_release, scatter};

/// A send's pieces, taken buffers' and buffer objects' uploads and fed heap
/// copies, once on a queue: their upload buffers of their own retired.
pub(super) fn retire_copy_batch(
    pieces: Vec<CopyUp>,
    up: Vec<crate::shadow::OwnedSend>,
    heap: Option<(Vec<crate::heapfeed::Queued>, ID3D12Resource)>,
) {
    let mut retired_bytes: usize = pieces.iter().fold(0usize, |acc, c| acc.saturating_add(c.len as usize));
    let mut retired_up: Vec<ID3D12Resource> = Vec::new();
    let mut retired_shadows: Vec<std::sync::Arc<crate::shadow::Shadow>> = Vec::with_capacity(up.len());
    for send in up {
        if send.own_buffer() {
            retired_bytes = retired_bytes.saturating_add(send.len as usize);
            retired_up.push(send.upload);
        }
        retired_shadows.push(send.copy);
    }
    if let Some((queued, _buffer)) = heap {
        for q in queued {
            if q.arena.is_none() {
                retired_bytes = retired_bytes.saturating_add(q.len as usize);
                retired_up.push(q.buffer);
            }
        }
    }
    if !pieces.is_empty() || !retired_up.is_empty() || !retired_shadows.is_empty() {
        retire_release(retired_bytes, (pieces, retired_up, retired_shadows));
    }
}

/// The copy queue: high priority with `LARP_COPY_SCATTER` (the dispatches
/// ahead of the title's for the SMs), else normal.
pub(super) fn copy_queue(device: &ID3D12Device) -> windows::core::Result<ID3D12CommandQueue> {
    let desc = |high: bool| D3D12_COMMAND_QUEUE_DESC {
        Type: crate::allocators::copy_type(),
        Priority: if high { D3D12_COMMAND_QUEUE_PRIORITY_HIGH.0 } else { 0 },
        ..Default::default()
    };
    // SAFETY: plain creations on a live device.
    unsafe { device.CreateCommandQueue(&desc(scatter::compute_copy_queue())) }
}
