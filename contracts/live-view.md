# The console's live view

Since 0.12.181 (slice S0; `runtime-client` 34; the owner's direction that the console shows a
device's screen live, in memory only and never through the disk; the coordinator's rulings of
12-20). The console asks for a view over the one door, with four requests; the pixels come through
a shared memory surface of the layout `actingcommand.live-view.v1`, whose header, slots, words'
numbers and synchronisation are [live-view-surface.md](live-view-surface.md)'s. S0 gave the shapes;
**since 0.12.182 (S2) the Runtime serves the four requests** with the frames the device's sessions
take (below), and **(S3) shows a device whose capture backend keeps a continuous stream from that
stream** ("The stream", below); **since 0.12.185 (S6) the Runtime may open a stream of an emulator
for its views alone** ("The managed stream", below; for no application by default); **since 0.12.194
(S5) that a view opened and that it ended are recorded** ("The two records of a view", below).
The four reads confer no input authority. A separate instruction controls a video window
(`runtime-client` 48, "Window control" below; since 0.12.206, `runtime-client` 57, on the video itself,
"Control on the live video" below). Shapes:
`crates/actingcommand-contract`, `runtime/live_view.rs`, `runtime/live_view_control.rs` and
`event/payload/live_view_ended.rs`; the hub: `crates/runtime-host`, `host/live_view.rs`,
`host/live_control.rs`, `host/live_view_record.rs` and
`host/display_stream.rs`, and for presses on the video `host/live_video.rs`, `host/live_press.rs` and
`host/live_picture.rs`; the stream's handle: `crates/device`, `capture/live_stream.rs`. The
coordinator's rulings of 12-20 on S2 (items 1 to 11), on S3 (items 1 to 12) and on S6 (items 1 to 9),
and of 12-25 on the S6 review, shaped what follows.

## Read-only video windows (`runtime-client` 47)

The console opens a separate connection for each window. On that connection it sends
`OpenLiveView` with the selected application's `instance_alias` and `request.window_for` set to
its `instance_id` from `Status`. The edge must be `scaled`; omitting it selects 1280. The other
three requests, all four answers, the lease, the two records and the surface layout stay the
same. Opening a window neither pauses work nor gives control of the device.

- **Target.** The alias and id must still name the same instance (otherwise `instance_unknown`).
  The Runtime must have a bound Android handset or a resolved emulator it considers running
  (otherwise `live_view_unsupported`; for an iPhone see its own section). The window stays on that
  binding. Removing the instance,
  losing the binding or replacing the device ends the window `instance_removed`, even if the
  alias is reused. This includes a changed emulator port or a discovered emulator that stops.
- **Discovered emulators.** Before opening or reopening video for a window, and before a window
  first displays a stream that another view or a session already has, the Runtime checks the
  emulator's current name, running state and port against the same registration. A different
  name needs an immediate second reading; the second answer replaces the whole first one.
  A conflicting port is decisive even without a name. A confirmed stop or conflict retires
  the old windows and revokes their control on that binding. A new window can verify a
  restart under the same name and port without
  resuming work or requiring a self-check. An inconclusive check ends only the requesting
  window `stream_failed`. This read does not change work, pauses or any session.
  Video checks run off the request and writer threads, at most one at a time per device. Concurrent
  first readers of the same source and registration share a check; later windows check anew.
