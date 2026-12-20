# The console's live view

Since 0.12.181 (slice S0; `runtime-client` 34; the owner's direction that the console shows a
device's screen live, in memory only and never through the disk; the coordinator's rulings of
12-20). The console asks for a view over the one door, with four requests; the pixels come through
a shared memory surface of the layout `actingcommand.live-view.v1`, whose header, slots, words'
numbers and synchronisation are [live-view-surface.md](live-view-surface.md)'s. **In S0 the
Runtime answers each of the four requests `not_implemented`** and records nothing; the shapes,
words and rules below are what the later slices serve. Shapes: `crates/actingcommand-contract`,
`runtime/live_view.rs`.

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
  configuration keys of a later slice.
- `surface.layout` is `actingcommand.live-view.v1` and `surface.slots` 3; `source` (where the
  frames come from as the view opens) and `capture_backend` (the instance's) are closed words.
- All four are general reads that record nothing ([runtime-interface.md](runtime-interface.md),
  "New request kinds"). They are on the UI list ([lab-two-entries.md](lab-two-entries.md) §3) and
  the `lab` entry takes them too; no Lab operation sends them (the operation table's
  `not_exposed`, `unsent`).

## Refusals

- `invalid_live_view_request` (Denied): an `OpenLiveView` whose `request` is past a bound above;
  the contract type names the member (`LiveViewRequestInvalid::member`: `edge.max_edge`,
  `max_fps`, `ttl_ms`). runtime-client refuses such a request before it sends it
  (`runtime_request_invalid`). An alias of the wrong form keeps `invalid_instance_alias`. A
  request with a member of the wrong type, or one its structure does not have, does not decode,
  and the Runtime ends the connection as for every request it cannot decode.
- `not_implemented` (Denied), S0: each of the four, with the operation `live_view_open`,
  `live_view_renew`, `live_view_close` or `live_view_status`; nothing is recorded.
- A later slice that serves a request adds its own refusals then, one code per cause with the
  cause's detail in a value: too many views, an instance with no source of frames, a surface that
  cannot be made, an original size not known yet, a view that is unknown or over.

## The words of a view

| `state` | Meaning | With it |
|---|---|---|
| `live` | frames come at the cap | — |
| `following_work` | work holds the device and its backend gives no second reader: frames come only when the work takes one | `until_unix_ms`, when known: the work's host deadline. **An upper bound, never an estimate** of when the work ends (the coordinator's rulings of 12-20, item 12) |
| `paused` | no frames come | `pause`: `host_busy`, `instance_fenced`, `device_lent`, `session_closed`, `backend_not_streaming`, `capture_failed` (with `until_unix_ms`, the next try) |
| `ended` | the view is over; nothing comes after it | `end`: `closed`, `expired`, `connection_closed`, `instance_removed`, `runtime_stopping`, `stream_failed`, `geometry_outgrew` (a frame grew past the surface: open a new view), `internal_failure` |

- A pause comes only with `paused` and always with it, an end only with `ended` and always with
  it; `until_unix_ms` only under `following_work` or `paused`.
- There is no pause for a device another application on it holds: the view is the device's.
- A lower frame rate is no pause: `fps_cap` (0 to 60) says it, and `fps_cap_reason` why:
  `requested`, `backend`, `performance_level` or `work_cadence`.
- `source`: `work` (frames work takes, given to the view as well), `stream` (the newest frame of the
  backend's stream), `idle` (frames taken for the view while no work holds the device).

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
