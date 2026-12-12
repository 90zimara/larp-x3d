//! `LARP_PRESENT_FAST` (on by default; `=0` turns it off): the present's own list
//! ([`Host::execute_own`]) sent the short way.
//!
//! Ported from larpcity/larp #1448 by ExzoTikStyle (GPL-3.0-or-later), adapted: the present's
//! copy records only with plain D3D12 calls (the presented texture, the planes, the overlay, a
//! capture), so it holds none of the title's work: no steps, refreshes, shader writes,
//! read-backs, card copies or fills. The full [`Host::submit`] still prepared one for it: the
//! write-watch asking, the texture, small, fed-heap, piece and tile sends, the card copies'
//! sends, and the ranges joined into the line. Those only do work that the next title
//! submission does ahead of its own lists anyway, so here they wait for it.
//!
//! Kept as the full path does them: the sweep before the submission counts as started (its 5 s
//! settle included; there is one at every present), the submission's number, the title's
//! object uploads, the fed heap's cut (its writes in place are numbered by submissions), the
//! order behind the copy queue and behind any compute flight the list touches ([`Touch::of`],
//! [`Host::graphics_lists`]), the signal of sends made, the card zones and the flight on the
//! line. A list that holds any of the title's work (none of the present's does) takes the
//! full path ([`eligible`]).

use std::sync::atomic::Ordering;

use super::{
    FlightTouch, Flight, Host, HostList, LATE_STATS, LINE_MOVED, Late, PreludeNotes, RELAY_MOVED, STARTED, Touch, fail,
    line, submitting, working,
};

/// Whether `list` holds none of the title's work, so it may go the short way.
pub(super) fn eligible(list: &HostList) -> bool {
    let repeat = list.repeat();
    if repeat.again || repeat.syncs || list.released() {
        return false;
    }
    let quiet = {
        let d = list.deferred();
        d.copies.is_empty()
            && d.writes.is_empty()
            && d.backs.is_empty()
            && d.texture_backs.is_empty()
            && d.readbacks.is_empty()
            && d.readback_backs.is_empty()
            && d.open_uses.is_empty()
            && !d.structures
            && !d.ends_at_write
    };
    quiet
        && list.card_fills.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
        && list.card_declared.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
        && list.card_closed.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
}

impl Host {
    /// [`Host::execute_own`] for a list [`eligible`] says holds none of the title's work.
    pub(super) fn execute_own_fast(&self, list: &HostList) -> u64 {
        let queue = crate::queues::GRAPHICS;
        let _phase = crate::vmcalls::enter(crate::vmcalls::Phase::Begin);
        let mut submitted = self.submitted.lock().unwrap_or_else(|e| e.into_inner());
        let was_working = working(true);
        submitting(1, 1);
        self.sweep_before(&mut submitted, true);
        let number = STARTED.fetch_add(1, Ordering::AcqRel) + 1;
        let floor = self.title_ordered(queue, [0; 2]);
        crate::queues::submitted(queue);
        self.object_send(number);
        crate::shadow::preparing(number);
        let mut noted = PreludeNotes::default();
        let mut lists: Vec<Option<windows::Win32::Graphics::Direct3D12::ID3D12CommandList>> = Vec::with_capacity(2);
        if let Some(prelude) = list.prelude(&mut noted) {
            lists.push(Some(prelude));
        }
        crate::cardzones::layers_before(0, queue);
        list.layouts_submitted();
        lists.push(windows::core::Interface::cast(&list.list).ok());
        crate::hudless::submitted(list.take_hudless());
        crate::shadow::take_snapshots();
        // Past the last take of the fed heap's copies (none here; the next title submission
        // takes them): its writes in place are numbered from this submission on.
        crate::heapfeed::cut(number);
        self.sends_signal(&mut submitted, true);
        let touch = Box::new(Touch::of(&[list], None, &noted, submitted[queue]));
        self.graphics_lists(&touch, floor);
        let fence = crate::submitzones::host(|| {
            self.behind_copies(queue);
            self.send_lists(&mut submitted, queue, &lists)
        });
        self.card_sent(queue);
        let fence = match fence {
            Ok(fence) => fence,
            Err(e) => fail(format_args!("the present's copy could not be sent and followed by a signal ({e})")),
        };
        crate::copyback::signalled(number, queue, fence);
        let layers = crate::cardzones::layers_sent(1, queue);
        let sent_at = crate::cardzones::sent_at();
        submitting(0, 0);
        working(was_working);
        {
            let mut line = line();
            line.lists += 1;
            line.line.push(Late::Run(Flight {
                number,
                queue,
                fence,
                lists: Vec::new(),
                order: Vec::new(),
                card: None,
                back: Vec::new(),
                closed: Vec::new(),
                backs: Vec::new(),
                touch: Some(FlightTouch::Ready(touch)),
                layers,
                sent_at,
            }));
        }
        LATE_STATS[0].fetch_add(1, Ordering::Relaxed);
        LINE_MOVED.notify_one();
        RELAY_MOVED.notify_one();
        drop(submitted);
        number
    }
}

#[cfg(test)]
mod tests {
    use super::eligible;

    /// A list recorded with plain D3D12 calls only (the present's copy) goes the short way, is
    /// finished like any flight; one that holds title work does not.
    #[test]
    #[ignore = "requires a hardware D3D12 adapter"]
    fn a_plain_own_list_goes_the_short_way_and_finishes() {
        let host = crate::host::host().expect("LARP D3D12 host");
        let plain = host.new_list().expect("a host list");
        plain.close();
        assert!(eligible(&plain));
        let number = host.execute_own_fast(&plain);
        assert!(number > 0);
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while crate::host::finished() < number {
            assert!(std::time::Instant::now() < until, "the short way's flight never finished");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let titled = host.new_list().expect("a host list");
        titled.end_at_write();
        titled.close();
        assert!(!eligible(&titled));
    }
}