- **While watching.** The open answers `source: stream` and `capture_backend: scrcpy`, even while
  starting the stream. Wait for an actual picture on the surface. The window follows an existing
  session stream when available, otherwise it asks for the device's shared read-only stream
  without requiring an entry in `live_view.display_stream.instances`. It never subscribes to
  work captures. While waiting for video the window is `paused` with
  `backend_not_streaming`, or the applicable `host_busy`, `instance_fenced`, `device_lent` or
  `capture_failed` (with the next try's `until_unix_ms`). There is no screenshot fallback.
- **Withdrawal.** Closing, expiry, a lost connection and every other end withdraw this window's
  demand. Once the last window lets go, the Runtime cancels an opening or starts closing the
  managed stream immediately unless an ordinary preview still needs it or its own `linger_ms`
  has not elapsed. A window does not extend that deadline and never closes a session's stream.

Send `window_for` only to a Runtime whose manifest includes revision 47. An earlier one rejects
the unknown member by closing the connection. An ordinary preview, including the Lab probe without
`--window`, omits the member and keeps its previous wire bytes and behaviour. The tap, original tier and
configured stream rules below describe ordinary previews.

## An iPhone's window (`runtime-client` 54)

Since 0.12.205. An iPhone has no video yet. Its window waits, and whoever takes control sees and
touches the phone by the existing screenshots and gestures of `acib`, under the lease rules below.

- **Opening.** Beside `window_for` send `ios_window: true`, only to a Runtime whose manifest
  includes revision 54, with a `ttl_ms` of 20 000 to 30 000. Without the member a bound iPhone's
  window stays `live_view_unsupported`; for any other device it changes nothing. The open answers
  `source: work` and `capture_backend: acib_screen_capture`. The window is `paused`
  `backend_not_streaming` until it is controlled: say that there is no video, do not say that it is
  coming.
- **A phone that streams its screen.** The end of any of `acib`'s gestures stops every stream of
  the phone, another program's too. So before the window opens the Runtime reads whether the phone
  streams its screen (`acib hid-probe --usb-only`), for up to 12 s, and opens it only on a clear no.
  Work that asks for the phone meanwhile waits in the queue and is granted right after the look, so
  the two are never on the phone at once. While somebody has the phone already (work of the
  Runtime, whose gestures stream, or another look) or it is fenced, the Runtime does not ask, the
  window opens all the same and its answer says `phone_unchecked: true`: say that the phone was not
  looked at yet. The first refresh of a takeover looks. A stream that a
  Runtime killed in a gesture left behind is not recorded; the next start finds it here and refuses.
- **The phone is there.** Nothing watches an iPhone's connection, so the Runtime looks for it over
  USB before each refresh and each gesture (`acib devices`), and at the first refresh of a takeover
  also whether its screen is streamed. A phone unplugged, or plugged in again since that first look,
  has lost the control, as an Android handset whose link went down has. The read of the interface's
  orientation and the gesture after it go over USB alone too (`--usb-only`): a phone unplugged in
  between is not pressed over the network.
- **One picture, one gesture.** No finger lands on a picture older than
  `live_view.control.ios_picture_max_age_ms` (10 s by default, 4 to 60), its age counted
  from before its capture. Nothing calls a gesture's program back once it started, and it may take
  3 s before its press, after which it presses nothing; so it starts only within that age less 3 s
  (7 s by default), which is the `expires_at_unix_ms` of the refreshed picture. What the
  looks before it take counts. Too old is `live_view_control_frame_stale`, no gesture started, and
  the control stays: refresh. Which way the
  interface is turned is read once right before the gesture; a phone turned since its picture is
  refused `capture_frame_stale` and the control stays. **Nothing looks for another application or a
  system dialog in front since the picture**, as for every input of an iOS handset
  ([device-binding.md](device-binding.md), "What follows from it"): one of the same orientation gets
  the press.
- **An attempt that pressed nothing** is not repeated as a run's is. It is Denied, recorded
  `not_performed`, and the control stays for a fresh picture: `live_view_control_frame_stale` when it
  ran out of the time before its press, otherwise `input_backend_operation_failed`, both caused by
  `input_ios_failed` with its `ios_input_problem`. A phone's input that could not be opened
  (`input_backend_open_failed`) gives the control back as on any device.
- **Time left.** For the same reason a gesture is sent only while the
  grant and the window both last longer than the time to its latest lift: 4 s plus the press (50 ms
  for a tap, `duration_ms` for the others). Renew the window before a gesture, not during one.
- **Refusal.** A phone that is not ready is `live_view_phone_unready` (Denied), with `alias` and
  `live_view_phone_state`: `screen_streamed`, `stream_unknown`, `not_on_usb`, `plugged_again` or
  `unread` (why in `ios_front_problem` and `acib_problem`). At an open there is no window; under
  control nothing was sent and the control was given back: take it over again. Only `unread`, which
  says nothing of the phone, leaves the control where it is: refresh. To clear a stream
  nobody owns, run a gesture of a task on the phone or safely reset its application.
- **A look that cannot be ended** fences the instance (`instance_resources_fenced`, Failed, caused by
  `live_view_phone_unready`), since its program may still be on the phone. No recovery ladder starts
  for it, whatever `rules.direct_runs` says, since a ladder would end and start the application: the
  instance waits for a person (`instance_resources_fence_awaiting_person`, `resource_fence` with
  `awaiting_person` in the status), with the Runtime's own rechecks, and a self-check that passes
  lifts the fence.

Neither look changes anything on the phone, and no command of a window locks it, wakes it or
presses its buttons.

## Window control (`runtime-client` 48)

Send `LiveViewControl {instance_alias, view_id, action}` only when the Runtime advertises
revision 48. It is a general instruction on the UI list, even for a poll. Use the connection
that opened this `window_for` view and its original alias. A status read on another connection
cannot transfer the window. An ordinary preview cannot be controlled.

The wire operation is `live_view_control`. The action, gesture and answer each use a `kind`
tag and reject unknown members. A successful receipt is `completed` with
`request_live_view_control_completed`. Except for input, the result is
`live_view_controlled {answer}`; every answer includes `view_id` and `control_id`.
The latter is the `RequestId` of the initial takeover. Later calls have their own request ids.
The Runtime keeps the scheduler's separate queue id, holder and lease token private.

| Action and members | Successful answer and additional members |
|---|---|
| `take_over` | `waiting {expires_at_unix_ms}` while queued or awaiting handoff, or `held {expires_at_unix_ms, capabilities}` for the lease |
| `poll {control_id}` | `waiting` or `held` for that same takeover |
| `refresh {control_id}` | `refreshed {frame_id, frame_seq, geometry_seq, expires_at_unix_ms}` for one input frame |
| `input {control_id, frame_id, frame_seq, geometry_seq, gesture}` | result `input_committed {action_id}` and the original input's terminal record |
| `release {control_id}` | `released` after cancelling the wait or returning the grant |

**Taking and returning control.** The Runtime admits at most one window takeover per device
group through the normal lease queue. Work in progress can finish. Even after the scheduler
grants the lease, the previous run must finish settling. Take over only once the window's surface
shows `live` (an iPhone's, which has no video, never does: take it over while it waits): a first refresh that meets the check a window's video opens with (above, "Discovered
emulators") is refused `live_view_control_unavailable`, and the takeover ends with it. A `waiting`
window stays in video mode with input and refresh disabled. Its deadline is the current queue or
lease deadline.
Poll its id; do not submit another takeover. Only `held` confirms exclusive control of the
group. Renew the view separately: its heartbeat and `RenewLiveView` extend neither deadline.
Control never changes existing scheduling pauses, including `instance.added`. A hold awaiting
handoff, an expiring pause, a fence or a loan on a member can prevent control of the group.

**The two deadlines** (since 0.12.205; the shapes are revision 48's).

- *Waiting behind a run.* The wait lasts as long as the run that holds the device can keep it:
  to the end of that run's lease and `host_claims.run_end_grace_ms` after it, and a minute at
  least. It moves on when the run renews its lease or another run queued before follows it, so
  read it again at each `poll`. It is an upper bound, never an estimate: a run that ends sooner
  hands the device on at once. While the window is in the queue the deadline never becomes
  shorter. Once the run has handed the device on and still settles, the answer is `waiting` with
  the end of the window's own new lease, which can be sooner than the deadline shown before. The
  window waits behind runs alone: somebody else's control, a self-check, a reconnect or a recovery
  is still `live_view_control_busy` at the takeover.
- *Holding the device.* The grant is the hold time, `live_view.control.hold_ms` (120 seconds by
  default, 60 to 1 800). What a person does renews it to that time from then, but only once less than
  half of it is left: a `refresh`, or a gesture on a current picture. So **the device comes back half
  the hold time to the whole of it after the last thing a person did**, 60 to 120 seconds by default:
  an act 59 seconds into the grant renews nothing, and the grant ends at 120. A `poll`,
  `RenewLiveView` and a gesture refused as stale renew nothing. Poll for the new deadline.
- *Refreshes alone* renew the grant for `live_view.control.refreshes_alone_ms` (five minutes by
  default, 0 to an hour; 0: a refresh never renews), counted from `held` or from the last gesture
  on a current picture. After that a `refresh` still answers its picture while the grant lasts and
  renews nothing: the grant ends at the deadline it has, at most a hold time after that, and the next
  work goes on. A gesture on a current picture renews it as before and starts the time anew. The
  Runtime cannot tell a console's timer from a person, so **send `refresh` only for what a person
  does** (the one after a gesture included): a console that
  refreshes on a timer keeps the device from all other work for that time with nobody at it.
- *The settings.* Since 0.12.206 these times and a picture's greatest age (below) are keys of the
  configuration ([runtime-config.md](runtime-config.md), "The `live_view` section"). A window keeps
  the values it opened with for every takeover of it, so read each deadline off the answers, never
  off a number here. Three things the settings cannot do: a picture ends with its window's lease, 30
  seconds at most, so an iPhone's picture set to last longer than that does not; one set to last 4 to
  6 seconds leaves hardly any time to press, since 3 of them are the command's; and an `input` whose
  gesture is longer than half the hold time can be refused `live_view_control_unavailable`, since the
  grant is not renewed before less than that is left.

**A battle that runs out** (since 0.12.205; [scheduling-pause.md](scheduling-pause.md)). One
expiring pause does not prevent control: the Runtime's own `takeover.running_out`, under which
a battle handed over runs out. The pause stays as it is, reason and deadline. The Runtime's looks at
the battle, and the pause's end should its deadline come, wait while the window holds the
device and go on once it is handed back. The looks then count anew: only two of them after the
window show the battle over, and a battle they find paused is not resumed, since the person may
have paused it. A look under way at the takeover is `live_view_control_busy` for a moment: try
again. Any other window that hands back in the middle of a battle leaves it to the next work, as a
normal takeover does: the Runtime does not look at what the screen shows then, and its answer
cannot say so.

For **Hand back** (交还) or closing the window, disable input first and call
`RuntimeClient::close_device_window(view_id)` once on the owning connection. It sends one
`CloseLiveView`, allowing for backend close and transport. Closing withdraws this window's
video demand and cancels its own queue entry or returns its lease. Do not send `release` first:
that would resume video.
Use `LiveViewControl` with `release` only to cancel control and explicitly keep watching.
Window expiry, disconnect, rebinding, loss or expiry of the grant and host shutdown also
revoke this authority. Cleanup cannot cancel another holder, resume a paused application
or close another viewer's stream.

After the dedicated connection opens a window, a dropped renewal, status or close receipt
leaves the original transport error latched. The client neither reconnects nor infers that
the operation is unsupported. Keep input disabled, discard the failed connection and do not
resend an unconfirmed command. A new window needs a new connection and a new takeover.
An ordinary preview keeps its previous compatibility handling.

**Which picture to use.** A grant lists four booleans in `capabilities`: `tap`, `long_tap`,
`swipe`, `back`. At least one must be true. Capture and input must be paired on the same
display (MuMu `nemu_ipc`, an Android handset's `acipb`, or an iPhone's `acib_screen_capture` with
`acib_touch`, both of its main display). Neither equal sizes nor a display
number alone establishes that. The grant applies only to this Runtime epoch and binding.
Offer a gesture only when its flag is true, including for Back.

The grant discards this window's video confirmation. Before the first control capture of
a discovered emulator, the Runtime checks the original registration again, independently
of any video check before the grant. Returning to video starts a new viewing period. Even a
late result for the same stream and registration cannot authorize it or end it on failure.
Other windows can keep using a shared stream.

Losing a handset link revokes the whole group's control. Seeing `device` again does not
restore it. Each member needs a stable current link and successful preparation or a complete
self-check on that link. A stored result or one spanning a disconnect does not count.
If preparation was skipped solely because of an existing `released` pause without a deadline or,
since 0.12.205, the Runtime's own `takeover.running_out`, the first refresh under the grant closes
any retained session of the target before capturing afresh. The host checks the grant again after
the close. This exception does not cover a failed check. A window's successful opens are recorded
but never restore scheduling readiness, lift a pause or prepare a sibling's session.

While held, only this window leaves the stream. Its status is `following_work`, without
`until_unix_ms`. The last image can still be visible. Ask for a refresh, then read a whole
`work` frame from the [same surface](live-view-surface.md). Require its `frame_id`,
`frame_seq` and `geometry_seq` to match the **same** successful answer. The frame is a capture
made under the held lease, never a video picture. The Runtime checks its age, geometry,
session and ownership again at input: a gesture starts only while the picture is younger than
`live_view.control.picture_max_age_ms` (3 s by default, 0.5 to 30; an iPhone's has its own, above),
counted from before its capture. That is the answer's `expires_at_unix_ms`, sooner where the grant
or the window ends first. A refresh invalidates the previous reference even if
the new capture fails. Use a frame once: after a stale reference or an out-of-bounds gesture
the client must also refresh. A moving heartbeat or an unchanged picture does not renew it.

**Gestures.** Send `tap {x, y}`, `long_tap {x, y, duration_ms}`,
`swipe {from_x, from_y, to_x, to_y, duration_ms}` or `back` (no key argument).
The points are zero-based pixels of the surface image, measured from its upper left.
Undo the window's zoom and padding first. For image size `w × h` and captured size `W × H`,
the Runtime samples `(floor(x * W / w), floor(y * H / h))` for each point. It rejects points
outside the picture and does not flip an already oriented image again.

Keep only one control operation in flight. Until an `input` is answered send nothing at all on the
connection, a renewal of the window included: just before the gesture the Runtime looks whether the
client is still there, and the bytes of any other request hide that. The gesture is then not made
(`live_view_control_invalid`) and the control is over. So renew first, then send the gesture.
After input, check the original terminal outcome before requesting another picture. A committed
receipt identifies the action; it does not by itself establish the physical effect. On a timeout,
disconnect, mismatched receipt or unknown effect, lock input and reconcile the original action.
Never resend a gesture.
Before first contact the Runtime checks the original connection and whether the actual
gesture plan fits the remaining control and window time. A confirmed ACIPB refusal during
the initial input handshake or before Down executes is recorded as `not_performed`.
An opening failure retains its original cause and cleanup. Missing replies, unconfirmed
opening cleanup and failures after contact cannot establish that nothing ran.
The [client wait](input-receipt-wait.md) does not extend any deadline on the host.

**Refusals.** A zero `view_id`, `frame_seq` or `geometry_seq`, an unsigned coordinate above
2147483647 or a duration outside 1 to 60000 ms is `invalid_live_view_control`.
An invalid alias keeps `invalid_instance_alias`. The host distinguishes:

| Code | Meaning |
|---|---|
| `live_view_control_invalid` | No matching window, connection, binding or control id |
| `live_view_control_busy` | Conflicting operation or incomplete handoff |
| `live_view_control_unavailable` | The group is unavailable, or a surface failure ended this window. Of an `input` also: its gesture takes as long as the window or the grant has left, or longer, and then the control stays; `poll` tells which |
| `live_view_control_expired` | Queue or lease deadline passed |
| `live_view_control_lost` | Grant preempted or revoked. Of an `input` also: just before the finger no more time was left of the window or the grant than its gesture takes; nothing was pressed, and the Runtime ended the control |
| `live_view_control_unsupported` | Unproven display pairing or unsupported gesture; on the live video (below), a touch that does not read its screen |
| `live_view_control_frame_stale` | No fresh, matching, unused capture and geometry |
| `live_view_control_point_outside` | A point is outside the refreshed image |

Use the receipt state as well as the code. A refusal before input is not a failed device
write. A surface write failure ends the affected window; a backend failure retains its own
outcome. Control uses the normal command, lease, capture and input records, including the input intent
and outcome. These are separate from the two records of watching a view. The window saves
neither video nor a screenshot file; control on the live video (below) stores pictures of its presses.

## Control on the live video (`runtime-client` 57)

Since 0.12.206 a window can act on the video it shows: the person takes the device over, the video goes
on, and a press is made on the frame that was on the surface. There is no picture to ask for first. It
is a second kind of window control beside the one above, and **everything above about taking, holding
and returning a device holds for it too**: one window a device group, the queue, the two deadlines, the
settings read as the window opens, the pauses left as they are, the links and bindings that end it. A
control is of the kind that began it. An action of the other kind is `live_view_control_invalid` and
changes nothing of the control.

**Which kind.** Send `take_over_video` only to a Runtime that advertises revision 57, since an earlier
one ends the connection at an action it does not know, and only in a window whose open answered
`source: stream`. Three are refused:

- an iPhone's window: use `take_over`;
- an application on a display of its own (`live_view_control_other_display`): `take_over` can be tried;
- a device whose touch is neither MuMu's `nemu_ipc` nor an Android handset's `acipb`
  (`live_view_control_unsupported`). `take_over` is no way round: it needs the same touch and refuses
  with the same code. Try it once at most, then say that this device can be watched and not controlled.

How the device's pictures are captured does not matter here. It does to `take_over`, which takes only
a device whose pictures come by the same backend as its touch, `acipb` on a handset: where they do not,
it is `live_view_control_unsupported` there too, and no way out of a video that does not come back.

| Action and members | Successful answer and additional members |
|---|---|
| `take_over_video` | `waiting` or `held`, as `take_over` answers |
| `press {control_id, frame_seq, geometry_seq, gesture}` | `pressed {action_id, expires_at_unix_ms, picture}`; the receipt's terminal is the input's own record |
| `presence {control_id}` | `present {expires_at_unix_ms, renewed}` |
| `poll`, `release` | as above |

**Taking over.** Before the first `held` the Runtime confirms that the device is the one the window
was opened on, opens its touch (no capture) and reads the screen its presses land on, which has to be
the device's main one: the video shows no other. While another window's check of the same emulator is
under way, or another work is at the device, the answer is `waiting` although the lease is granted:
poll again. A full disk refuses the takeover (`capacity_admission_refused`), and a touch that does not
open or does not answer fails it with its own code; the device is given back either way. The window's
status stays `live` all the time; whether it has the device says `held`, never `following_work`. A
`poll` leaves the video as it is.

- *Only once the window is `live`*, as for the other kind. The Runtime does not look: it can answer
  `held` for a window that shows no video, and then no press is made there until it does.
- *A handset whose capture stays broken* can be taken over on the video at first, since no picture is
  taken of it, and not for ever. About a minute after it was handed back and left alone
  (`scheduling.unavailable_probe.first_interval_ms`; not under a pause) the Runtime checks it again,
  capture and touch. While that check does not pass, both kinds of takeover are
  `live_view_control_unavailable`.

**While it waits**, ask with `poll` and the same `control_id`.

- *How often* is the console's choice: the Runtime has no least interval and no limit. But each `poll`
  leaves three records of its own request in the ledger, the client's command, `command.received` and
  `command.validated` (or `command.rejected`), so every few seconds is enough. Renew the window before
  each one: a window that ran out meanwhile has lost its place.
- *The device does not wait for the `poll`.* Once the run ahead is over it is the window's, no other work
  gets it, and the hold runs from then, not from the `held` that a later `poll` answers: who asks every
  five seconds has up to five seconds less of it.
- *How long at most.* The end is the later of two: a minute from the takeover
  (`scheduler.maximum_queue_timeout_ms`, which no file sets), and the end of the lease of the run that
  has the device plus `host_claims.run_end_grace_ms` (two minutes by default). The second moves as that
  run renews its lease or another one queued before follows it, whether anybody polls or not ("The two
  deadlines", above), so there is no number that bounds it all: go by `expires_at_unix_ms` of the last
  answer. At that time the wait ends by itself, and the next `poll` is `live_view_control_expired`.

**These calls can take long.** `take_over_video`, the `poll` that finds the grant and a `press` can take
tens of seconds when the touch has to be opened ([input-receipt-wait.md](input-receipt-wait.md)), and the
same connection renews no window meanwhile. With little of the window's lease left, renew first, then
send. That holds for a `press` too: it keeps the window for its gesture, but only once the device's
session is there. A handset's touch that has rested for 9 s is opened again after that, on the way of
the press ([device-binding.md](device-binding.md), "The ACIPB backends"): that takes some 1.6 s and
comes out of the margin the window is kept with ("The window lasts for it" and "Too slow on the way",
below).

**A press.** Take one only while the window's status is `live`: while the video is gone, take none at
all. As the finger goes down, remember the frame on the surface: `frame_seq`, `geometry_seq`,
`image_width`, `image_height` and the point in its pixels. Send one `press` once it is lifted;
`duration_ms` of a hold or a drag is how long it really took ("How long", below, says what is too long).
The end of a drag counts in the same frame; take one that left the picture to its edge, or the whole
press is `live_view_control_point_outside`. `back` is not supported. The Runtime plays the gesture then,
from its beginning: it does not follow the finger. Two presses on one frame are both made. Never send
again what was not answered.

- *One at a time.* Send nothing on the connection until a press is answered, a renewal of the window or a
  second press least of all. The Runtime reads one request after the other, and just before the finger it
  looks whether the client is still there. Bytes of another request that came by then hide that: **the
  press under way is not made (`live_view_control_invalid`) and the control is over.** A request that
  comes after that look waits in the connection and is judged when its turn comes, a press by how old its
  frame is then. `RuntimeClient` sends the second only once the first is answered; still, drop a press
  that comes meanwhile instead of keeping it, for its frame grows old.
- *Which gesture.* The Runtime does not tell a tap from a hold or a drag: it plays the one the client
  names, so where the line between them is, is the client's. `tap {x, y}` takes no time and lasts as long
  as the device's touch makes one (50 ms on a handset, the instance's own setting on an emulator).
  `long_tap` holds one point for `duration_ms`. `swipe` goes straight and evenly from the first point to
  the second in `duration_ms`, whatever way the finger took. `duration_ms` is 1 at least. No distance is
  too short: a `swipe` whose two points are one is played as a touch that does not move. Every point has
  to be inside the picture.
- *Where it lands.* The Runtime takes each point to the device's pixel the frame's was sampled from,
  through the scale of the surface and the part of the screen the video leaves out.
- *Too old.* The Runtime compares the frame with what the stream says now, just before the finger comes
  down: a frame that the screen still stands on is good however old it is. It is refused
  (`live_view_control_video_late`) when the device's screen had been another one, and the video was
  behind, for longer than `live_view.control.video_max_lag_ms` (3 s by default) by the time the gesture
  began; and when the screen changed and the gesture is longer than
  `live_view.control.changed_gesture_max_ms` (3 s by default). How far behind a picture is counts from
  the fastest one the stream brought within `video_lag_window_ms`, so a delay that is always there is
  not seen. A lag counts no more once nothing has come for as long as it, or for `video_quiet_ms`.
  When the video was gone and came back, nobody saw when the screen changed in between: a frame of before
  counts from when it came itself, so one that had stood there is refused `superseded` at once and only
  one that had just come is still good.
- *The screen.* The touch reads it once more just before the finger. Another size, another way round
  (on a phone; half a turn looks the same in the video) or another display presses nothing, and the next
  press goes by the new one. Nor is a frame pressed on once the video has a picture of another geometry.
  A press on the turned picture itself is made, the first one too: the Runtime reads the screen again and
  finds the one the person sees. What it compares then is the width and the height. So a phone that was
  turned to its side and after that by half a turn, with no press in between, takes the first press
  without the refusal a half turn brings alone; its point is taken to the device the way the screen is
  turned by then.
- *How long.* A gesture takes less than 25 s as shipped, whatever the device; the request's own bound of
  60 000 ms says only what the number may be. There are two bounds, the touch's asked about first.
  **The touch:** a phone's cannot hold for 9 s or longer, and a gesture on an emulator has to end
  within the time of its input command less what the lift needs, `command_timeout_ms` less
  `shutdown_timeout_ms` of the instance, 11 s by default. Longer ones are
  `live_view_control_gesture_too_long` before anything is written; a phone's drag has no such bound.
  **The window:** a view's longest lease, 30 s, less `live_view.control.press_margin_ms` (5 s by
  default, 3 to 10). A gesture that is not shorter is `live_view_control_gesture_outlasts_window` before
  anything is written, **and the window still has the device**: shorten the gesture and press again, no
  `poll` is needed.
- *The window lasts for it.* Since nothing can renew the window before a press is answered, the press
  does. As it is let through, the window's lease is made to last from then for the gesture and
  `press_margin_ms`, whatever `ttl_ms` the window was opened with; a lease that lasts longer already stays
  as it is. So a hold of 8 s in a window of 6 s is made, and its window ends 13 s after it was let
  through unless it is renewed: about 5 s after the answer. The answer does not say so, and a renewal
  counts from its own time as ever: **renew as soon as a long press is answered.**
- *Too slow on the way.* More time than there is to spare can go by before the finger: another work is
  taking a picture of the device, which the press waits for, the ledger is slow to take the intent, or a
  handset's touch has to be opened again. What is left of the window, of the grant or, on an emulator, of
  the input command less what the lift needs is then no longer than the gesture, and the press is refused
  `live_view_control_time_ran_out`, by the same code before the intent, behind it and just before the
  finger, where alone the command is looked at. **The gesture is not too long, and the window still has
  the device:** renew the window, for little of it may be left, and let the person make the same press
  again, which has all of that time anew. No `poll` is needed. The window may also have ended before the
  answer arrived: then the renewal is refused, or the next press is `live_view_control_invalid`. Once the
  window's lease itself is over on the way, the answer to this press is `live_view_control_invalid`, and
  the control is over with the window. A tap takes so little time that this is mostly what it meets. An
  emulator's command that is over altogether by then, 12 s by default after the press was let through, is
  a failure of the device (`input_backend_operation_failed`), which ends the control too.
- *The session.* Another work's failure can close the device's session under a control. The press
  after it confirms the device and opens the touch again by itself, which takes as long as a takeover.
  While the session is there, nobody asks again whether it is the same device. A phone's capture that such
  a failure leaves failed is nothing to this control; an emulator has one backend for capture and touch,
  and where that failed its check the device is given back (`live_view_control_unavailable`).
- *A host too busy to show video* (`paused` `host_busy`) ends the control, of either kind, as a fence or a
  loan of the device does: the device goes back at once, whether anything is pressed or not, and the next
  request is `live_view_control_unavailable`. Only a video that is gone for another reason leaves the
  window the device (`live_view_control_video_unusable`).
- *Renewal.* A press first sees to the time it needs, the grant's as a gesture on a current picture does
  and the window's as said above, and only then is it asked whether the gesture fits into what is left. So
  one refused on the way, or just before the finger, has renewed both already, and presence counts anew
  from it. One the Runtime refuses for what it knows beforehand renews neither, a gesture too long for
  the touch or for the window among them.

**Somebody is there.** `presence` renews the grant as a press does, once less than half of it is left, but
only for `live_view.control.presence_alone_ms` (five minutes by default; 0: never) from `held` or the
last press. Send one only for a person who moves the mouse or presses a key in the window, and only
when less than half the time is left that the grant had when it was given or last renewed. Never send
one on a timer. `renewed` says whether this call moved the end; read it with the `expires_at_unix_ms`
beside it. `false` with more than half the time left is no end of it: something had renewed the grant
already, as a press refused just before the finger does, whose answer does not say so. Go on by the new
end. `false` with less than half left means that presence keeps the device no more: stop sending, show
the time that is left, and begin again after the next press.

**The pictures of a press** are two frames of the video, lossy as it is, and not screenshots: the one
pressed on, and the newest one `live_view.control.picture_after_ms` (0.4 s by default, 0: none) after
the press, sooner when the next press, the end of the control or the Runtime's stop comes first. The
device and the next press wait for neither. `picture` in the answer is `{kind: bound, frame_id,
frame_seq}` for the first, `frame_seq` being the frame it is of: the one named, or the nearest that was
still kept. `{kind: none, reason}` (`not_kept`, `busy`, `capacity`) says that there is none; the press
was made all the same, and nothing has to stop for it.

**In the ledger** a press is, all under its own request:

| Record | What it says |
|---|---|
| `input.intent` | the gesture on the device, with the first picture's `before_frame_id` when there is one |
| `live_view_press_mapped`, a `runtime.lifecycle_observed` with the input's action | the frame named and the one pictured, its numbers on the surface and in the stream, the sizes of picture, video and screen, where the video begins on the screen, each point on both, how late the frame was, how long the screen had been another one, how long ago the frame came, and what became of its picture |
| `input.committed` or `input.failed` | the end, which is the receipt's |
| the first picture: `capture.requested`, `artifact.created`, `artifact.verified`, `artifact.pin_recorded`, `capture.completed` | without an action; once for all presses on a frame, `capture.failed` if it could not be stored |
| the second one: the same five | with the action; or one `live_view_after_picture_absent` that says why there is none, for which `unchanged` is usual |

- No record of the command is added beside them. A press refused before its intent is one
  `command.rejected`; one refused behind it, just before the finger at the latest, is an `input.failed`
  that was not performed, and its first picture is stored all the same.
- The first picture carries the time of the press, and `frame_age_ms` says how long the frame had been
  there by then. The second carries the time it was taken itself.
- **An intent that names a picture of which the ledger has neither the records nor a failure means that
  the Runtime was killed in between: whether it was stored is not known.** A regular stop stores what
  waits, for `picture_stop_within_ms` at most, and records the rest as failed.
- They are kept as any picture of a run is, a day, and for the time of evidence when something on the
  application is refused or fails within 30 seconds after them. A gesture that takes longer than that
  before it fails leaves its first picture to the day.

**Refusals.** The codes above keep their meaning. New with this kind of control are seven, and four of the
old ones have more to them. After each of these at a press the window still has the device, but for the two
that say otherwise; a takeover that is refused with one of them was not granted it.

The numbers beside a code (`elapsed_ms`, `limit_ms`, `required_ms`, `remaining_ms`) are in a receipt of
full detail alone. A request whose source is `ui` gets codes and words by default, without them
([runtime-interface.md](runtime-interface.md)): to show them ask with `detail: full`, as
`RuntimeClientConfig::with_detail` does for a whole session. The three words that say which part
(`live_view_geometry_part`, `live_view_late_cause`, `live_view_video_problem`) are there either way.

| Code | Meaning | What the console does |
|---|---|---|
| `live_view_control_geometry_changed`, `live_view_geometry_part` `sequence` or `size` | the press named an old geometry, or the screen or the video's newest picture has another size by now | drops the gesture and lets nobody press until a frame with a newer `geometry_seq` is there, but for a second or two at most |
| the same, `rotation` | the screen was turned, and the window shows it as it is or cannot tell | the person can press again at once |
| `live_view_control_video_late`, `live_view_late_cause` `behind` | the video is behind the device by `elapsed_ms` | says so; the person waits for it |
| the same, `superseded` | the screen had changed before the press, or the video was gone since the frame came | the person looks and presses again |
| the same, `gesture` | the screen changed since the frame, and the gesture of `elapsed_ms` is longer than `limit_ms` | the person holds for less |
| `live_view_control_video_unusable`, `live_view_video_problem` `not_live` or `geometry_unknown` | there is no video now, or none whose place on the screen is known | waits for `live` and a new frame; if none comes, `release` and `take_over`, which needs captures by the same backend as the touch ("Which kind", above) |
| `live_view_control_gesture_too_long` | the device's touch cannot make it, whatever the screen does; `required_ms` is not below `limit_ms` | says how long it may be |
| `live_view_control_gesture_outlasts_window` | no window can be kept for a gesture of `required_ms`, which is not below `limit_ms`; the device is the window's still | says how long it may be; the person makes a shorter one, and no `poll` is needed |
| `live_view_control_time_ran_out` | the press took too long on its way: of the window, the grant or an emulator's command `remaining_ms` was left for it, no more than the `required_ms` of the gesture, which is not too long; the device is the window's still | renews the window; the person makes the same press again, and no `poll` is needed. If it comes back, something slows the computer or the device down |
| `live_view_control_unavailable` at a press | the device was given back, as at a fence, a loan or a host too busy to show video, and the control is over: never anything else in this kind of control | shuts the input; takes over anew once the device can be had |
| `live_view_control_lost` at a press | somebody who comes first asked for the device while the press was on its way, or the grant ended then, and the control is over: never for want of time in this kind of control | shuts the input; takes over anew |
| `live_view_control_busy` at a press | another work is at the device, or closed its session just then | the person can press again |
| `live_view_control_other_display` | the application's touches land on another display | at the takeover, tries `take_over`; at a press, `release` first |
| `live_view_control_unsupported` at the takeover | no such control of this device: its touch does not read the screen it presses on | of an iPhone, `take_over` instead; of any other, says that it can only be watched: `take_over` refuses it too |
| the same at a press | the gesture is `back`, or the device's touch is another one by now and cannot make it so | for `back`, does not offer it; else `release`, and as above |

A gesture that was refused is never sent again by the console: the person decides anew.

**After a turn** wait for the new `geometry_seq`, and not for ever: a screen that turned for a moment and
back can leave the window the number it had. After a second or two let the person press again: the Runtime
checks each press anew.

**What the Runtime cannot tell the console.** A video that hangs looks like a screen that stands still.
If three presses in a row are made and no new frame is drawn within two seconds of each, say that the
video may hang, and offer to close the window and open it again, or to `release` and `take_over`, which
goes by pictures. Handing back and taking over on the video again changes nothing: neither touches the
video, so the window goes on with the one that hangs. And a phone that slept and woke can make every
picture seem late for a while (the time it slept): presses are refused `superseded` or `behind` until the
picture has stood still for `video_quiet_ms`, or for as long as `video_lag_window_ms`. Closing the window
and opening it again ends that at once only where this window alone had the video open. While another
window or a preview of the device shows it, or the video is that of a task's own session, the new window
gets the very same one, and only the waiting helps.

## Where the frames come from (S2)

- Every frame a session of an application of the device takes (a run, a Lab operation, an
  observation, a monitor probe) is handed by the session's worker to its frame tap the moment the
  backend gave it (`crates/execution-kernel`, `frame_tap.rs`). Its width, height and backend are
  noted then, with or without a view: three numbers, nothing copied.
- Since 0.12.198 a frame a view shows names itself and, when a run's capture took it, the run, by the
  identifiers the ledger's records link (`run_id` and `frame_id` of its slot,
  [live-view-surface.md](live-view-surface.md)): two numbers handed over with the frame, by which the
  console finds the picture in the ledger. Nothing is recorded for it.
- Without a view the worker reads one flag beyond that and looks at its backend's stream (S3, one
  call and one comparison with no stream) and does nothing else. With one, the frame is
  copied into a spare frame the view's writer made beforehand (two of the device's size kept
  ready), never into memory the worker allocates; one copy serves every view of the device whose
  gate is open, and it goes back to the spares once written. A frame that finds no spare large
  enough is left out (`frames_dropped`) and wakes the writer, which makes one. The view's mailbox
  holds the latest frame only.
- **The device's first frame** (since 0.12.190). Until a session of the device took a frame since
  the Runtime started, its size is not known. The view's open, or its writer, then makes one spare
  for any frame of up to `live_view.original_max_edge` pixels a side (four bytes a pixel: 25 MiB at
  the default 2560, reserved and only written as far as the frame needs), so the first frame taken
  while the view is open is shown. Once that frame's size is known the writer lets this spare go
  and keeps the two of the device's size. A view that goes back from the stream to the tap (S3)
  makes its spares before it joins the tap points. What is still left out for want of a spare: a
  first frame that needs more than that one holds, and the first frame larger than the latest of
  each of the device's applications (a display turned is no larger).
- **What the copy costs** (item 1). What the work records is unchanged: the same records with the
  same content. While a view of the device is open, each frame any session of the device takes
  costs one copy of the whole frame on the session's worker before it answers (about a millisecond
  for a 1080p frame), so every span that holds a capture includes it: the capture's own span in a
  run's timing and the run's duration. `capture_acquire_us`, measured inside the backend, does not.
  Without a view nothing is copied, and neither while the view follows the device's stream (S3). A copy or a spare that fails ends the view `internal_failure`,
  and so does a poisoned lock of the tap (item 9): a view is never left without frames silently.
