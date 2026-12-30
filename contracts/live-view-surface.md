# Live view surface, layout v1

Since 0.12.181 (the console's live view, slice S1; the owner's direction, the coordinator's
rulings of 12-20). The crate `crates/live-view-surface` (`actingcommand-live-view-surface`,
Windows only) holds one local named shared memory surface per view: the Runtime writes the newest
frames into it and the console maps it read-only. This page is the surface alone. How a view is
asked for, renewed and closed, and where its frames come from, belong to later slices; no caller
uses the crate yet.

## Name and rights

- The name is `Local\ActingCommand.LiveView.<id>`: `<id>` is 32 lowercase hexadecimal digits, 16
  bytes of the operating system's random source (`fill_system_random`). It holds no alias, serial
  or other device identity. A reader opens only a name of this form.
- The section is backed by the paging file and stands for no file. A section of the minted name
  that exists already is refused, never used.
- Its security descriptor has one DACL entry, inherited by nothing and protected from
  inheritance: the current user, `SECTION_MAP_READ | SECTION_QUERY`. Whoever opens the name, the
  console included, may only read; write access exists only on the handle the creation returned.
  As at the door, this guards against misuse, not against the user's own processes (the owner of
  an object may still change its DACL).
- The frames live in memory only: no file stands for the surface, and the crate reads and writes
  none. The system may page the memory out to the paging file or put it in a crash dump; neither
  is within this guarantee (the coordinator's rulings of 12-20, 14).

## Layout v1

`actingcommand.live-view.v1`: the header (4096 bytes), then three slots of `slot_bytes` each,
slot k at `4096 + k × slot_bytes`; a slot is its header (512 bytes), then the picture. Numbers are
little-endian; a `u64` lies at a multiple of 8, a `u32` at a multiple of 4. Bytes no row names are
zero. Times are Unix milliseconds, 0 for none.

| Header | Offset | Size | Meaning |
|---|---:|---:|---|
| `magic` | 0 | 8 | `ACLVIEW1` in ASCII, written last, when the rest of the header is whole |
| `layout` | 8 | 32 | `actingcommand.live-view.v1`, zero-padded |
| `header_bytes`, `slot_count`, `slot_header_bytes` | 40, 44, 48 | 4 each | 4096, 3, 512 |
| `slot_bytes` | 56 | 8 | header and picture rounded up to a multiple of 4096 |
| `pixel_capacity` | 64 | 8 | `slot_bytes` − 512, the largest picture |
| `view_id` | 72 | 8 | the view's number |
| `latest_seq` | 80 | 8 | `frame_seq` of the newest whole frame; 0 before the first |
| `latest_slot` | 88 | 4 | its slot; `0xFFFFFFFF` before the first |
| `status_seq` | 96 | 8 | the seqlock of `state` to `level` |
| `state`, `pause`, `end` | 104, 108, 112 | 4 each | the words below; a pause only when `paused`, an end only when `ended`, else 0 |
| `fps_cap` | 116 | 4 | frames a second the view is held to now |
| `until_unix_ms` | 120 | 8 | `following_work`: the work's host deadline, an upper bound, never an estimate of when it ends (the coordinator's rulings of 12-20, 12); `paused` by `capture_failed`: the next try |
| `fps_cap_reason` | 128 | 4 | the cap's reason word |
| `level` | 132 | 4 | the performance level's rank, 0 `normal` to 6 `shutdown_requested` |
| `heartbeat_unix_ms` | 136 | 8 | moved by the writer with or without a frame: a still picture keeps it moving |
| `frames_delivered`, `frames_dropped` | 144, 152 | 8 each | frames written; frames the writer's caller left out |

