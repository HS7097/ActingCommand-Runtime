# The console's live view

Since 0.12.181 (slice S0; `runtime-client` 34; the owner's direction that the console shows a
device's screen live, in memory only and never through the disk; the coordinator's rulings of
12-20). The console asks for a view over the one door, with four requests; the pixels come through
a shared memory surface of the layout `actingcommand.live-view.v1`, whose header, slots, words'
numbers and synchronisation are [live-view-surface.md](live-view-surface.md)'s. S0 gave the shapes;
**since 0.12.182 (S2) the Runtime serves the four requests** with the frames the device's sessions
take (below); a stream and frames taken for an idle view are later slices'. Nothing is recorded.
Shapes: `crates/actingcommand-contract`, `runtime/live_view.rs`; the hub: `crates/runtime-host`,
`host/live_view.rs`. The coordinator's rulings of 12-20 on S2 (items 1 to 11) shaped what follows.

## Where the frames come from (S2)

- Every frame a session of an application of the device takes (a run, a Lab operation, an
  observation, a monitor probe) is handed by the session's worker to its frame tap the moment the
  backend gave it (`crates/execution-kernel`, `frame_tap.rs`). Its width, height and backend are
  noted then, with or without a view: three numbers, nothing copied.
- Without a view the worker reads one flag beyond that and nothing else. With one, the frame is
  copied into a spare frame the view's writer made beforehand (two of the device's size kept
  ready), never into memory the worker allocates; one copy serves every view of the device whose
  gate is open, and it goes back to the spares once written. A frame that finds no spare large
  enough is left out (`frames_dropped`) and wakes the writer, which makes one. The view's mailbox
  holds the latest frame only.
- **What the copy costs** (item 1). What the work records is unchanged: the same records with the
  same content. While a view of the device is open, each frame any session of the device takes
  costs one copy of the whole frame on the session's worker before it answers (about a millisecond
  for a 1080p frame), so every span that holds a capture includes it: the capture's own span in a
  run's timing and the run's duration. `capture_acquire_us`, measured inside the backend, does not.
  Without a view nothing is copied. A copy or a spare that fails ends the view `internal_failure`,
  and so does a poisoned lock of the tap (item 9): a view is never left without frames silently.
- The view takes a frame only while its gate is open: once a second divided by `fps_cap` has passed
  since the frame it wrote. A frame met by a shut gate, replaced before it was written or left in
  the mailbox at the end is counted in `frames_dropped`. Each view has one writer thread, which
  resamples the frame (nearest neighbour) to RGBA8 within the view's edge, never up, and writes it.
- The configuration's `live_view` section bounds the views ([runtime-config.md](runtime-config.md),
  "The `live_view` section"; nine keys): how many may be open (`max_streams`), the most frames a
  second at each performance level (`fps_by_level`, whose `normal` is the everyday bound; there is
  no other, item 7), the original tier's longest edge. The cap is the request's `max_fps`, or the
  level's when lower (`performance_level`); the level is the highest directive level among the
  device's applications.
- The original tier is sized by the latest frame any session of the device took since the Runtime
  started, whether or not a view was open (item 5); none taken yet is `live_view_frame_size_unknown`.
- `capture_backend` (item 4) is the backend the named application's session uses, read off its
  latest frame, the very backend a run's record names for its frames; before the session's first
  frame, the one its session's open selects (an iOS handset's `acib_screen_capture`, a
  configuration's `adb` as `adb_screencap`). `live_view_unsupported` is kept for an application
  that gives a view no frame it can name.
- The views' memory (item 3): each view's mapped bytes are its open's `surface.bytes`, and
  `LiveViewStatus` lists the views. The daemon's log has one line at each open and each end of a
  view, `live_view_surface_mapped` and `live_view_surface_released`, with `count` (the views open)
  and `mapped_bytes` (the bytes their surfaces map): numbers only. The performance status is as it
  was. A surface is shareable memory the paging file backs.

## One view, one device