- The view takes a frame only while its gate is open: once a second divided by `fps_cap` has passed
  since the frame it wrote. A frame met by a shut gate, replaced before it was written or left in
  the mailbox at the end is counted in `frames_dropped`. Each view has one writer thread, which
  resamples the frame (nearest neighbour) to RGBA8 within the view's edge, never up, and writes it.
- The configuration's `live_view` section bounds the views ([runtime-config.md](runtime-config.md),
  "The `live_view` section"; thirty-one keys, five of them the managed stream's and seventeen of them
  window control's): how many may be open
  (`max_streams`), the most frames a second at each performance level (`fps_by_level`, whose
  `normal` is the everyday bound; there is no other, item 7), the original tier's longest edge. The cap is the request's `max_fps`, or the
  level's when lower (`performance_level`); the level is the highest directive level among the
  device's applications.
- The original tier is sized by the latest frame any session of the device took since the Runtime
  started, whether or not a view was open (item 5); none taken yet is `live_view_frame_size_unknown`.
- An ordinary preview's `capture_backend` (item 4) is the backend the named application's
  session uses, read off its latest frame. Before the session's first frame it is the one its
  open selects (an iOS handset's `acib_screen_capture`, a configuration's `adb` as
  `adb_screencap`). An application that gives a preview no frame it can name is
  `live_view_unsupported`.