| Slot header | Offset | Size | Meaning |
|---|---:|---:|---|
| `seq` | 0 | 8 | the slot's seqlock |
| `frame_seq` | 8 | 8 | from 1, one more each frame; frame n in slot (n − 1) mod 3 |
| `geometry_seq` | 16 | 8 | 1 at the first frame; one more whenever the sizes, stride, pixel format, scale or geometry differ from the frame before |
| `source_seq` | 24 | 8 | the stream's own number when `source_seq_present` is 1 |
| `captured_at_unix_ms`, `written_at_unix_ms` | 32, 40 | 8 each | when the frame was taken; when the writer put it here |
| `source`, `source_seq_present` | 48, 52 | 4 each | the source word; 0 or 1 |
| `device_width`, `device_height` | 56, 60 | 4 each | the frame the backend gave, device pixels |
| `image_width`, `image_height`, `stride`, `pixel_format` | 64 to 76 | 4 each | the picture; `stride` = width × 4; the pixel format word |
| `scale_num`, `scale_den` | 80, 84 | 4 each | device pixels per picture pixel, neither 0 |
| `geometry_present` | 88 | 4 | 0, or 1 and the geometry members below hold the frame's geometry (never its source, which names a device) |
| `logical_display_width`, `logical_display_height` | 92, 96 | 4 each | the logical display |
| `rotation` | 100 | 4 | 0 unknown, 1 to 4 for 0, 90, 180, 270 degrees |
| `transform` | 104 | 4 | 0 none recorded, 1 identity, 2 rotate clockwise 90, 3 rotate counterclockwise 90, 4 flip vertical, 5 crop |
| `crop_x`, `crop_y`, `crop_width`, `crop_height` | 108 to 120 | 4 each | the crop, when the transform is one |
| `safe_insets_present`, `inset_left` to `inset_bottom` | 124, 128 to 140 | 4 each | 0, or 1 and the safe area's insets, device pixels |
| `session_alias_len`, `session_alias` | 144, 148 | 4, 256 | the alias of the instance (the console's application) whose session took the frame, UTF-8, at most 256 bytes as any instance alias; length 0 when not known. A view is the device's, so any application on it may have taken a frame (the coordinator's rulings of 12-20, 8) |
| `run_id` | 404 | 36 | since 0.12.198 (`runtime-client` 45): the run whose capture took the frame, its identifier's text as the ledger's records spell it (`run_` and 32 lowercase hexadecimal digits), ASCII; all zero when no run took it (an observation's or a Lab operation's frame, a picture of a stream) |
| `frame_id` | 440 | 38 | since 0.12.198: the frame's identity in the ledger, the `frame_id` its records link, the same way (`frame_` and 32 digits); all zero for a picture of a stream and a monitor probe's frame |
| picture | 512 | `image_height × stride` | RGBA8, top row first |

`run_id` and `frame_id` lie in bytes that were zero before 0.12.198, so the layout keeps its name: a
reader that does not know them reads every other member as before, and one that does reads a surface
an earlier Runtime writes as naming neither. A frame from the work tap reaches the surface before its
`capture.completed` is recorded, so a reader that asks the ledger at once may find the frame's
records a moment later. Bytes that are neither all zero nor such a text are reported, never read as an
identifier.

For [window control](live-view.md) (`runtime-client` 48) the layout stays v1. A successful
refresh publishes a `work` slot with the target's `session_alias` and its capture's `frame_id`,
no `run_id` and no `source_seq`. Compare the whole read's `frame_id`, `frame_seq` and
`geometry_seq` with the refresh receipt. Neither a slot alone nor `following_work` grants
input. The last slot may still show an earlier picture after its authority has expired.

## Words

Each vocabulary is closed. A number no word has is reported with its vocabulary, never read as a
known word; a status whose members contradict each other is reported too.

| Vocabulary | Words, from 1 |
|---|---|
| `state` | `live`, `following_work`, `paused`, `ended` |
| `pause` | `host_busy`, `instance_fenced`, `device_lent`, `session_closed`, `backend_not_streaming`, `capture_failed` |
| `end` | `closed`, `expired`, `connection_closed`, `instance_removed`, `runtime_stopping`, `stream_failed`, `geometry_outgrew`, `internal_failure` |
| `fps_cap_reason` | `requested`, `backend`, `performance_level`, `work_cadence` |
| `source` | `work`, `stream`, `idle` |
| `pixel_format` | `rgba8` |

A device another application on it holds is no pause: the view is the device's. A lower cap is no
pause either; `fps_cap` and its reason say it.

## Synchronisation

- One writer. For a frame it takes the next slot: it makes the slot's `seq` odd, writes the
  members, the alias and the picture, makes `seq` even (release), then writes `latest_slot` and
  `latest_seq` (release) and counts the frame. With three slots a reader copying one has two
  frames' time before the writer is back.
- A reader reads `latest_seq`, `latest_slot` and the slot's `seq`, copies the slot, and reads
  `seq` again after an acquire fence. An odd `seq`, or two readings that differ, mean the writer
  was in the slot: the read answers "not read" this beat with nothing of its copy, never a torn
  frame. The copy's own `frame_seq` names the frame read. Since 0.12.183 a reader that counts
  frames and needs no picture (the Lab's live view probe) reads the slot's members alone the same
  way, under the same two readings of `seq`, and copies no byte of the picture
  (`SurfaceReader::read_latest_meta`).
- The status members change under `status_seq` the same way; the heartbeat and the counters are
  single members.
- The writer ends a view by writing `ended` with its end word and the last heartbeat, then gives
  its view and handle up. A writer gone without that leaves `ended` with `internal_failure`. The
  system frees the memory once the last view and handle are gone; until then a reader still reads
  the last frame.

## Size

A surface is sized for the largest picture of its tier: an extent (width × height, or the same
turned) or a longest edge (an edge × edge square). The picture's bytes are width × height × 4; a
slot is those and its 512-byte header rounded up to 4096; the mapping is 4096 and three slots.
Every product and sum is checked; an empty picture, an overflow and a total over the caller's
limit are refused. A frame larger than its slot is refused and nothing written: the caller ends
the view with `geometry_outgrew` and the console opens a new one. 1280 × 720: a slot of 3 690 496
bytes, a mapping of 11 075 584; a longest edge of 1280: 6 557 696 and 19 677 184.