A view is a device's (the coordinator's rulings of 12-20, item 8). `OpenLiveView` names an
application (`instance_alias`), and any application on the device may name it; the view shows that
device whichever application's session takes a frame, and the surface's slot names the alias of
that session when it is known. A device another application on it holds is no pause. The frames
are only shown: no frame enters a record, so no application's picture is recorded under another's
name.

## The four requests

| Request | Members | Answer |
|---|---|---|
| `OpenLiveView` | `{instance_alias, request: {edge?, max_fps?, ttl_ms?}}` | `LiveViewOpened {opened: {view_id, surface: {name, bytes, slots, slot_bytes, header_bytes, layout}, source, capture_backend, fps_cap, fps_cap_reason, expires_at_unix_ms}}` |
| `RenewLiveView` | `{view_id}` | `LiveViewRenewed {renewed: {view_id, expires_at_unix_ms}}` |
| `CloseLiveView` | `{view_id}` | `LiveViewClosed {closed: {view_id, frames_delivered, frames_dropped}}` |
| `LiveViewStatus` | `{view_id?}` | `LiveViewStatusRead {status: {views: [{view_id, instance_alias, state, pause?, end?, until_unix_ms?, fps_cap, fps_cap_reason, frames_delivered, frames_dropped, last_frame_age_ms?}]}}` |

- Every structure refuses an unknown member. `view_id` is an unsigned 64-bit number, the
  surface's own. `LiveViewStatus` without `view_id` lists the views its connection opened.
- `request`: `edge` is `{kind: scaled, max_edge}`, the longest edge 320 to 1280 pixels, never
  scaled up, or `{kind: original}`, the device's own size, the surface sized by the latest frame;
  `max_fps` is 1 to 60; `ttl_ms` 2 000 to 30 000. Absent, they are scaled 1280, 60 and 6 000. These
  bounds are the contract's (`MIN_LIVE_VIEW_MAX_EDGE`, `MAX_LIVE_VIEW_MAX_EDGE`,
  `MAX_LIVE_VIEW_FPS`, `MIN_LIVE_VIEW_TTL_MS`, `MAX_LIVE_VIEW_TTL_MS`); how many views may be open
  at once, the original tier's largest size and the frame rate each performance level allows are
  the `live_view` section's keys (S2).
- `surface.layout` is `actingcommand.live-view.v1` and `surface.slots` 3; `source` (where the
  frames come from as the view opens) and `capture_backend` (the backend the instance's session
  uses, above) are closed words.
- All four are general reads that record nothing ([runtime-interface.md](runtime-interface.md),
  "New request kinds"). They are on the UI list ([lab-two-entries.md](lab-two-entries.md) §3) and
  the `lab` entry takes them too. Since 0.12.183 the Lab's debugging row `live-view probe`
  (`ac_live_view_probe`) sends all four, and no other row does: it opens a view of a device, reads
  its surface for some seconds without copying a picture, renews it each third of its lease and
  closes it, answering numbers and words only ([lab-two-entries.md](lab-two-entries.md) §9.3, "A
  live view probe"; the coordinator's rulings of 12-20 on the probe). Since S2 each completes with
  its own success code:
  `request_open_live_view_completed`, `request_renew_live_view_completed`,
  `request_close_live_view_completed`, `request_live_view_status_completed`.
- Only the connection that opened a view renews or closes it (item 8); another connection that
  names it is answered `live_view_unknown`. `LiveViewStatus` with a `view_id` reads any
  connection's view.

## Refusals

- `invalid_live_view_request` (Denied): an `OpenLiveView` whose `request` is past a bound above;
  the contract type names the member (`LiveViewRequestInvalid::member`: `edge.max_edge`,
  `max_fps`, `ttl_ms`). runtime-client refuses such a request before it sends it
  (`runtime_request_invalid`). An alias of the wrong form keeps `invalid_instance_alias`. A
  request with a member of the wrong type, or one its structure does not have, does not decode,
  and the Runtime ends the connection as for every request it cannot decode.
- S2's refusals, each Denied, one code per cause, nothing recorded (operation `live_view_open`,
  `live_view_renew`, `live_view_close` or `live_view_status`): `live_view_streams_exhausted`
  (`limit_count`, `live_view.max_streams`); `live_view_unknown` (a renew or a close of a view not
  open for the request's connection, another connection's included; a status of a view the
  Runtime does not know); `live_view_surface_failed` (`live_view_surface_step`, the step that
  failed: a system call of the surface word for word, `size`, `name`, `initial_status`, `layout`,
  `writer_thread` or `platform`; `os_error` when the system refused, item 10);
  `live_view_frame_size_unknown` (an original view of a device none of whose sessions has taken a
  frame since the Runtime started); `live_view_frame_too_large` (`frame_width`, `frame_height`,
  `limit_count`, `live_view.original_max_edge`); `live_view_unsupported` (an application that
  gives a view no frame it can name: its session's frames are a simulation's, or the capture its
  session would open is none this build implements). An unknown application keeps
  `instance_unknown`, and an open during the shutdown `runtime_stopping`.