- The views' memory (item 3): each view's mapped bytes are its open's `surface.bytes`, and
  `LiveViewStatus` lists the views. The daemon's log has one line at each open and each end of a
  view, `live_view_surface_mapped` and `live_view_surface_released`, with `count` (the views open)
  and `mapped_bytes` (the bytes their surfaces map): numbers only. The performance status is as it
  was. A surface is shareable memory the paging file backs.

## The stream (S3)

- A capture backend that keeps a continuous stream (scrcpy) hands a read-only handle of it
  (`CaptureBackend::live_stream`): it waits for a picture newer than its reader's, tells the
  stream's video size, and answers that the stream ended. Every close of the backend, and its
  drop, makes the handle answer that the stream ended from then on (the coordinator's rulings of
  12-20 on S3, item 2). A snapshot backend hands none.
- The session's worker hands the handle to its application's tap point at the one place it hands
  the frame, after each frame, and only when the backend's stream is another than the one it
  handed: the point's lock is taken then alone. With no stream that is one call answering none and
  one comparison a frame: no lock, no allocation. When the worker ends it withdraws the stream it
  handed (item 1). The hub reads the stream off the tap points and never touches a session.
- While a tap point of the device holds a stream that has not ended, the view is `live` and
  follows it (item 3): it is off every tap point of the device, so no session copies a frame for it
  (item 4); its writer waits on the stream, at most 250 ms at a time (its heartbeat, lease and state
  checks), and once the cap lets the next picture in, it writes the stream's newest picture newer
  than the one it wrote, resampled straight from the stream's own picture into RGBA8 within the
  view's edge, nearest neighbour by the same rule as a frame of the tap (a picture comes out the
  same either way), in one buffer the view keeps (item 9). Its slot's `source` is `stream`,
  `source_seq` the stream's number of the picture, and the session alias the application whose
  session handed the stream. A picture's capture time is estimated as a capture of the stream
  estimates its frame. A request that reads the view (`RenewLiveView`, `LiveViewStatus`) serves it
  first, as for the tap; a close never reads the stream and never waits for the writer.
