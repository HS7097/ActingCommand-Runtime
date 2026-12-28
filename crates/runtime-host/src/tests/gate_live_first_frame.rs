// SPDX-License-Identifier: AGPL-3.0-only

// The console's live view: the first frame of a device no session took a frame of since the
// Runtime started, while a view of it is open (since 0.12.190; contracts/live-view.md, "Where the
// frames come from"), on a real host with a fake device and the Runtime's manual clock, the
// console's side read through the surface crate's reader. Each observation takes one frame of the
// device. The kernel's side is execution-kernel's gate of this name.
// - lff_h1: the view opened first, then two observations, each in the cap's turn: both frames are
//   on the surface, the very first included, and none is dropped.
// - lff_h2: the display is turned between the two: both are on the surface in their own size, none
//   dropped.
// The first frame after a stream stopped, on a device none was taken of, is gate_live_view_s6's
// h15. No test reads the wall clock or sleeps; the view's writer reads the manual clock, and once a
// test moved it, the test waits, within a bound, until the writer is done with what it began before.

use super::gate_live_view_s2::{
    ALIAS, FRAME, configured_state, connection, latest_frame, lone_host, longest_lease,
    manual_clock, observe, open_of, reader_of, status_of, writer_served,
};
use super::*;
use actingcommand_live_view_surface::SurfaceReader;

/// A view opened on a device no session took a frame of.
struct Watched {
    clock: Arc<ManualRuntimeClock>,
    state: Arc<FakeState>,
    host: RuntimeHost,
    ids: IdentifierIssuer,
    console: ConnectionId,
    view_id: u64,
    reader: SurfaceReader,
    /// Kept while the host runs on it.
    _root: TempDir,
}

impl Watched {
    fn open(console: u64) -> Self {
        let root = TempDir::new().expect("tempdir");
        let clock = manual_clock();
        let state = configured_state();
        let host = lone_host(&root, &clock, Arc::clone(&state));
        let ids = IdentifierIssuer::new().expect("identifier issuer");
        let console = connection(console);
        let opened = open_of(&host, &ids, console, ALIAS, longest_lease());
        assert_eq!(
            state.capture_count.load(Ordering::Acquire),
            0,
            "no session took a frame of the device"
        );
        Self {
            clock,
            state,
            host,
            ids,
            console,
            view_id: opened.view_id,
            reader: reader_of(&opened),
            _root: root,
        }
    }

    /// The view's frames written and dropped, read now.
    fn counts(&self) -> (u64, u64) {
        let status = status_of(&self.host, &self.ids, self.console, self.view_id);
        assert_eq!(status.end, None, "{status:?}");
        (status.frames_delivered, status.frames_dropped)
    }

    /// An observation takes one frame of the device; the view's counts after it.
    fn observed(&self) -> (u64, u64) {
        observe(&self.host, &self.ids, self.console, ALIAS);
        self.counts()
    }

    /// The clock past the cap's interval, and the view's writer done with any serve it began before
    /// (`writer_served`): from the view's next serve on its gate stays open for a frame.
    fn past_the_interval(&self) {
        self.clock.advance(1_000);
        writer_served(&self.clock, self.view_id);
    }

    /// The size of the device's frame the surface shows.
    fn shown(&self) -> (u32, u32) {
        let device = latest_frame(&self.reader).meta.device;
        (device.width(), device.height())
    }
}

#[test]
fn lff_h1_a_view_opened_before_the_devices_first_frame_shows_it_and_the_next() {
    let view = Watched::open(4_701);
    assert_eq!(view.observed(), (1, 0));
    assert_eq!(view.shown(), FRAME);
    // Past the cap's interval the view, read, takes a frame again.
    view.past_the_interval();
    assert_eq!(view.counts(), (1, 0));
    assert_eq!(view.observed(), (2, 0));
    assert_eq!(view.shown(), FRAME);
    view.host.close().expect("close host");
}

#[test]
fn lff_h2_the_display_turned_after_the_first_frame_drops_none() {
    let view = Watched::open(4_702);
    assert_eq!(view.observed(), (1, 0));
    assert_eq!(view.shown(), FRAME);
    let turned = (FRAME.1, FRAME.0);
    *view
        .state
        .physical_task_extent
        .lock()
        .expect("fake physical task extent") = Some(turned);
    view.past_the_interval();
    assert_eq!(view.counts(), (1, 0));
    assert_eq!(view.observed(), (2, 0));
    assert_eq!(view.shown(), turned);
    view.host.close().expect("close host");
}