## The words of a view

| `state` | Meaning | With it |
|---|---|---|
| `live` | frames come at the cap | — |
| `following_work` | work holds the device and its backend gives no second reader: frames come only when the work takes one | `until_unix_ms`, when known: the work's host deadline. **An upper bound, never an estimate** of when the work ends (the coordinator's rulings of 12-20, item 12) |
| `paused` | the view's own source gives no frame; a frame another reader takes of the device meanwhile is still shown, within `fps_cap` (item 6) | `pause`: `host_busy`, `instance_fenced`, `device_lent`, `session_closed`, `backend_not_streaming`, `capture_failed` (with `until_unix_ms`, the next try) |
| `ended` | the view is over; nothing comes after it | `end`: `closed`, `expired`, `connection_closed`, `instance_removed`, `runtime_stopping`, `stream_failed`, `geometry_outgrew` (a frame grew past the surface: open a new view), `internal_failure` |

- A pause comes only with `paused` and always with it, an end only with `ended` and always with
  it; `until_unix_ms` only under `following_work` or `paused`.
- There is no pause for a device another application on it holds: the view is the device's.
- A lower frame rate is no pause: `fps_cap` (0 to 60) says it, and `fps_cap_reason` why:
  `requested`, `backend`, `performance_level` or `work_cadence`.
- `source`: `work` (frames work takes, given to the view as well), `stream` (the newest frame of the
  backend's stream), `idle` (frames taken for the view while no work holds the device).
- In S2, read at each wake of the view's writer and at each request: `paused` `instance_fenced`
  while an application of the device is fenced, `device_lent` while one is lent, `host_busy` while
  the device's level allows 0 frames a second (by default `suspended` and `shutdown_requested`, the
  levels that defer dispatch); otherwise `following_work` while a lease holds the device, and
  **`paused` `backend_not_streaming` while none does** (no work runs, and no stream or frame taken
  for the view exists yet). Under every pause a frame another reader takes of the device (an
  observation, a monitor probe) is still shown, within the cap: only `host_busy`, whose cap is 0,
  shows none. `until_unix_ms` is not known in S2.
- A view ends `closed`, `expired`, `connection_closed`, `instance_removed` (the application it named
  was removed), `geometry_outgrew`, `runtime_stopping` (the shutdown, before the connections end)
  or `internal_failure` (its mailbox, its spares, its writer or its thread failed, or a lock of
  the tap was poisoned); the failure of one view ends that view alone. An ended view is told to
  `LiveViewStatus` until the connection that opened it closes.

## Lease and heartbeat

- A view lives `ttl_ms` from its open and from each renew (`expires_at_unix_ms`); the console
  renews it about every third of that. A view not renewed in time ends `expired`.
- When the connection that opened a view closes, the view ends at once, `connection_closed`. A
  client that reconnects finds its old view unknown and opens a new one.
- The surface's heartbeat moves about every 250 ms with or without a new frame, so the console
  tells a still picture (the heartbeat moves) from a stopped writer (it stops).
- Nothing of a view is kept: the table of views lives in the Runtime's memory and ends with it, no
  frame reaches the ledger, a file or the frame store, and nothing outlives a restart. The paging
  file and crash dumps are outside this guarantee (the coordinator's rulings of 12-20, item 14).