- `frames_dropped` counts the pictures the stream numbered past the one written last, held back by
  the cap or too quick for the writer (item 8), besides a frame of the tap left from before the
  view followed the stream.
- A still screen sends no picture: the heartbeat moves, `last_frame_age_ms` grows, the view stays
  `live` (item 11).
- At a level whose cap is 0 the view is `paused` `host_busy` and the stream is not read; it stays
  off the tap while the stream lives. Fenced or lent while the stream lives, the view stays `live`:
  the stream shows the screen (item 3).
- A stream withdrawn (its session's worker ended) or ended (`video_size` answers ended) is no end
  of the view: an ordinary preview goes back to the tap and to S2's words at once, while a video
  window waits for a stream. Both follow the next stream a session hands (item 4).
- A stream picture's geometry carries only what the backend knows without asking the device (item
  10): the display in the picture's orientation and what the picture is of it (the display, or the
  crop the server encodes), from the display's natural size and the crop its open read; no
  rotation and no insets. A picture whose size is neither carries none.
- An ordinary preview's `source` is `stream` when the device has a live stream as the view opens,
  else `work` (item 6).
  The original tier is sized by the largest of the stream's current video size, while there is a
  stream (item 7), the display its newest picture shows and the latest frame: a stream crops a
  display whose sides are no multiples of 8, and a view that goes back to the tap is not outgrown
  by the display's own frame. A later picture larger than a slot ends the view `geometry_outgrew`.

## The managed stream (S6)

Since 0.12.185 (`actingd-config` 63; the coordinator's rulings of 12-20 on S6). An emulator's work
captures through its vendor's library, which serves one call at a time and gives nothing while the
emulator is idle. For such a device the Runtime can open a second capture of its own, a scrcpy
stream only the views read, and the work goes on with its own backend.

- **When there is one** (items 1 and 3). A device has at most one, shared by its eligible views.
  For an ordinary preview the view's configuration must name an application of the
  device in `live_view.display_stream.instances` (empty by default). The stream opens when no
  session of the device hands a stream, the device's level allows frames, no application of the
  device is fenced or lent, and, for an emulator, it is on. An emulator whose endpoint
  the configuration itself gives has no state the Runtime reads: it counts as on, so while it is off
  an open is tried and fails every `retry_ms` for as long as a view wants it. The list never enables
  a handset stream. Since 0.12.190 the latest reading of any application of the device
  says whether its emulator is on, and nothing is tried while the Runtime itself starts or stops it.
- **A list entry that does nothing** (since 0.12.190): one no application has, or whose application
  is on a handset or is a simulation. The configuration is taken as it is; `check-config` notes
  `config_live_view_stream_instance_unusable` (warning: `config_key`, `alias`,
  `config_value_problem` `instance_unknown` or `emulator_required`), and the daemon's log has the
  same line at each start and when an instruction sets the list.
- **The provider returns no stream.** For an ordinary preview this can mean the emulator just
  stopped or the application was removed before the Runtime saw it. It is no failure: no line,
  the words of an emulator that is off, and another try `retry_ms` later or as soon as the
  emulator is seen off and on again. For a video window whose open was already accepted and
  has not been cancelled, the same result is a failure: `live_view_stream_failed` with
  `failure_code: live_view_unsupported`. The window shows `paused` `capture_failed` and the
  next try's `until_unix_ms`; losing the binding still ends it.
- **Until when.** Ordinary previews keep it for `linger_ms` after the last one lets go: the
  previews ended, a session of the device handed a stream of its own, or the
  level allows no frame. A view that wants it meanwhile uses it again. It is closed at once when its
  application is removed and at the shutdown. A fence or a lend that comes while it is open closes
  nothing: it shows the screen, as a session's stream does (S3, item 3). Since 0.12.190 the Runtime
  closes it before it stops the device's emulator itself (a stop or a restart, a person's, the idle
  action's or the recovery ladder's): that is a close like any other, never a failure, and an open
  under way gives up without a line. The stop waits for it 5 seconds at most. Since 0.12.200 a changed
  file that puts the application on another emulator closes it likewise. Ordinary previews may
  follow the new emulator; a window on the old binding ends
  ([runtime-interface.md](runtime-interface.md), "The emulator").
- **For the views alone** (item 2). No run, no Lab operation, no observation and no monitor probe
  reads it. It takes no session, no lease and no admission, writes no record, and changes neither
  the schedule nor the idle action: an emulator with a view open is stopped as any other.
- **What the views show.** While it is open a view follows it exactly as a session's stream ("The
  stream", above), with one difference: a slot's session alias is absent, since no session took the
  picture. At a level that allows no frame a view lets it go and shows the words it would show
  without one (`host_busy`); so it does while the stream is being opened.
- **A failure** (item 5). A stream that does not open or stops by itself ends no view. Until the
  next try the device's views that could have it are `paused` `capture_failed` with `until_unix_ms`,
  the time of that try, `retry_ms` after the failure (after its close, when that took longer), from
  the moment it stopped and while it is still being closed; only ordinary previews still show
  frames other readers take. It is never tried before then, whichever views come and go. A view
  keeps the word while the next try is under way; while the device may have no stream at all
  (fenced, lent, its emulator off) an ordinary preview shows the words for that.
- **What it asks of its server** (item 4). H.264, the bit rate and the most frames a second of
  `display_stream.video_bit_rate` and `.max_fps`, and no control channel. Everything else is as a
  capture's scrcpy stream: never scaled, no device setting changed, the server's file deleted by the
  server itself. That file has a path of its own, so a stream opened here never deletes the one a
  capture's open just pushed.
- **A close that is not clean** (item 6). When the server's process on this host is not seen to end,
  or the forward is not seen gone, the daemon's log has one warning and nothing else happens: **no
  application is fenced**. This is where the managed stream differs from the stream a capture keeps,
  whose unconfirmed close fences its application. Before the application's next stream is opened
  what was left is tried again; while anything is still left no other is opened, and the try fails
  `execution_resource_close_incomplete`. What the last stream of an application that was removed
  left is tried once more then. At the shutdown everything left is tried once, a last time.
- **Its forward** is known by the stream's own socket, whose name no other stream has: at every
  close, the first included, and when the command that asked adb for it failed, it is looked for in
  adb's list by that name and removed at the port the list gives; it is gone once adb lists none.
  The port alone never decides a removal. An adb command of an open that was not seen to end is
  counted in the warning too, once: nothing can try it again.
- **Where it runs.** One thread for each open opens the stream, looks after it and closes it (one
  that does not start is a failure, `live_view_stream_keeper_spawn_failed`); no request, no view's
  writer and no lock waits for it, but the Runtime's own stop of the emulator (above). An open takes
  as long as a capture's scrcpy open can (each adb command within the configuration's bound, 12
  seconds by default, then the server's start and first frame within 10); it asks before each step
  whether the shutdown began or the Runtime is about to stop the emulator, and an adb command or a
  wait under way ends then.
- **The shutdown.** Every device's stream is closed at once from the shutdown's beginning, beside
  the end of the Runtime's other threads; after those, what is still left is tried a last time,
  every application's at once. With an adb that answers nothing each of the two takes one command's
  bound and its cleaning up (about 14 seconds and 13 by default), however many devices are named.
- **The daemon's log** (item 7) has one line at each open (`live_view_stream_opened`: `alias`,
  `elapsed_ms`, the video's `frame_width` and `frame_height`), one at each close of a running stream
  (`live_view_stream_closed`: `alias`, `elapsed_ms`), one at each failure (`live_view_stream_failed`:
  `alias`, `failure_code`, `stage` when known, `retry_after_ms`) and one when a close left something
  (`live_view_stream_unconfirmed`: `alias`, `count`). No device, no text and nothing of a picture.
  Since 0.12.190 a failure is said once: the tries after it that fail with the same `failure_code`
  at the same `stage` have no line, nor has what they still leave, until a stream opened; one that
  fails for another cause has. The views go on showing the time of the next try.

## One view, one device

A view is a device's (the coordinator's rulings of 12-20, item 8). `OpenLiveView` names an
application (`instance_alias`), and any application on the device may name it; the view shows that
device whichever application's session takes a frame, and the surface's slot names the alias of
that session when it is known. A device another application on it holds is no pause. Merely
showing a frame adds no record and gives no authority to act on it.

## The four viewing requests

| Request | Members | Answer |
|---|---|---|
| `OpenLiveView` | `{instance_alias, request: {edge?, max_fps?, ttl_ms?, window_for?, ios_window?}}` | `LiveViewOpened {opened: {view_id, surface: {name, bytes, slots, slot_bytes, header_bytes, layout}, source, capture_backend, fps_cap, fps_cap_reason, expires_at_unix_ms, phone_unchecked?}}` |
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
- `window_for`: an optional `InstanceId` (`instance_` followed by 32 lowercase hexadecimal digits).
  Its presence asks for a read-only video window, as above.
- `ios_window`: an optional boolean with `window_for` (`runtime-client` 54): the console can show an
  iPhone's window, which has no video. It raises the least `ttl_ms` to 20 000
  (`MIN_IOS_WINDOW_TTL_MS`).
- `phone_unchecked`: only of an iPhone's window, and only when true: the phone was not looked at
  before the window opened ("An iPhone's window").
- `surface.layout` is `actingcommand.live-view.v1` and `surface.slots` 3; `source` and
  `capture_backend` are closed words.
- All four are general reads ([runtime-interface.md](runtime-interface.md), "New request kinds"); an
  open that opened is recorded since S5, the other three record nothing of their own. They are on the
  UI list ([lab-two-entries.md](lab-two-entries.md) §3) and
  the `lab` entry takes them too. Since 0.12.205 the Lab's debugging row `live-view control`
  (`ac_live_view_control`) opens, renews and closes a device window and sends the instructions of
  "Window control" above, one tap at its caller's point, and since 0.12.206 with `--on-video` those of
  "Control on the live video", at one point or at the corners and the centre, with what each tap was made
  on and its pictures in the answer ([lab-two-entries.md](lab-two-entries.md) §9.3, "A probe of a
  window's control"). Since 0.12.183
  `live-view probe` (`ac_live_view_probe`) sends all four: it opens a view of a device, reads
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

- `invalid_live_view_request` (Denied): an `OpenLiveView` asking for an original with `window_for`
  or exceeding a bound above. The contract type names the member
  (`LiveViewRequestInvalid::member`: `edge.kind` for that original, `edge.max_edge`,
  `max_fps`, `ttl_ms`, `ios_window` for one without `window_for`). runtime-client refuses such a
  request before it sends it (`runtime_request_invalid`). An alias of the wrong form keeps
  `invalid_instance_alias`. A request with a member of the wrong type, or one its structure does
  not have, does not decode, and the Runtime ends the connection as for every request it cannot decode.
- S2's refusals, each Denied, one code per cause, nothing recorded (operation `live_view_open`,
  `live_view_renew`, `live_view_close` or `live_view_status`): `live_view_streams_exhausted`
  (`limit_count`, `live_view.max_streams`); `live_view_unknown` (a renew or a close of a view not
  open for the request's connection, another connection's included; a status of a view the
  Runtime does not know); `live_view_surface_failed` (`live_view_surface_step`, the step that
  failed: a system call of the surface word for word, `size`, `name`, `initial_status`, `layout`,
  `writer_thread` or `platform`; `os_error` when the system refused, item 10);
  `live_view_frame_size_unknown` (an original view of a device with no live stream none of whose
  sessions has taken a frame since the Runtime started); `live_view_frame_too_large`
  (`frame_width`, `frame_height`, `limit_count`, `live_view.original_max_edge`);
  `live_view_unsupported` (an application that
  gives a view no frame it can name: its session's frames are a simulation's, or the capture its
  session would open is none this build implements). An unknown application keeps
  `instance_unknown`, and an open during the shutdown `runtime_stopping`.

## The words of a view

| `state` | Meaning | With it |
|---|---|---|
| `live` | frames come at the cap | — |
| `following_work` | work holds the device and its backend gives no second reader, or the window holds control and shows only explicit refreshes | `until_unix_ms`, when known: the work's host deadline. **An upper bound, never an estimate** of when the work ends (the coordinator's rulings of 12-20, item 12) |
| `paused` | the view's own source gives no frame; only ordinary previews can still show frames another reader takes, within `fps_cap` (item 6) | `pause`: `host_busy`, `instance_fenced`, `device_lent`, `session_closed`, `backend_not_streaming`, `capture_failed` (with `until_unix_ms`, the next try) |
| `ended` | the view is over; nothing comes after it | `end`: `closed`, `expired`, `connection_closed`, `instance_removed`, `runtime_stopping`, `stream_failed`, `geometry_outgrew` (a frame grew past the surface: open a new view), `internal_failure` |

- A pause comes only with `paused` and always with it, an end only with `ended` and always with
  it; `until_unix_ms` only under `following_work` or `paused`.
- There is no pause for a device another application on it holds: the view is the device's.
- A lower frame rate is no pause: `fps_cap` (0 to 60) says it, and `fps_cap_reason` why:
  `requested`, `backend`, `performance_level` or `work_cadence`.
- `source`: `work` (frames work takes, given to the view as well), `stream` (the newest frame of a
  session's stream or, since S6, of the managed one), `idle` (frames taken for the view while no
  work holds the device); an open answers where the frames come from as the view opens.
- For an ordinary preview, at each wake of its writer and at each request: **while the device
  has a live stream** (S3): `live`, or `paused` `host_busy` while the level allows 0 frames a second;
  no other word. **Without one**: `paused` `instance_fenced` while an application of the device is
  fenced, `device_lent` while one is lent, `host_busy` while the device's level allows 0 frames a
  second (by default `suspended` and `shutdown_requested`, the levels that defer dispatch);
  `capture_failed` with `until_unix_ms` while the managed stream the view could have waits for its
  next try (S6); otherwise `following_work` while a lease holds the device; and while none does,
  **`paused` `session_closed`** when the latest frame of the application the view named came from scrcpy
  (before its first frame, the backend the open answered), whose session has a stream while it is
  open, **else `paused` `backend_not_streaming`** (the coordinator's rulings of 12-20 on S3, item
  5). Under every pause a frame another reader takes of the device (an observation, a monitor
  probe) is still shown, within the cap: only `host_busy`, whose cap is 0, shows none.
  `until_unix_ms` comes with `capture_failed` and, since 0.12.198, with `following_work` while the
  lease that holds the device is a run's: the run's host deadline, the instant its answer gives as
  `response_deadline_monotonic_ms`, in Unix time by the Runtime's two clocks as the view reads them.
  The run's own end (its records, its device handed back) may come a little after it. Work without
  such a deadline (a Lab operation, a client's own lease, a run that waits for its application's
  switch) has none, and a passed one stays where it was. The heartbeat a view shows never goes back.
- A view ends `closed`, `expired`, `connection_closed`, `instance_removed` (the application it named
  was removed, or a window's binding changed), `geometry_outgrew`, `runtime_stopping`
  (the shutdown, before the connections end) or `internal_failure` (its mailbox, its spares,
  its buffer, its writer or its thread failed, or a lock of the tap was poisoned). The failure
  of one view ends that view alone. A stream that is
  withdrawn or ends ends no view, the managed one neither (S6, item 5). Only a window whose
  emulator could not be verified ends `stream_failed`. An ended view is told to `LiveViewStatus` until the
  connection that opened it closes.
- **A word added to `end` raises two interfaces in the same change** (since `ledger` 20):
  `runtime-client`, whose status answers it, and `ledger`, whose record of a view's end holds it
  (below). `ledger` is one way. The surface's list has the word too
  ([live-view-surface.md](live-view-surface.md), "Words").

## Lease and heartbeat

- A view lives `ttl_ms` from its open and from each renew (`expires_at_unix_ms`); the console
  renews it about every third of that. A view not renewed in time ends `expired`. Since 0.12.206 a press
  on a window's live video makes its lease last for the press where it is shorter ("Control on the live
  video", "The window lasts for it").
- When the connection that opened a view closes, the view ends at once, `connection_closed`. A
  client that reconnects finds its old view unknown and opens a new one.
- The surface's heartbeat moves about every 250 ms with or without a new frame, so the console
  tells a still picture (the heartbeat moves) from a stopped writer (it stops). A writer that
  follows a stream wakes at least that often too.
- Watching leaves only the two records below: the table of views lives in the Runtime's
  memory and ends with it, no video reaches the ledger, a file or the frame store, and no view
  outlives a restart. The paging file and crash dumps are outside this guarantee (the coordinator's
  rulings of 12-20, item 14).

## The two records of a view (S5)

Since 0.12.194 (`ledger` 20, one way; the coordinator's rulings of 12-20, questions 4 and 5). A view
leaves two records, so that who watched which device, for how long, how many frames it got and why it
ended can be looked up afterwards. Renewals, status reads, frames shown for viewing alone and
the managed stream's own opens and closes are not recorded; an open that is refused is only in its
receipt. While no view is opened the ledger is byte for byte what it was.

| Record | Event type, action | Members |
|---|---|---|
| the open | `command.received`, `runtime.live_view` | `view_id` (integer from 1); `channel` (`ui`, `lab`, `cli`, `mcp`) and `via` (`mcp` or `ui`, on `lab` only), as on every command record |
| the end | `runtime.lifecycle_observed`, `runtime.live_view`, payload kind `live_view_ended` | `view_id`; `end`, a word of the list above; `channel?` and `via?`, those of the open; `frames_delivered` and `frames_dropped` (integers), the counts `CloseLiveView` answers; `idle_captures?` and `captures_failed?` (integers), kept for the frames taken for an idle view and written by no Runtime yet: absent, never 0, while nothing counts them |

- Both carry the links of the request that opened the view: its `request_id`, its `correlation_id`
  and the `instance_id` of the application it named. **Pair them by `request_id`**: a `view_id` starts
  at 1 again with each start of the Runtime. How long the view was open is the difference of the two
  records' times.
- **Every way to end a view is recorded**, once, with its word: a close, a lease that ran out, the
  connection that ended, the application removed, a frame that outgrew the surface, a failure of the
  view, the shutdown. They all pass the hub's one end of a view. No view replaces another, so there
  is no word for that.
- **The two counts nothing writes yet** mean this from the start, since the slice that writes them
  raises no revision. `idle_captures`: the tries, while no work held the device, to take a frame of
  it for its views alone, made while this view was open; every try counts, whether it gave a frame
  or failed. `captures_failed`: those of them that failed, so never more than `idle_captures`. One
  try counts once on each view of the device open at the time: each view says how many happened
  while it was open, the counts of several views name the same tries, and **they are never added
  up**.
- **Neither record is waited for.** The Runtime hands them to the ledger's capture queue
  ([ledger-observer.md](ledger-observer.md) sections 2 and 7), which numbers them and returns; the
  open is answered, and a view ends, without a commit or the ledger's reply. A ledger that is slow or
  does not answer holds up no view, no request, no end of a connection and no shutdown, and gives
  this path nothing that could stop the Runtime. A record's time is when it was handed over; a
  record the ledger's check refused leaves the ledger's gap record in its place
  (`ledger.gap_recorded`, `record_rejected`). A write the ledger gives up on for good stops the
  Runtime as for any record (section 9.2 there); a view adds no other way.
- **An open without an end.** A Runtime that died, or was killed, before a view ended leaves the open
  alone. Read an open that no `live_view_ended` follows under its `request_id` before the next
  `runtime.started` or `runtime.takeover` as a view that ended with its Runtime, at a time and with
  counts not known; after the latest start, as a view still open. The next start makes up no end and
  writes nothing else for the view, whether it ended or not: the scope of its request holds the
  view's own records alone, no resource and no capture, so it gets no `prior_epoch_scope_closed`
  ([ledger-store.md](ledger-store.md), "Prior-epoch scope close"), and the start's closes do not
  grow with the views opened before it.
- **Reading them.** A `forensic` page carries both whole (the Lab's `events` reads so); `lab` and
  `verbose` carry the open whole and of the end the event type and the action alone, as of every
  `runtime.lifecycle_observed`; `ui` and `normal` carry the event type and the action of both
  ([global-ledger-query.md](global-ledger-query.md)). A console that reads only to `ledger` 19
  cannot decode a page that holds either record, whatever the page's profile but `cli` and
  `concise`: it is upgraded first.
