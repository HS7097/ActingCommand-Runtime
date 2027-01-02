# Display adapter

Workflow #392 (with #401), model 392 v1.2. The display adapter sits between a task package and
the capture and input backends: a package writes base coordinates, and the adapter maps them
onto whatever frame the device delivers. This document grows slice by slice:

| Slice | Section | State |
|---|---|---|
| DA-1 | the pure mapping crate `crates/display-adapter` (sections 1 to 7) | this document |
| DA-4 | the game's declaration file `display-layout.json` (`actingcommand.display-layout.v1`), parsed by the contract crate | its own section, later |
| DA-2a | the capture side for the identity and a pure scale: the frame gate, the scale frame, evidence out of the adapter, the run's declaration, rebuilds and the geometry records | section 8 |
| DA-2b-A | the kernel's frame gate on a translation of an uncropped, upright frame whose anchor area holds the base: recognition on its scale frame with every region of the recognition pack placed by the map, a candidate layout's `readable_band` included; a positional box moved whole with the zone of its centre (`straddles_zones` no longer given) | sections 3, 4 and 8, 0.12.123 |
| DA-2b-B | the input side under the translations DA-2b-A admits: every tap and drag of a run leaves through the frame's map, a point drawn in a box moving with the box's zones, and a box or a point recognition found goes back to the base box or point placed there (`between_zones` where none is); an instance's own display layout rule, for a game that declares none; fix round 1 (the coordinator's rulings of 2026-12-03): an input box with no whole device pixel takes the pixel holding its centre under every map (it replaces DA-NEAREST's `collapsed`), a found box with no base box of its size is clicked in its longest part that has one, a click's offset is added where the box was found | sections 2, 5, 7, 8, 10 and 11, 0.12.123 |
| DA-2b-S | a select step's scan and a list reading under the translations DA-2b-A admits: the session reads the scale frame, its tracking area and its layout's readable band placed once by the dispatched frame's map, its lengths in base pixels, its moves and the selecting tap leaving through the frame's map; fix round 1 (the coordinator's rulings of 2026-12-03): the tracking area and the readable band (in a projection of one frame too) move whole with the zone of their centre; fix round 2 (the coordinator's ruling of 2026-12-03, replacing fix round 1's part of the tracking area): a scan's drags are cut only to the part of the base the map moves within the scan's position tolerance of its tracking area, never to the tracking area nor for a brake, and a drag the session makes with a box wholly outside that part is refused before any input (`translation_unsupported`) | sections 4, 8 and 10, 0.12.124 |
| DA-2b-C1 | the Lab's requests the Runtime serves (`observe --capture`, a Lab operation) under the rule a run of their instance takes: the frame gate with the rule; on a translation the Lab speaks the scale frame (its projection, an element's press brought back to the base as a found box, the records), and a coordinate selection is refused; fix round 1 (the independent review): under a rule on the safe area the Lab's frames take the insets a run's frames take (an emulator that declares no device model: 0), and of the game root the Lab reads only `display-layout.json` | section 11, 0.12.125 |
| DA-2b | cropped and turned frames, a translation whose anchor area is smaller than the base (done by #522 S1), the rest of the Lab on a translated frame (section 11, "Not in this section"), the nearest correction window, the `anchor` member | later |
| DA-4b-D | the declared safe area: declaration files of device models, an instance's model setting, the live change (Alice's ruling 69; it replaces DA-4b, which read a device's cutout) | section 9 |
| DA-3 | the input side: every click and drag kind, `display_map_stale`, the crop offset and the turn undone for input | section 10, built in 0.12.59 for the identity and the pure scales whose double is a whole number (3/2, 2, 5/2, 3, …); every other pure scale from DA-NEAREST |
| DA-NEAREST | the input side under every pure scale: a point that rounds outside the device box of its own box goes to the box's nearest pixel, at most one device pixel along each axis | section 10, "Points", 0.12.111 |
| DA-5ab | the Lab's online observation and its presses on a display that maps to its package's base, in the base coordinates | section 11, built in 0.12.67 |
| DA-5cd | the Lab's offline recognition on a stored scene of another size than its package; the base size of a recording and the refusal of a recording on a display that is not the base size | section 12, 0.12.67 |
| DA-5 | task schema `0.10` and box references; the conversion of a recording made on a display that is not the base size | later |
| F-3b | without a rule, a display within a pixel of the base's shape is the base's display scaled, each axis by its own factor (Workflow #479) | section 13, 0.12.75 |
| DA-L0 | the Lab's layout probe: where each template mark of a page went on a saved frame of the base's ratio or wider, offline | section 14, 0.12.83 |
| #522 S1 | a rule that gives its factor (`by` `factor`, an instance's own rule only); a translation whose anchor area is smaller than the base mapped and sent under like any other uncropped, upright one; a search hint placed as the envelope of the region moved whole by each corner's zone; a found box where the stretches overlap goes back to the first of start, middle, end; the records' word `factor` (the coordinator's ruling of 12-14 on board #522) | sections 2, 2.3, 3, 4, 8 and 10, the release after 0.12.164 |
| #522 S2 | the Lab, offline: the layout probe under a rule given (a factor, the anchor area, the safe area's insets) and its sweep of the factor; `recognize`, `detect-page`, `current-page` and `is-visible` on a saved frame under a rule given (the coordinator's ruling of 12-14 on board #522) | sections 12 and 14 |
| #522 C4 | the Lab's offline layout probe with a calibration root: a first-frame candidate from the run's three steps, placement and page checks | section 14 |
| #522 S3a | under a rule by `factor` a search hint without an anchor is, along each axis, the envelope of the box moved whole by the start's, the middle's and the end's zone, the box grown by the room's absolute value towards the room's side, cut to the frame; every other placement and every rule by `height` or `width` as before | sections 3 and 4 |
| #522 S4a | the adapter's placements for a box or a point with an anchor, which no package can declare yet and no production caller gives (every one gives none, so every run is as before, byte for byte): a search hint moved whole with its anchor and never grown, cut to the frame; a positional box or an input box placed strictly, wholly inside the scale frame or `outside_frame`, never cut; an input's boxes and points given their anchors; a found box and a `target_center` tap brought back to the base in the given anchor's zones alone, never `between_zones` | sections 3, 4 and 10, 0.12.170 |
| #522 S4b | a package declares a box's anchor on the recognition side (`display_anchor`, `package` 49): a recognition target's own box and its rectangular colour check are placed with it by S4a's placements; such a box that does not fit leaves its own target unread, and a page recognition judges a page by that target only where the page's match depends on it (fix round 1); the placed copies are kept per map and per kind of rule; a target without the member, every `click` and every input as before, byte for byte | sections 3, 4 and 8, 0.12.170 |
| #522 S4c | the input that follows a recognition target that declares its anchor: on a translation the box a click follows (found, or the target's own `click`, an `offset` and a `rect_move` from it) goes back to the base in that anchor's zones alone, never `between_zones`, and leaves placed strictly with it (`outside_frame` at `display_input_map` naming the target, nothing sent; in the Lab's projection a target's `click` that does not fit leaves its element alone not actionable, `invalid_frame_geometry`); the anchor rides on the effect intent's sampling regions (`ledger` 17), so the host's exit, the task evidence and the Lab's press read one anchor; every other input, and every input under the identity and a pure scale, as before, byte for byte | sections 3, 4, 10 and 11 |
| #522 S4d | an input's own anchor (`package` 51): a click with a box or a point of its own (an operation's point, box, long press, drag and vertical-brake drag; a navigation edge's, page operation's or control point's click) names the one anchor they all move with (`display_anchor` in the click), and a recognition target's `click` its own (`click_display_anchor` beside it, else the target's); on a translation each such box, a point as the one-pixel box there, is placed strictly with it (`outside_frame` at `display_input_map` naming the operation, `pack_operation_id`, nothing sent, no later step run), and its sampling regions carry it (`ledger` 17's member), so the host's exit, the task evidence and the Lab's declared operation read one anchor; in the Lab's projection such a box that does not fit leaves its element alone not actionable (`invalid_frame_geometry`); a path drag takes none (no record of one carries a sampling region); every other input, and every input under the identity and a pure scale, as before, byte for byte | sections 3, 4, 10 and 11 |
| #522 S5 | the Lab's requests the Runtime serves on an instance that declares a device model, under a rule on the safe area: each frame the Runtime captures for them takes the insets the model's declaration gives its logical display and rotation, as a run's frame does (it replaces their refusal `safe_area_unavailable`); every other instance as before | sections 9.3, 9.4 and 11, 0.12.170 |
| #522 S5b | a frame whose source records no rotation takes the one form of its model's declaration whose display is the frame's logical display, never one of two or more; a run's, a Lab request's and, on an emulator instance, the client forms' question alike; a source that records its rotation, and the question on a handset, as before | sections 9.3, 9.4 and 11, 0.12.170 |
| #522 S4e | a candidate layout's anchor (`package` 55; the coordinator's rulings of 12-20 on anchored scans): a layout of either kind names the one anchor (`display_anchor`) its slots' rectangles, its readable band and its shared read's rectangle move with, and so do the tracking area and the drags of every scan of it; on a translation each such box is placed whole and wholly inside the scale frame, never cut (a layout one of whose boxes does not fit is left alone unprojected; a scan of it fails before it sends anything, `outside_frame`), and such a scan draws its drags as declared, never cut to a part nor refused `translation_unsupported`, each sampling region carrying the anchor (`ledger` 17's member); fix round 1: the tap of a selected candidate of such a layout and a scan's page flip take its anchor too, so a slot is tapped where it is read, each placed strictly (`outside_frame` at `display_input_map`, nothing sent) and its regions carrying it; a layout without it, and every layout under the identity, a pure scale and a display within a pixel of the base's shape, as before, byte for byte | sections 3, 4 and 8, 0.12.183 |
| #522 C | the Lab, offline: `layout boxes`, where every box of a package's pages lands on a display of a given size under a rule given, by the adapter's own placement, and whether it fits, with a picture on request (the coordinator's rulings of 12-20 on the layout boxes row); every placement as before, byte for byte | section 14, 0.12.183 |

From DA-2a every frame a run recognises passes the crate's map (section 8), and from DA-3 every
input a run makes leaves through it (section 10); a 1280×720 package on a 1280×720 frame behaves
exactly as before, byte for byte. From DA-5ab the Lab's online observations and operations take the
same map and the same exit (section 11), and from the train of DA-5ab and DA-5cd its stored scenes
the same reduction as its live frames (section 12).

## 1 Spaces

- **Base**: the pixels of a task package's `coordinate_space`, `Wb × Hb`.
- **Logical display**: the display the frame was captured from (`logical_display_extent`),
  at its current rotation. Backends that take display coordinates (`adb input`) receive these.
- **Device frame**: the frame as delivered, upright (section 2.1). It equals the logical display
  except when a stream crops it (`CaptureFrameTransform::Crop`, #402 RD-3).
- **Scale space**: the layout (section 2.2) divided by the scale factor `s`, `Wc × Hc`. The
  nine anchors and every base region are placed here.
- **Scale frame**: the part of the scale space the device frame covers: the whole scale space
  for an uncropped frame, the crop divided by `s` otherwise. Recognition runs on it.

## 2 The map M

`DisplayMap::build(base, observation, rule)` builds the map of one frame. `observation` holds the
delivered frame's size, the logical display's size, its rotation when known, the crop when a
stream recorded one, and the insets in use (logical-display pixels at the current rotation).
`rule` is the mapping side of the game's declaration, which the contract crate parses (DA-4):
`scale_by` (`height` or `width`), `scale_area` and `anchor_area` (`screen` or `safe_area`);
`None` when the game declares no display layout. Workflow #392 DA-2b-B: for a game that declares
none, the rule an instance declares in its configuration (`instance.<id>.display_layout.*`, the same
three words, [runtime-config.md](runtime-config.md), "An instance's display layout") is the run's;
a game's own declaration always decides for its runs. Workflow #522 S1: an instance's rule may
write `scale_by` `factor` with the factor itself (`scale.factor_milli`, section 2.3) and no
`scale_area`; a game's declaration may not (`display_layout_invalid`). A map
holds while the frame size, display, rotation, crop, insets, rule and base hold.

### 2.1 Orientation (the rotation table)

A size is landscape (wider), portrait (taller) or square. A frame agrees with a package when
both have the same orientation or either is square; the ratio itself is never checked.

| Frame against package | Display's rotation | Disposition |
|---|---|---|
| agrees | any | mapped as delivered |
| disagrees | known, and the display agrees with the package | turned upright: clockwise at 90°, counterclockwise at 270° (the turn the device layer gives such frames); the sides swap |
| disagrees | known, and the display disagrees too | this frame cannot be mapped: `display_map_unresolved`, `orientation_mismatch` |
| disagrees | unknown | the host's `contained_task_geometry_unknown` |

A disagreeing frame of an agreeing display at 0° or 180° is left as delivered and then fails the
frame–display check below.

### 2.2 The layout and the frame–display check

- An uncropped frame is its own layout: the upright frame must have its display's aspect ratio,
  else the host's `contained_task_geometry_frame_display_mismatch`.
- A cropped frame is laid out on its logical display: the crop must be exactly the frame's size
  and lie inside the display, else the same refusal.

### 2.3 The scale factor `s`

`s = num / den`, reduced, integer only.

- **Without a rule**, only a pure scale maps: the layout must have the base's aspect ratio and
  no insets may be in use (insets of 0 are not in use); then `s` = layout width / `Wb`.
  Otherwise `layout_undeclared`. Workflow #479 F-3b (section 13): the base's aspect ratio
  exactly or within a pixel; each axis then has its own factor, the layout's width over `Wb`
  across (`s`) and its height over `Hb` down, one fraction when the ratio is exact.
- **With a rule**, `s` is the scale area's height over `Hb` (`by: height`) or its width over
  `Wb` (`by: width`). The screen is the whole layout; the safe area is the layout less the
  insets, and needs insets (declared, section 9; else the host's
  `contained_task_geometry_unavailable`) that leave a width and a height (else `collapsed`).
- **A factor given** (Workflow #522 S1, `by: factor`, an instance's rule only;
  [runtime-config.md](runtime-config.md), "An instance's display layout"): `s` is the rule's
  factor in thousandths, `factor_milli / 1000` reduced (1735: 347/200), taken as it is and measured
  on nothing, so no scale area is read and the rule writes none. The rounding table (section 5) is
  unchanged: every row reads `num / den`. On 2400×1080 for a 1280×720 base 1735 gives the scale
  space 1383×622 (`round_half_up(2400 · 200 / 347)`, `round_half_up(1080 · 200 / 347)`), a room of
  103 across and of −98 down.
- `s` below 1 is refused: `scale_below_base`.

### 2.4 Scale space, anchor area, frame area

- `Wc = round_half_up(layout width · den / num)`, `Hc` likewise.
- The anchor area `L` is the scale space less the anchor area's insets, each inset divided by
  `s` to the nearest (none for `screen`).
- The frame area is `(0, 0, Wc, Hc)` for an uncropped frame, and the crop's offset and size,
  each divided by `s` to the nearest, for a cropped one.
- Any of them left without width or height is `collapsed`.

### 2.5 Kinds

| Kind | When |
|---|---|
| `identity` | `s` = 1, the scale space is the base, the anchor area is all of it |
| `scale` | `s` > 1, the scale space is the base, the anchor area is all of it |
| `translate` | anything else (only under a rule) |

## 3 Nine-grid anchors and corners

- Each base coordinate has a zone per axis: `3x < Wb` is the start, `3x > 2 · Wb` the end,
  anything else the middle, both third lines included. The nine anchors (`top_left`, `top`,
  `top_right`, `left`, `center`, `right`, `bottom_left`, `bottom`, `bottom_right`) are the nine
  pairs of zones.
- A coordinate is placed at `L.x + x + room` across (and `L.y + y + room` down), where the room
  `L.width − Wb` counts nothing for the start, half rounded down (`floor`) for the middle, and
  all of it for the end.
- A box maps corner by corner: its top-left corner by the zones of `(x, y)`, its bottom-right
  corner by the zones of its open ends `(x + width, y + height)`. With an explicit anchor the
  whole box moves with that anchor and keeps its size. Workflow #522 S1 (the coordinator's ruling
  of 12-14, item 4): along each axis on its own, a search hint is the box moved whole by the zone of
  its first corner and moved whole by the zone of its far corner, the envelope of the two (the
  nearer start, the further end). Under a room of at least 0 the first corner's zone moves no
  further than the far corner's, so this is the box placed corner by corner, pixel for pixel as
  before. Under a negative room (the anchor area smaller than the base along that axis) it is never
  smaller than the box and covers both places the box may land: on 2400×1080 by the factor 1735
  (room −98 down) the hint (100, 200, 40, 80) across the first third line lands at 200 .. 280 by
  the start and at 151 .. 231 by the middle, and its corners' envelope is (100, 151, 40, 129)
  (since #522 S3a that rule by `factor` gives more, below; a rule by `height` or `width` keeps the
  corners' envelope). Workflow #522 S3a: under a rule by `factor` a search hint without an
  anchor is, along each axis, the envelope of the box moved whole by the start's, the middle's and
  the end's zone, whatever its corners' zones (the middle's move lies between the other two, so
  the start's and the end's give it): the box grown by |room| towards the room's side, then cut to
  the frame. On 2400×1080 by the factor 1734 with insets of 30 left and right on the safe area
  (scale frame 1384×623, anchor area (17, 0, 1350, 623), rooms 70 and −97) the hint
  (77, 680, 49, 18) is (94, 583, 119, 40), and the hint (100, 200, 40, 80) by the factor 1735 on
  the screen is (100, 102, 143, 178). A positional box, an explicit anchor, a point and a rule by
  `height` or `width` are placed as before.
- Workflow #522 S4a (0.12.170): a box with an anchor. No package can declare an anchor yet and no
  production caller gives one, so every run places as before, byte for byte; these are the
  adapter's placements for one (`DisplayMap::map_region`, `map_input_box` and `map_point` given
  `Some` anchor). Under every rule the box moves whole with its anchor and keeps its size: a search
  hint is not grown by S3a, and is cut to the frame, `outside_frame` only when nothing of it lies
  there, as before. A positional box (section 4, an input box among them) is placed **strictly**: it
  must lie wholly inside the scale frame, else `outside_frame`, and is never cut, since a colour
  probe's average or a text area cut short reads something else; a positional box without an anchor
  is cut as before. On 2400×1080 by the factor 1734 with insets of 30 left and right on the safe
  area (above) an anchor moves a coordinate by 17 + 0, 35 or 70 across and by 0, −49 or −97 down:
  x 1254 under `top` lands at 1306 (the device pixel 2265), x 512 under `right` at 599 (1039), x 100
  under `left` at 117 (203), y 200 under `center` at 151 (262); the box (600, 650, 40, 30) under
  `center` lands at 601 .. 631 down, past the frame's 623, so as a search hint it is
  (652, 601, 40, 22) and as a positional box `outside_frame`.
- Workflow #522 S4b (0.12.170; `package` 49): a package declares a box's anchor on the recognition
  side. A recognition target with a box of its own (a task file's `anchors[]`, `verify_templates[]`,
  `color_probes[]` or `ocr_targets[]` entry whose `region` is of the mode `rect`; a recognition
  pack's `template`, `color`, `color_digest`, `color_share`, `ocr` or `nn` target whose `region` is
  four numbers)
  may write `display_anchor`, one of the nine words above, and so may its `color_check` given as a
  rectangle, which without one of its own takes its target's
  ([resource-declarations.md](resource-declarations.md), "A box's display anchor"). Recognition
  places each such box with its anchor by S4a's placements: a search hint (a template's search
  region, a region a text is located in) moved whole and never grown, a positional box (a colour
  probe, a colour digest, a colour share, a colour check, a plain text area, an NN region) wholly
  inside the scale
  frame or `outside_frame` (section 8, "A declared anchor"). A box without the member and every
  box under the identity and a pure scale are placed as before, byte for byte; from Workflow #522
  S4c a target's `click` and every input that follows the target (section 10, "Found boxes") take
  its anchor too, and from Workflow #522 S4d an input's own box or point takes the anchor its click
  declares and a target's `click` the one it declares of its own (section 10, "An operation's own
  anchor"); every other input is placed as before. On
  2400×1080 by the factor 1734 with insets of 30 left and right on the safe area a colour probe
  (1254, 300, 20, 20) under `top` is read at (1306, 300, 20, 20) of the scale frame (its left edge
  the device pixel 2265), a text area (512, 400, 60, 30) under `right` at (599, 351, 60, 30) (1039),
  a search region (100, 200, 40, 40) under `left` at (117, 151, 40, 40) (203 across, 262 down), and
  a colour check (1200, 650, 60, 40) under `bottom_right` at (1287, 553, 60, 40).
  Since 0.12.184 the [standard-pack cross-check](package-reference.md) warns when packages disagree
  on a target's or candidate layout's anchor on a shared page (`package_bundle_anchor_divergent`).
- Workflow #392 DA-2b-A (the coordinator's ruling of 2026-12-03): under a translation a positional box
  (section 4) without an anchor moves whole with the zones of its **centre**,
  `(x + width / 2, y + height / 2)`, and keeps its size. The centre is judged exactly, a half pixel
  not rounded: across, it is the start when `3 · (2x + width) < 2 · Wb`, the end when
  `3 · (2x + width) > 4 · Wb`, the middle otherwise, both third lines in the middle as for a
  coordinate (down likewise with `y`, `height` and `Hb`). On 1280 across the first third line lies
  at 426 2/3: a centre of 426.5 is the start, one of 427 the middle.
- A mapped box with no width or height left is `collapsed`; it is then cut to the scale frame
  (the frame area's offset subtracted), and a box with nothing left is `outside_frame`. A point
  outside the scale frame is `outside_frame` too. Workflow #522 S1: a box with no width or height
  is `collapsed` before it is placed; a search hint or a positional box of positive size never is.
- **The invariant** (Workflow #522 S1, replacing "the anchor area holds the base" of DA-2b-A fix
  round 1): on an uncropped, upright frame every box of positive size inside the base lands in the
  scale frame or is cut short by it; a search hint is never smaller than itself, and a positional
  box keeps its size (a positional box taller or wider than the scale frame is cut to it). That
  holds while the anchor area is longer than a third of the base along each axis (on 2400×1080 by
  the factor 1735 it is 622 of 720 down); under a factor so large that it is not, a box may lie
  wholly outside the frame and is `outside_frame`, as any box outside it.

## 4 Region classes

| Class | Examples | Under a translation, without an anchor, across a third line |
|---|---|---|
| search hint | a template's area, a text to locate, a shared read's region | mapped corner by corner (it stretches; harmless); Workflow #522 S1: along each axis the envelope of the box moved whole by each corner's zone, the same under a room of at least 0, never smaller than the box under a negative one (section 3); Workflow #522 S3a: under a rule by `factor` along each axis the envelope of the box moved whole by the start's, the middle's and the end's zone, whatever its corners' zones: the box grown by the room's absolute value towards the room's side, cut to the frame (section 3) |
| positional | a plain text area, a colour probe, a slot, a still-frame region, an input box, a candidate layout's readable band, a scan's tracking area | moved whole with the zone of its centre, its size kept (section 3; the coordinator's ruling of 2026-12-03, which replaces the refusal `straddles_zones` of the coordinator's ruling of 2026-10-13, item 1) |

The identity and a pure scale never refuse a crossing box, and place every box where it is.
Workflow #392 DA-2b-A: no box is refused for crossing a third line any more; `straddles_zones` is
given by no build from 0.12.123 and stays registered for the records of the builds before it.
Workflow #522 S4a (0.12.170): with an anchor, which no package can declare yet, a box of either
class moves whole with it; a search hint is cut to the frame and a positional box must lie wholly
inside it or is `outside_frame` (section 3).

Workflow #522 S4b (0.12.170): a recognition target's own box whose package declares its anchor
(`display_anchor`, section 3) keeps its class below and moves whole with that anchor under every
rule: a search hint is not grown by S3a and is cut to the frame, a positional box must lie wholly
inside the scale frame, else its own target is left unread, which a page recognition depends on
only where a page's match does (section 8, "A declared anchor"). Every
box of a candidate layout, every input box and the kernel's own regions take no declared anchor in
this slice and are placed as below. Workflow #522 S4c: an input box that follows a target that
declares its anchor (its `click`, a box found of it) takes that anchor, placed strictly (section
10). Workflow #522 S4d: an operation's own boxes (and a navigation edge's, page operation's or
control point's) take the anchor their click declares, and a target's `click` the one it declares of
its own, placed strictly (section 10, "An operation's own anchor"); a candidate layout's boxes, a
scan's geometry and the kernel's own regions still take none. Workflow #522 S4e (0.12.183): a
candidate layout's slots' rectangles, its readable band and its shared read's rectangle (a search
hint without the member) take the anchor the layout declares, placed strictly, and so do a scan's
tracking area and its drags (section 8, "Scans"); a layout that does not fit is that layout's
refusal alone, `outside_frame`. The kernel's own regions still take none, but a select's slot
compared as a still-frames region takes its layout's.

What each region of a package is (DA-2b-A), as recognition reads it on a translated frame's scale
frame. A recognition pack: a template's search region, the region of an OCR target that locates
its text (`locate`) and a candidate layout's shared read's region are search hints; a colour
probe, a colour digest, a colour share, a template's colour check given as a rectangle, a plain OCR
text area, an NN target's region, a fixed slot's `rect` and (from Workflow #392 DA-2b-S fix round 1) a candidate
layout's `readable_band` are positional. The kernel's own: a stability region and a still-frames
region are positional. Kept as they are: lengths and offsets (a `template_relative` region, the
insets, top offset, height and least width of a region between two templates, whose bounds are its
two anchors' matches, a feature's `offset` and picture `region`, an `instance_rect`, a sample's jitter, a template's
`rect_move`), `full_frame` (the whole scale frame) and every input box (a target's, a slot's or a
layout's `click`), which the input side maps (section 10). So DA-2b-A places a candidate layout's
`readable_band` wherever recognition reads it on a scale frame (a select step's projection of one
frame). Workflow #392 DA-2b-S (0.12.124) places a scan's geometry the same way: its tracking area
(`track.area`) and its layout's `readable_band`, by which the session measures its viewports,
placed once by the map of the step's dispatched frame (section 8, "Scans"). DA-2b-A placed the
band as a search hint, corner by corner, and the first round of DA-2b-S the tracking area too.
Fix round 1 (the coordinator's ruling of 2026-12-03): both are rulers, not only where to
look. A scan measures by the band how far its first and last rows lie from the band's edges and
by the tracking area where its finger moves; stretched, the band put those edges where the list
is not and the gaps no longer matched the list. So both are positional, moved whole with the zone
of their centre and their size kept, and the band so in a projection of one frame too: one band
is never placed one way in a projection and another way in a scan. The identity and a pure scale
place both where they are, byte for byte.

## 5 Rounding table

Integer arithmetic only, so the same inputs give the same results bit for bit on every host.

| Use | Scale frame → device frame |
|---|---|
| a point | `round_half_up(v · num / den)` |
| an input box (click, long press, drag, path drag, page turn) | inward: left and top edges `ceil`, right and bottom edges `floor`; along an axis where that leaves no pixel, the one pixel holding the centre of the exact range, `⌊(a + b) · num / (2 · den)⌋` (Workflow #392 DA-2b-B fix round 1, the coordinator's ruling of 2026-12-03, replacing DA-NEAREST's `collapsed` there); a box with no width or no height is `collapsed` |
| an evidence or projection box | outward: left and top edges `floor`, right and bottom edges `ceil` |
| a length in base pixels (a brake, `cross_px`, `delta`, `min_segment_px`) | `round_half_up(v · num / den)`, then held to its own bounds by its caller |
| device frame → scale frame (the reverse; insets, the layout, the crop's offset) | `round_half_up(v · den / num)` |

`round_half_up` rounds halves towards positive infinity. Workflow #479 F-3b: on a display of
section 13 each axis takes its own factor in every row, the width's across and the height's down;
on every other map the two are `s`. Workflow #392 DA-NEAREST: an input point whose pixel falls
outside the inward device box of its own box then goes to that box's nearest pixel (section 10,
"Points").

**The far edges** (since 0.12.200). A box that lies wholly in the scale frame has its device box
wholly in the device frame, an evidence box and an input box alike: its right and bottom edges are at
most the frame's own, and where the pixel of its centre would be the first one past the frame it is
the frame's last. The scale frame's sides are the device frame's divided by `s` to the nearest pixel;
where that rounds up, its far edge times `s` lies up to `s / 2` past the device frame. By the factor
1734 a height of 1080 is 623 rows and 623 · 1.734 = 1080.28, so a region at the bottom of the scale
frame ended at the row 1081; by 1920 it is 562.5, 563 rows, and the last row's one-pixel box took the
pixel 1080. Until 0.12.200 the ledger's content check refused the recognition record of such a region
(`invalid_task_recognition_targets`), which ended the run at the first page that had one, and a press
in such a one-pixel box was `contained_task_input_out_of_bounds`; only a run's OCR observations were
held to the frame (section 8, "Evidence"). A box that leaves the scale frame on any side is mapped as
before, past the device frame, and what checks it refuses it. A point never leaves the frame
(section 10, "Points"). The factor, the scale frame's size and every other pixel are as they were,
so a stored calibration and an earlier record read as before. One input is recorded otherwise: a path
drag whose box ends at such an edge under a factor of 2 and more has its box end with the frame, its
points as before; the task evidence, which maps an input again to pair it with its step, no longer
pairs an earlier record of one.

## 6 Cropped frames and turned frames

- A cropped frame's regions lose the crop's offset (divided by `s`) and are cut to the frame;
  its inputs gain the crop's offset (device pixels) to become logical-display coordinates.
  Example: a 1080×2340 display cropped to 1080×2336 at y = 2, for a 1080×2340 package, is the
  identity: a region moves up 2, an input down 2, and a region in the two cropped rows is
  `outside_frame`.
- A turned frame's device pixels are the upright frame's; a backend that takes frame
  coordinates receives each input point with the quarter turn undone.

## 7 Codes

The crate's registry is `crates/display-adapter/src/codes.rs`, its fragment
`contracts/outcome-codes/display-adapter.json`. Two codes (#420 S4), both pending:

| Code | Category | `ladder_class` | Values |
|---|---|---|---|
| `display_map_unresolved` | error | `declaration_error` | `display_problem` (required); `stage`, `frame_width`, `frame_height`, `base_width`, `base_height`, `target_id`, `pack_operation_id` (optional) |
| `display_map_stale` | warning | `stability_warning` | `stage` (optional); registered by DA-1, first emitted by DA-3 (section 10) |

- Vocabulary `display_problem`: `layout_undeclared`, `scale_below_base`, `collapsed`,
  `outside_frame`, `straddles_zones` (no longer given from DA-2b-A, 0.12.123: a crossing
  positional box moves with its centre, section 3), `orientation_mismatch` (only a cause under the
  run's own end from DA-2b on); DA-2a adds `translation_unsupported`, `input_scale_unsupported` and
  `safe_area_unavailable` (section 8; DA-3 narrows `input_scale_unsupported` to a pure scale
  whose double is not a whole number, a vertical-brake drag under a scale, and a Lab declared
  operation's input on a frame of another size than its package; DA-3b takes the vertical-brake
  drag out of it, section 10; DA-5ab takes the Lab declared operation out of it, whose input
  leaves under the frame's map as a run's does, section 11; DA-NEAREST sends under every pure
  scale, so no input is refused with it, section 10); DA-4b-D adds
  `safe_area_declaration_invalid`,
  `safe_area_model_repeated`, `safe_area_model_undeclared` and `safe_area_form_undeclared`, with
  the optional values `path`, `other_path`, `json_pointer` and `config_key` (section 9.4);
  Workflow #392 DA-2b-B adds `between_zones` (stage `display_input_map`): a box or a point found
  on a translated frame's scale frame, which an input follows, lies in the room between two zones'
  stretches, where no base box or point is placed (section 10, "Found boxes"); fix round 1 (the
  coordinator's rulings of 2026-12-03): only one that lies wholly there along an axis, a box with
  a part outside it being clicked in its longest part that has a base box; and `collapsed` names
  an input box only when it has no width or no height, a box with no whole device pixel inward
  taking the pixel holding its centre (section 5; section 10, "Points").
  Workflow #392 (0.12.137, `runtime-client` 22; the coordinator's rulings of 12-05) adds
  `base_undeclared` and `base_not_unique`, which no map gives: a `DisplayRuleView` that names no
  base for a game of which the task package registry holds no admitted package, or admitted
  packages of more than one coordinate space (section 11, "The rule in effect"); and (item 19)
  `rotation_unknown`, which no map gives either: a `DisplayRuleView` that states no known rotation
  of the display for an instance that declares a device model under a rule on the safe area (from
  Workflow #522 S5b, 0.12.170: a handset, or an emulator instance whose declaration has not
  exactly one form of the frame's size); it
  does not say a run would be refused.
  Workflow #522 C2b (0.12.183) adds `calibration_missing`, which no map gives either: the
  instance's rule is `calibrated` and the entry has no factor with which to judge a frame.
  Since 0.12.184 a run resolves its own factor; since 0.12.185 the entries that do not measure
  answer it only where none is stored for the frame's shape (section 15).
  Workflow #479 IOS-ENTRY (0.12.119): on an iOS handset, a run's first frame refused at
  `display_map_build` with `orientation_mismatch` before its main package started ends the run as
  `contained_task_page_unknown`, this refusal its cause ([device-binding.md](device-binding.md),
  "A portrait frame at the entry"; since 0.12.205 on every handset), and so does (since 0.12.205) a
  dispatched run whose first frame gave its calibrated instance no factor (section 15); every other
  refusal ends a run as before.
- Locations (the value of `stage`): `display_map_build`, `display_region_map`,
  `display_input_map`.
- Refusals the host reports under its own codes: an unknown rotation
  (`contained_task_geometry_unknown`), a frame that does not show its display
  (`contained_task_geometry_frame_display_mismatch`), and a safe area without read insets
  (`contained_task_geometry_unavailable`).
- Every refusal ends only the run it belongs to, never the Runtime (#419).

## 8 The capture side (DA-2a: the identity and a pure scale)

Workflow #392 DA-2a, model 392 v1.2 §0.2 C1 to C3 and C10, §3.2, §5.1, §6.6, §8.3; the
coordinator's work order narrows the slice to the maps a 16:9 or 9:16 emulator gives: the
identity and a pure scale. Translations and cropped frames come with DA-2b, the input side with
DA-3.

- **The run's declaration.** The preparation of a run reads its game root's
  `display-layout.json` (when the root holds one, as DA-4 reads it) and keeps the parsed
  declaration for the whole run; every layer of the run (its prerequisite, entry recovery,
  interrupt and navigation packages) maps its frames under it. The mapping rule is built from it
  (`DisplayRule::from(&StandardPackDisplayLayout)`); the declaration's shape is the contract
  crate's only. A run without a standard-pack root, and the Lab's dry runs, map without one, as
  the Lab's online observations and operations do (section 11). Workflow #392 DA-2b-B: a run of a
  game that declares none (its root holds no `display-layout.json`, or there is no root) takes
  the rule its instance declares in effect at its preparation (section 2), as the run's declaration
  for the whole run; with neither, nothing changes.
- **The frame gate.** Every frame the kernel recognises passes one gate, at each of its six
  capture entries: the entry page, a navigation locate, a sample, a page frame, a reading's
  agreement frame and the Lab's dry-run select. The gate builds the frame's map from the frame's
  size and the geometry its producer recorded with it (`DisplayObservation::of_frame`: a producer
  that recorded none shows the frame as its own display, with no rotation, crop or insets), the
  package's base and the declaration:

  | Map | The scale frame | Otherwise |
  |---|---|---|
  | the identity, no crop | the frame itself, its own buffer | — |
  | a pure scale, no crop | the frame resampled once to the base's size (REC-5, area average) | — |
  | a translation, no crop, its anchor area at least the base along both axes (DA-2b-A) | the frame resampled once to `Wc` x `Hc` (REC-5, area average), its scene carrying the map | — |
  | a translation, no crop, its anchor area smaller than the base along either axis (refused by DA-2b-A fix round 1; passed from Workflow #522 S1) | the frame resampled once to `Wc` x `Hc`, its scene carrying the map | — |
  | any map of a cropped frame | — | `display_map_unresolved` (`translation_unsupported`), until DA-2b |
  | a frame turned upright | — | `display_map_unresolved` (`orientation_mismatch`), until DA-2b |
  | a refusal of the map | — | `display_map_unresolved` with the map's problem; a frame whose geometry does not show its display is `contained_task_frame_invalid` |

  Every refusal is at stage `display_map_build`, with the frame's and the base's sizes, and ends
  the run with no input, but one (below). It replaces `contained_task_frame_resolution_mismatch`,
  retired (§0.2 C10). Recognition, its regions and its lengths stay in base pixels on the scale
  frame; the frames of one observation keep one map (`recognition_sample_geometry_changed`, and
  for a candidate sample `candidate_sample_page_or_geometry_changed`). In a page graph's step
  confirmation and a step plan's wait after an input or an application effect, such an observation
  ends as a frame that did not confirm the step and the wait goes on in its window (#402 HS-5d,
  since 0.12.40; [application-lifecycle.md](application-lifecycle.md)).
  **The one exception** (Workflow #479 IOS-ENTRY, since 0.12.119; the coordinator's ruling of
  12-02): in the arrival wait after an application effect that starts the application (a `launch`
  or a `restart`; a page graph's step confirmation of such a step, a step plan's wait after it), an
  observation the gate refuses as a frame turned upright (`display_map_unresolved`,
  `orientation_mismatch`, `display_map_build`) is a frame that did not confirm the step, exactly
  as HS-5d's: the wait goes on in the same window after the same pause, and a window (with its
  extra rounds) spent so ends the wait with its own code and limit (`page_confirmation_failed`,
  `contained_task_linear_application_unconfirmed`), the gate's code neither the code nor a cause.
  A phone's screen behind a landscape application is its home screen, upright, and the application
  just started turns it a moment later; an emulator's desktop is landscape, so it never showed this.
  Every other wait (after an input, the entry, a page's own wait, a retry decision) and every other
  `display_problem` (`translation_unsupported`, the safe-area problems, …) end the run as above.
  The kernel tells no device kind: an Android phone that starts a landscape game from its upright
  launcher is the same case.
- **Evidence.** A recognition record's frame size is the device frame's; each recognised target's
  region is the device box that covers it (outward, and since 0.12.200 inside the device frame,
  section 5, "The far edges"). The task diagnostic stream's rows
  keep scale-frame pixels in this slice. Workflow #392 DA-2b-R: so do a run's OCR observations and
  its fields report ([ocr-fields.md](ocr-fields.md)) under every map but the plain identity: a
  region's evidence names the device frame's size, its anchor's match and the area read as the
  device boxes that cover them (held to the frame when they lay in the scale frame), and its
  offset and size the device box's, so the client binds the observation to the frame's
  recognition record under every map. Before it they kept scale-frame pixels and the client's
  projection of a run's fields on any frame but the base's size failed
  (`runtime_official_ocr_region_frame_mismatch`).
- **Geometry records and rebuilds.** The host builds the same map from the same frame for the
  run's task geometry. A passed observation names `display_map` (register §1.25 X7) when the map
  is not the plain identity; the identity leaves the record as it was. Workflow #522 S1 (`ledger`
  revision 14): the map of a rule by `factor` names `scale_by` `factor`, the factor as its
  `scale_num / scale_den` and no `scale_area`. A frame whose size, or
  whose producer's rotation, crop or insets, differ from those the run's map was built on reads
  the display's geometry again and is recorded `changed`, with the first change as its trigger
  (`extent_changed`, `rotation_changed`, `insets_changed`; register §1.25 X8); its map is rebuilt
  and the instance's display facts are published again when they changed. A frame of another size
  no longer fails the input prerequisite.
- **Input.** Before DA-3 the input side mapped nothing, so the host made an input only on a frame
  whose map was the plain identity, and under a pure scale the step sent nothing and the run ended
  `display_map_unresolved` (`input_scale_unsupported`, stage `display_input_map`). DA-3 removes
  that refusal for the pure scales whose double is a whole number: their inputs are mapped
  (section 10). DA-NEAREST removes it for every other pure scale.
- **Translations** (Workflow #392 DA-2b-A, 0.12.123; the owner's ruling of 2026-12-03: the special
  resolutions first, no package's declaration changed). Under a game's declaration, a frame whose
  map is a translation (the scale space or the anchor area is not the base: a display wider or
  taller than the base's ratio, or insets that move the anchors) and that is neither cropped nor
  turned passes the gate while its anchor area is at least the base along both axes. A translation
  whose anchor area is smaller than the base along either axis (a display narrower than the base's
  ratio scaled by height, one wider scaled by width, or insets that leave the anchors less than the
  base) has a negative room there, where a box placed corner by corner can collapse; fix round 1
  refused it at the gate as before DA-2b-A: `display_map_unresolved` (`translation_unsupported`)
  at stage `display_map_build`, with no recognition and no input. **The invariant** the gate kept
  so: on an uncropped frame whose anchor area holds the base, every box of positive size inside the
  base is placed inside the scale frame, a positional box with its own size and a search hint with
  at least its own (section 3; each zone's offset is nothing, half the room or all of it, none
  negative), so no placement a frame through the gate meets is refused, and a region never fails
  as `contained_task_recognition_failed` for its place. Workflow #522 S1 (the coordinator's ruling
  of 12-14, items 3 and 8): the gate passes a translation of an uncropped, upright frame whatever
  its room, and the invariant becomes section 3's: every box of positive size inside the base lands
  in the scale frame or is cut short by it, a search hint never smaller than itself (the envelope of
  its two landings) and a positional box with its own size. Only a cropped frame and a turned frame
  are refused as before. Going back: a Runtime before S1 refuses such a frame again, so take the
  rule that makes it (an instance's rule by `factor`, or one whose anchor area is smaller than the
  base) out of the instance before going back to it. A passed frame is resampled once to its scale frame, `Wc` x `Hc`, by the same
  primitive, and recognised there; its scene carries the frame's map, and every region recognition
  reads on it is placed by the map (section 4 for which region is which): the recognition pack is
  read by a copy of it whose regions are placed for that map and whose coordinate space is the
  scale frame's (`RecognitionEvaluator::on_scene`, kept per map), and the kernel places its own
  stability and still-frames regions. Lengths stay base pixels. A scene of base pixels is never
  read by a placed copy, and a translated frame's scene never by the package's own regions: such a
  read is refused, never made at the base place. So the entry page, a page frame and its samples
  (the frames of one observation keep one map), a navigation locate, a shared interrupt page, a
  guard, a select step's projection, a reading's frames and a still sample read a translated frame;
  a reading's frame goes to its recognition thread with its map (fix round 1), so its marks are
  read at their placed regions there too. The evidence names the device frame's size and each
  region as the device box that covers it, as
  under a pure scale. Until Workflow #392 DA-2b-B an input the kernel would draw on a translated
  frame was refused before it was drawn (`translation_unsupported` at `display_input_map`); from
  DA-2b-B (0.12.123) the kernel draws every click's, select's and step plan's input in base pixels
  as on the base, a box recognition found going back to its base box first, and the host sends it
  under the frame's map (section 10). Until Workflow #392 DA-2b-S a scan's and a list reading's
  viewports were refused there before the session read anything (`display_map_unresolved`,
  `translation_unsupported`, at stage `display_region_map`); from 0.12.124 they run ("Scans"
  below). The Lab's dry runs map without a declaration and never meet a
  translation. The identity and a pure scale read as before, byte for byte: their scenes carry no
  map and the package's own evaluator reads them.
- **A declared anchor** (Workflow #522 S4b, 0.12.170; fix round 1, the coordinator's ruling on the
  independent review). A placed copy of a recognition pack places each box whose package declares
  its anchor (`display_anchor`, section 3) with that anchor. Such a box that does not fit the scale
  frame (a positional box not wholly inside it, a search hint with nothing inside it) leaves its
  own target unread on that map: its refusal is `display_map_unresolved` (`outside_frame`, stage
  `display_region_map`, the target's `target_id`), every read of that target there (by a check, a
  guard, a reading, a field, a sample) is an evaluation error with that outcome, and every other
  target of the pack is placed and read as before. A page recognition reads no such target and
  judges a page by it only where the page's match depends on it: in `optional` never; in
  `required`, and in an `any_of` group none of whose other targets passed, only while no other
  target ruled the page out (a `required` target that did not pass, a `forbidden` one that passed,
  a group of read targets none of which passed); in `forbidden` only while every `required` target
  and every group passed. A page that does not depend on it is judged without it, with the match,
  the results and the message of the same page without the target (its results leave it out); its
  other targets are read in their order and with their skips as before, a located text that does
  not fit staying lazy. A page that depends on it is undetermined, never a page that did not
  match: a recognition with such a page, and no page that failed otherwise, ends with that target's
  refusal, `display_map_unresolved` with its values (the first such page's); a page that failed
  otherwise keeps its code, as does a check, a value test or a region relative to a match or between
  two templates that reads such a target (its evaluation error fails its page, as before). The
  table below says what each reader answers. A box without the member that does not fit still
  refuses the whole copy, byte for byte as before: every target of the pack answers that refusal,
  which names no `target_id`, and a page recognition fails `contained_task_recognition_failed`. A
  placed copy is kept per map and per kind of rule the map was built by (no rule, `by` `height`,
  `width` or `factor`): a search hint without an anchor is placed otherwise under a rule by
  `factor` (S3a) than under one by `height` or `width` that gives the same map, so the two never
  share a copy. Under the identity and a pure scale nothing is placed and the member reads nothing.

  | Reader | A target its scene's placed copy leaves unread |
  |---|---|
  | A run's page recognition: its entry, a page frame and its samples, a navigation locate, a shared interrupt check of the package's pages | as above: not read; an undetermined page ends the recognition `display_map_unresolved` with the target's values |
  | A step plan's look for another page on the frame it would pin | as a page recognition; an undetermined page is `check_failed`, as an error of that evaluation |
  | A step's guard | `contained_task_guard_evaluation_failed`, the refusal in its detail's `cause=` (unchanged) |
  | An operation's `when` | `contained_task_recognition_failed`, the refusal in its detail's `cause=` (unchanged) |
  | `expect_after` | unknown, never gone (unchanged) |
  | A reading's `when_seen` | not seen: the reading goes on to read its text, each recorded (unchanged) |
  | An online observation (one the Runtime serves the Lab) | as a page recognition; an undetermined page is that page's error and the observation `partial` |
  | The Lab's offline reads | a read of the target `validation_failed`, its values dropped (unchanged); the offline page detection as a page recognition, an undetermined page failing it as any page's error |

- **Scans** (Workflow #392 DA-2b-S, 0.12.124; the owner's ruling of 2026-12-03). A select step's
  scan and a `read_list` step's scan (one session) run on a translated frame through the gate as on
  the base. The session reads the scale frame, where recognition finds the anchors, reads the
  cards and judges the start, end and page checks at their placed regions. Its own geometry is
  placed once, by the map of the step's dispatched frame, for the whole scan: its tracking area
  (`track.area`) and its layout's `readable_band` are positional (section 4; fix round 1, the
  coordinator's ruling of 2026-12-03, which replaces this slice's first round, corner by corner),
  each moved whole with the zone of its centre and its size kept; a layout that declares no band
  has the whole scale frame. The session measures its viewports, pairs their anchors, joins them
  and judges the list's end at those places, and every length stays base pixels, the scale
  frame's: the steps, the tolerance, the edge margin, the spacing gaps and a card's extent. The
  content offsets and rectangles it records are the scale frame's (on a display with no room along
  the scan's axis its offsets are the base's). Its moves (a drag, a drag with a pause and a brake,
  a page flip) and the selecting tap are drawn in base pixels and leave through the frame's map as
  every input does (section 10), the tap's box, placed from the anchor the confirmation frame
  found, going back to its base box first ("Found boxes"). Each point of a drag moves with the zone
  of the centre of the box it was drawn in ("Points"). Fix round 2 (the coordinator's ruling of
  2026-12-03, which replaces fix round 1's part of the tracking area): a drag's boxes (`from`,
  `to`) are declared apart from the tracking area, which tracks the anchors and is not where the
  finger goes, and admission judges only the finger's displacement. So every drag the session can
  make is drawn only in the part of the base the map moves with the tracking area: along each axis,
  the pixels of the whole axis (0 to the base's length, not cut to the tracking area) whose
  one-pixel box the map moves by no more than the scan's `track.position_tolerance_px` more or less
  than it moves the tracking area. Each box of such a drag is cut to that part; a box inside it
  already is kept, so the same seed draws the same base points as on the base; nothing is cut for a
  brake, whose end the host takes from the drag's end by a length. Both ends then move alike within
  the tolerance and land on the list as the map moves it. On an axis without room, or with a room
  no larger than the tolerance, the part is the whole axis and nothing is cut: on 1334x750 by
  height (room 1 across) a drag from x 950, in the last third, moved 1, while its tracking area's
  centre lies in the middle third, moved 0, is drawn as declared. Only on an axis with more room is
  a box cut to the zones the map moves with the tracking area: on 1560x720 by height (room 280) a
  tracking area centred in the middle third (moved 140) draws across only from 427 to 852, so a
  drag declared from (852, 340, 100, 1) to (330, 340, 98, 1) is drawn from (852, 340) to
  (427, 340) and leaves from (992, 340) to (567, 340); left whole, its press box would have moved
  280 and its end box nothing. The drags a session can make: a select step's advance, its reverse
  (the corrective), the reposition reversed (the rewind, which its return takes too) and the
  reposition forward (its return's); a list reading's advance and its reverse, and its rewind only
  when its `start.rewind` is `true`; a drag the session never makes is neither cut nor judged. A
  drag it can make with a box that keeps nothing in the part, a box lying wholly in zones the map
  moves otherwise than the tracking area, is refused when the session starts, before the scan
  sends anything: `display_map_unresolved` (`translation_unsupported`: such a scan is not done
  under such a translation yet) at stage `display_input_map`, the failure's detail naming the
  declared drag and box (`advance.from`, `advance.to`, `reposition.from` or `reposition.to`). It
  waits for a package to be able to declare which anchor a drag follows; meanwhile record the
  drag's boxes in the zone the tracking area's centre lies in. A page flip's tap is drawn in its
  own box, as every tap. Every frame of a scan keeps the dispatched frame's page and
  geometry, as before. The identity and a pure scale scan as before, byte for byte; the offline
  entries (a saved sequence's dry runs, the Lab's list check) map without a declaration and never
  meet a translation.
  **A layout's anchor** (Workflow #522 S4e, 0.12.183, `package` 55; the coordinator's rulings of
  12-20 on anchored scans). A candidate layout may declare its anchor (`display_anchor`,
  [resource-declarations.md](resource-declarations.md), "A box's display anchor"); a scan of it then
  places its tracking area and the layout's band whole with that anchor, each wholly inside the
  scale frame (and the layout's shared read's rectangle likewise), and its drags follow the
  tracking area's anchor: every drag the session can make is drawn as declared, nothing cut to a
  part of the base and nothing refused `translation_unsupported`, and each box of it must lie
  wholly inside the scale frame where the anchor places it. A box that does not fit fails this
  scan before it sends anything: `display_map_unresolved` (`outside_frame`) at
  `display_region_map` for the tracking area, the band or the shared read, at `display_input_map`
  for a drag's box, the detail naming the drag and its box. Every sampling region of a drag carries
  the anchor (`display_anchor`, `ledger` 17's member), so the host sends each point, and the task
  evidence pairs it, in the anchor's zones; the brake's length is as before. Fix round 1 (the
  coordinator's rulings of 12-20 on anchored scans, items 10 to 13): a layout's anchor reads and
  taps by the same map. A page flip of the scan (its `advance` or `reposition` of the kind `rect`,
  either way) takes the anchor as its drags do, its box wholly inside the scale frame where the
  anchor places it, else the scan fails before it sends anything (`outside_frame` at
  `display_input_map`, the detail naming `advance.rect`, `advance.back_rect`, `reposition.rect` or
  `reposition.back_rect`); and the tap of the selected candidate of such a layout, a single-frame
  select's or a scan's, leaves in the anchor's zones: a fixed slot's `click` placed strictly with
  it, a `repeated_anchor` candidate's `click` found on the scale frame brought back to the base in
  the anchor's zones alone (never `between_zones`) and placed strictly again; one that does not fit
  is `display_map_unresolved` (`outside_frame`) at `display_input_map` with nothing drawn or sent,
  and every sampling region of the tap carries the anchor. On 2400×1080 by the factor 1734 with the
  anchors on the safe area a slot (512, 300, 60, 40) kept to `right` is read at (599, 251, 60, 40)
  and its click (542, 320, 1, 1), its centre, is tapped at the device pixel (1091, 470), the centre
  of the slot as read; without the member the same click leaves at (1030, 470) as before. An
  operation's own click keeps its own anchor (section 10, "An operation's own anchor"). Recognition places the same layout's slots, band and shared read with the anchor
  in every projection of a translated scene (a select step's, an online observation's, and the
  Lab's on a scene brought under a rule), strictly: a layout one of whose boxes does not fit the scene is left alone
  unprojected there, its projection answering `display_map_unresolved` (`outside_frame`,
  `display_region_map`) with its values, and every target and every other layout is read as
  placed. A scan of a layout without the member is placed, cut and refused as above, byte for
  byte, and under the identity, a pure scale and a display within a pixel of the base's shape the
  member moves nothing.
- **The safe area.** No capture backend reads insets; a frame's insets are declared (section 9).
  A declaration that measures on the safe area on a frame without insets (a handset that declares
  no device model) ends the run with `contained_task_geometry_unavailable` (`display_problem`
  `safe_area_unavailable`) before any input.
- **A second comparison on a resampled frame** (Workflow #392 RM-1, 0.12.141; the coordinator's
  rulings of 12-06). The scene of a scale frame the gate resampled (a pure scale, F-3b and a
  translation alike) is marked with the delivered frame's size (`Scene::with_resampled_from`); the
  identity's is not. Its pixels are not changed: the scale frame's bytes, and every hash and file
  made of them, are as before. Every entry of a run, the read-only observation and the Lab's live
  and offline readings take their scenes from that one place (`ScaleFrame::scene`), so all are
  marked alike; the two that resample by themselves, the layout probe (section 14) and the
  conversion of a recording's end frames (section 12), are not; a scene that is not marked keeps
  nothing for it. Workflow #522 S2: under a rule given the layout probe takes its scene from that
  place too, marked, and still compares once (section 14, it searches the exact score maps
  itself). On a marked scene a template target's evaluation (a page's `required`, `any_of`,
  `optional` and `forbidden` targets, a check's members, a guard, an `expect_after` target, a
  relative OCR region's anchor) of a pack that compares by `ccoeff_normed` first compares as
  before; when a candidate of that search reaches its bar in gray (its threshold less the
  instance's allowance) nothing more is computed, whether the target then passed or its relative
  colour, its luma floor or its second place (`unique`) refused it (fix round 1, the coordinator's
  ruling of 12-06, item 13: such a refusal tells another state of the same element, which a wider
  smoothed peak must not move the colour's sample onto). A pack that compares by `ccorr_normed`,
  as one that declares no metric does, is judged as before on every frame (fix round 1, item 11:
  there a flat window scores the template's flat-field score, which smoothing raises past the
  floor admission held the template to). When no candidate reached it, the same search is made
  once more on both sides smoothed: the
  region's gray plane, smoothed with its neighbours in the scene past the region's edges (the
  scene's edges replicated), and the template alone (its edges replicated), by one Gaussian of σ one
  scale-frame pixel cut at radius 3, in 16.16 fixed point (weights 291, 3539, 15862, 26152, 15862,
  3539, 291, one rounding half up at the end, the same bytes on every host); the same metric,
  region, factors and mask (the same pixels, selected by the template's gray values before it was
  smoothed), the same joint acceptance (a relative colour and a luma floor, read on the scene's own
  pixels) and the same second place (`unique`). A template as large as its region along either axis
  (one compared at a fixed place) is searched, this time only, in its region widened by a pixel on
  each side, within the scene. A match of the second comparison that reaches the same bar counts:
  the evaluation's score and box are its; a `forbidden` mark found so is present. A template that
  reaches its bar neither time is judged as before, at the first comparison's score and box. A
  candidate layout's region batch (its features read at an offset and its pool) and a
  `repeated_anchor` anchor's enumeration are not compared a second time yet: on a resampled frame
  they compare once, as before. Nor is a template read from one of the instance's template
  variants (Workflow #392 RM-1b; [runtime-config.md](runtime-config.md), "Template variants"), an
  image already cut for its display: it is compared once, its region not widened, and judged as
  with the switch off; a template the same evaluator reads at its own path is compared a second
  time as above. A match the second comparison found carries `smoothed`
  `{sigma_milli, scale_milli, dx, dy}` on its template evaluation (`ledger` revision 13; the task
  diagnostics' template row, the Lab's answers): σ 1000, the factor 1000 (the scene as resampled,
  this release's only one), and how far its box lies outside its region along each axis (0 inside,
  a negative number of pixels before it, a positive one past it; only a fixed place's box lies
  outside, by a pixel at most). Every other evaluation records nothing new; an OCR region whose
  anchor reached its bar so names the anchor's score and box in its evidence (`anchor_match`) but
  not how it was found (the anchor's own template row says it). A region a candidate layout places
  from an anchor found so moves with the anchor's box, by a pixel at most for an anchor compared at
  a fixed place, so a region batch placed against the frame's edge may then leave the frame and
  fail as any region outside it does; only an anchor its first comparison did not find takes the
  second, so only a page not recognised before meets it. The switch
  `execution.smoothed_retry.enabled` ([runtime-config.md](runtime-config.md), "A second comparison
  on a resampled frame") turns it on and off; it is off unless the configuration turns it on (fix
  round 1, item 20), and off, a resampled frame is judged as before, byte for byte. The
  second comparison lifts a similar template that differs only in a detail as well, so the Runtime
  compares once until saved frames read offline with it, each match found so marked `smoothed`,
  show that only the right marks pass. The Lab's offline readings of saved frames compare once too
  unless they are told that the switch is on (`--smoothed-retry`, since 0.12.199; section 11); the
  evaluator's own default, on, is neither's.
  Each search keeps its own 5 s limit; a smoothed region (14 multiply-adds a pixel) is kept with
  its scene for the next template in the same region, and its transforms apart from the region's
  own.

## 9 The declared safe area (DA-4b-D)

Alice's ruling 69 (2026-10-26, board #392): 「只有安全区适配不做，但是需要留出来声明式的安全区接口，也就是说可以
依照声明的文件直接切换安全区形态」 and 「一份文件对应一个机型或多个机型，并且修改设置后实时生效」. The Runtime does
not adapt to a device's safe area by itself: it never reads a display's cutout (no `dumpsys
display` parsing, no `display.safe_area.reported`) and never detects a device's model. It offers a
declared interface instead: files declare device models and their insets, an instance declares
its model by a setting, and either change takes effect while the Runtime runs. This section
replaces the DA-4b row of model 392 v1.2 (§4.5 keeps its arithmetic; §8.2 is not done).

### 9.1 The declaration file `actingcommand.display-safe-area.v1`

Every regular file of the declaration directory (9.2) whose extension is `json` (any case) is one
declaration; other entries are not read. A file declares one or more device models and, for
them, the insets of each display size and rotation it covers:

```json
{
  "schema_version": "actingcommand.display-safe-area.v1",
  "models": ["neutral-model-a", "neutral-model-b"],
  "forms": [
    {
      "display": {"width": 1000, "height": 2000},
      "rotation": "r0",
      "insets": {"left": 0, "top": 80, "right": 0, "bottom": 0}
    },
    {
      "display": {"width": 2000, "height": 1000},
      "rotation": "r90",
      "insets": {"left": 80, "top": 0, "right": 0, "bottom": 0}
    }
  ]
}
```

| Member | Rule |
|---|---|
| `schema_version` | exactly `actingcommand.display-safe-area.v1` |
| `models` | a non-empty list of non-empty strings, none twice: the device models the file declares (any names; the Runtime compares them as written) |
| `forms` | a non-empty list; no two forms with the same `display` and `rotation` |
| `forms[].display` | `{width, height}`, each at least 1: the logical display, device pixels, at that rotation (the frame's `logical_display_extent`) |
| `forms[].rotation` | `r0`, `r90`, `r180` or `r270`: the display's rotation as the frame's geometry records it (a top cutout lies on another side at `r90` than at `r270`) |
| `forms[].insets` | `{left, top, right, bottom}`, device pixels of that display at that rotation; `left + right < width` and `top + bottom < height` |

Every member is required and no other is read. A file that breaks a rule is refused at the JSON
pointer of its first unknown, missing or misfit member (empty for the whole document). One model
may be declared by one file only. As JSON Schema (draft 2020-12):

```json
{
  "$id": "actingcommand.display-safe-area.v1",
  "type": "object",
  "additionalProperties": false,
  "required": ["schema_version", "models", "forms"],
  "properties": {
    "schema_version": {"const": "actingcommand.display-safe-area.v1"},
    "models": {"type": "array", "minItems": 1, "uniqueItems": true,
               "items": {"type": "string", "minLength": 1}},
    "forms": {"type": "array", "minItems": 1, "items": {
      "type": "object", "additionalProperties": false,
      "required": ["display", "rotation", "insets"],
      "properties": {
        "display": {"type": "object", "additionalProperties": false,
                    "required": ["width", "height"],
                    "properties": {"width": {"type": "integer", "minimum": 1, "maximum": 4294967295},
                                   "height": {"type": "integer", "minimum": 1, "maximum": 4294967295}}},
        "rotation": {"enum": ["r0", "r90", "r180", "r270"]},
        "insets": {"type": "object", "additionalProperties": false,
                   "required": ["left", "top", "right", "bottom"],
                   "properties": {"left": {"type": "integer", "minimum": 0, "maximum": 4294967295},
                                  "top": {"type": "integer", "minimum": 0, "maximum": 4294967295},
                                  "right": {"type": "integer", "minimum": 0, "maximum": 4294967295},
                                  "bottom": {"type": "integer", "minimum": 0, "maximum": 4294967295}}}
      }}}
  }
}
```

The schema cannot say three rules, which the Runtime checks as well: the insets leave a width and
a height, no two forms of a file share a display and a rotation, and no model is in two files.

### 9.2 The keys

| Key | Type, default | Meaning |
|---|---|---|
| `display_safe_area.directory` | string, `display-safe-area` | the directory of the declaration files; a relative path resolves against the Runtime's state root; empty is refused |
| `display_safe_area.check_interval_ms` | milliseconds `0..=3600000`, `1000` | the least time between two reads of the directory; 0 reads it at every frame that needs it |
| `display_safe_area.model` | string, empty | the device model every instance declares unless it names its own; empty declares none |
| `instance.<id>.display_safe_area.model` | string, default the section's `display_safe_area.model` | the device model the instance declares (the `instances[]` entry's `display_safe_area.model`) |

Every key is settable ([runtime-config.md](runtime-config.md), "The `display_safe_area` section").

### 9.3 Which insets a frame takes

Only a run whose game's display declaration measures the scale or the anchors on the safe area
(`scale.area` or `anchor_area` `safe_area`) asks (Workflow #392 DA-2b-B: or whose instance's rule
does, for a game that declares none; it is the run's declaration then, section 8). A `screen` declaration, a run without a
declaration and a frame whose producer recorded no geometry are never touched by any declaration
file or setting. For a frame of such a run, the host reads the instance's model in effect at that
frame and:

| Instance | Insets |
|---|---|
| declares a model | the insets of the form whose `display` is the frame's logical display and whose `rotation` its recorded rotation, in the file that declares the model; for a frame whose source records no rotation, of the one form whose `display` is the frame's logical display, when the file has exactly one (Workflow #522 S5b) |
| declares none, an emulator (no handset bound) | 0 on every side: an emulator needs no file |
| declares none, a handset | none: `contained_task_geometry_unavailable` (`safe_area_unavailable`), section 8 |

Workflow #522 S5 (0.12.170): the Lab's requests the Runtime serves under such a rule take the
same insets, frame by frame: each frame the Runtime captures for one takes what this table gives
it, by the logical display and the rotation its capture recorded (section 11).

Workflow #522 S5b (0.12.170): a source that records no rotation (`not_provided_by_source`, an
emulator's screenshot source) is matched by the display alone. When the model's file has exactly
one form whose `display` is the frame's logical display, whatever that form's `rotation`, the frame
takes its insets; when it has two or more (of other rotations, where a cutout lies on other sides)
the Runtime never chooses between them, and with none the frame is refused as before (9.4). A
source that records its rotation is matched by the display and the rotation as before, even where
the file has one form of that display. Every handset's source records its rotation (or gives no
frame), so only an emulator's frames are matched by the display alone. One function decides this
for a run's frame, a Lab request's frame and the question the client forms ask on an emulator
instance (section 11, "The rule in effect"), so they never disagree; asked without a rotation on a
handset (the coordinator's ruling), whose display turned the other way shows the same size with
its insets on other sides, the question is answered `rotation_unknown` as before.

Workflow #479 IOS-RUN (0.12.116): an iOS handset is a handset here. Its frames record their
geometry (source `acib_screenshot`), the display the picture itself and the rotation its shape says
(`r0` portrait, `r90` landscape, by `picture_shape`), so its model's forms name those: a phone
without a notch declares 0 on every side for its portrait picture at `r0` and its landscape picture
at `r90` ([device-binding.md](device-binding.md), "An iOS handset", "The safe area").

The insets are stamped on the frame's own geometry (`CaptureGeometry.safe_insets`, register §1.25
X6), where the run's map (section 2) and the kernel's frame gate read them. A map they move is a
translation, which waited for DA-2b until DA-2b-A (section 8, "Translations") passes it while its
anchor area is at least the base along both axes (insets that leave the anchors less than the base,
for example a top inset under a scale by width on the screen with the anchors on the safe area,
still waited until Workflow #522 S1, which passes them too); insets
that leave the scale space and the anchor area as the base (for example a top inset under a scale
by width on the safe area with the anchors on the screen) keep the identity.

**Live effect.** The directory is read again at a frame once `display_safe_area.check_interval_ms`
has passed since its last read; files of the same names and bytes as before (their SHA-256) keep
the catalog they had, any change is parsed again. The model setting is read at every frame. So an
edit of a declaration file, or a change of an instance's model (`ConfigureSettings`, MCP
`ac_config_set`), takes effect from the next frame that reads it, without a restart: the frame's
insets differ from those the run's map was built on, its geometry is read again and recorded
`changed` with trigger `insets_changed`, and the map is rebuilt (DA-2a's C2 path, section 8).

**What a record shows.** The insets in effect are those of the frame in the run's
`task.geometry_observed` records (`frame.producer.safe_insets`); a map that measures on the safe
area names its insets' source `declared` (`display_map.insets_source`, X7), an emulator's 0
included. `display.safe_area.declared` and `display.safe_area.reported` (X10) keep no writer.

### 9.4 Refusals

A frame whose declared insets cannot be given ends its run before any input,
`display_map_unresolved` at stage `display_map_build` with the frame's `frame_width` and
`frame_height` (only that run; never the Runtime, #419):

| Case | `display_problem` | Values |
|---|---|---|
| the directory or a file cannot be read, or a file breaks 9.1 | `safe_area_declaration_invalid` | `path` (the file, or the directory), `json_pointer` |
| one model in two files | `safe_area_model_repeated` | `path` (the later file in name order), `other_path` (the earlier) |
| no file declares the instance's model (a directory that does not exist declares none) | `safe_area_model_undeclared` | `config_key` (the setting the model was read from), `path` (the directory) |
| the model's file covers no display size and rotation the frame shows (a source that records no rotation: until Workflow #522 S5b no form matched it; from 0.12.170 the file has not exactly one form of the frame's display size, 9.3) | `safe_area_form_undeclared` | `path` (the file) |

A broken directory refuses every model until it is mended: a file that does not parse may declare
any model. Workflow #522 S5 (0.12.170): a frame the Runtime captures for a Lab request of such an
instance is refused the same way, with the same values, and ends that request before any input
(section 11).

## 10 The input side (DA-3)

Workflow #392 DA-3 (0.12.59), model 392 v1.2 §0.2 C2, C4 to C6, §4.6, §4.7, §6, §9; the
coordinator's work order narrows the slice to the maps the capture side admits (section 8): the
identity and a pure scale. Its fix 1 (the coordinator's rulings after the independent review)
narrows the pure scales to those whose double is a whole number, routes the Lab's declared
operations through the same refusal, and pairs the task evidence in one coordinate system.
Workflow #392 DA-3b (0.12.59; the coordinator's ruling of 11-13 on board #392, route E) sends the
vertical-brake drag under those scales too ("The vertical brake"), with no interface revision.
Workflow #392 DA-NEAREST (0.12.111; the coordinator's ruling in the slice's work order) sends under
every pure scale: a point that rounds outside the device box of its own box goes to that box's
nearest pixel, only inside its own box and at most one device pixel along each axis ("Points"),
with no interface revision, no new code and no record gaining a member.

- **One exit.** Every input of a run (its own steps and its layers', a select's candidate, a
  linear step, a scan's moves and page flips, a store step's tap) leaves for the device at one
  place, the host's input of the run, after the input prerequisite. The kernel makes, checks and
  records every input in base pixels as before. A Lab declared operation's input, which the
  kernel makes in base pixels too, leaves at the Lab's own exit under the rule below ("The Lab's
  declared operations").
- **The identity.** Under the plain identity (section 8) the input leaves exactly as the kernel
  made it: nothing is mapped, kept, read or recorded beyond what was before. What remains on the
  path is the check DA-2a made, whether the run's map is the plain identity, and the same check
  where the step's effect intent is recorded; on a Lab declared operation's path, one comparison
  of the frame's size with the package's base.
- **The maps it sends under.** The identity and every pure scale (`DisplayMap::admit_input`), each
  axis's factor whatever it is: 3/2, 2, 5/2, 3, … and, from DA-NEAREST, 5/4, 4/3, 8/5, 9/4, … and
  the two factors of section 13 (1334×750: 667/640 across and 25/24 down). Under any other map the
  input is refused before anything is sent, with the token the frame gate gives that map,
  `display_map_unresolved` at stage `display_input_map` with the frame's and the base's sizes: a
  translation or a cropped frame `translation_unsupported`, a turned frame
  `orientation_mismatch`. The capture side refuses such frames first, so no run reaches this
  refusal before DA-2b; from DA-2b-A the capture side passes a translation, and the kernel refused
  an input it would draw on such a frame first, with the same refusal at the same stage, before
  the input was drawn (section 8, "Translations"). Workflow #392 DA-2b-B (0.12.123; the owner's
  ruling of 2026-12-03, the special resolutions first): the input side sends under every
  translation the capture side admits, an uncropped, upright frame whose anchor area holds the
  base (`DisplayMap::anchors_hold_the_base`), each point by "Points" below; a cropped frame and a
  translation whose anchor area is smaller than the base stay `translation_unsupported`, a turned
  frame `orientation_mismatch`. No interface revision moves for it and no record gains a member.
  Workflow #522 S1 (the coordinator's ruling of 12-14, item 3): the input side sends under every
  translation of an uncropped, upright frame, its anchor area smaller than the base or not, as the
  frame gate passes it; a cropped frame stays `translation_unsupported` and a turned frame
  `orientation_mismatch`. A point drawn in no box keeps its own zone and lands in the scale frame
  under section 3's invariant; a point drawn in a box larger than the scale frame may fall outside it
  (`outside_frame`). Until DA-NEAREST a pure scale whose double is not a whole number was
  refused `input_scale_unsupported` at the run's first input, whatever its point, because a point
  on a box's edge could round outside the box's device box; DA-NEAREST moves such a point into its
  box instead ("Points"), and no input is refused with that token any more.
- **The vertical brake.** `InputAction` and the device layer hold a
  `single_touch_drag_with_vertical_brake_v1`'s brake at exactly 100 pixels; on a scaled device the
  package's brake of 100 base pixels is `round_half_up(100 · s)` device pixels. DA-3b: under a
  scale other than 1 the host sends such a step as a `single_touch_drag_with_pause_and_brake_v1`:
  its press and its corner mapped as every point is ("Points"), drag `horizontal_duration_ms`
  (200 ms), pause `corner_hold_ms` (150 ms), and the brake to `(x2′, y2′ − round_half_up(100 · s))`
  over `brake_duration_ms` (200 ms). At 2 the drag (300, 150) → (20, 150) → (20, 50) leaves as
  (600, 300) → (40, 300) → (40, 100). For the same points the device layer performs both kinds
  with the same events: the press, a segment of the MAA 2.0 curve over 200 ms, a hold of 150 ms, a
  segment over 200 ms, the release (the vertical kind's slopes are constants no plan reads). A
  brake end above the scale frame (a corner less than the brake below the top) is
  `contained_task_input_out_of_bounds`, never moved; the kernel makes no such drag, since its
  corner lies at least the brake below the top. No interface
  revision moves and no code is added: `InputAction::validate` and the device layer accept the
  drag sent as they do today. Under a scale of 1 the drag leaves as the kind it is, byte for byte
  as before. A reader sees the bundle's kind in the effect intent and the sent kind in the input
  intent ("Records").
- **Stale.** The host reports `display_map_stale` (warning, stage `display_input_map`;
  `DisplayMap::current_for`) in exactly one case: an input whose frame reference names a frame of
  another size than the frame the run's map was last built for. Nothing is sent, and the run ends
  with it. The input prerequisite already requires the run's last frame to be the frame its
  geometry and map were taken on, and the map is rebuilt on every frame whose geometry changed
  (section 8), so the code reports a stale map only for an input decided on an earlier frame than
  the last one taken when the two differ in size. A change of the display's geometry after the
  last frame was taken (a rotation, a resize before the input) is not detected in this slice: the
  input leaves under the map of the last frame. That detection belongs to the rotation
  verification slice.
- **Points.** Each point goes into the scale frame by the anchor of its own zone (outside it:
  `outside_frame`), then to the device frame `round_half_up(v · s)` (section 5). Workflow #392
  DA-2b-B: a point drawn in a box goes by the zones the box moved with instead, under a
  translation the zones of the box's centre (section 3; the box is an input box, a positional box
  of section 4), so it keeps its place in the box wherever its own zone lies: on 1560x720 by height
  the tap (421, 310) drawn in (420, 300, 40, 40), whose centre (440) is in the middle third, leaves
  at (561, 310), moved by 140 with its box. A point drawn in no box, and a brake's end, keep their
  own zone (a brake's end follows its corner as before). Under the identity and a pure scale every
  zone places a coordinate at the same place, so nothing changes there. Its **bound** is
  the box the step drew it in, cut to the scale frame, and that box's device box rounded inward:
  the step's effect intent names those boxes (its sampling regions: a tap's or a long press's one,
  a drag's press and end), and a path drag's points are bound by its own box. A point drawn in no
  box and a brake's end ("Kinds") are bound by the scale frame and the device frame. A box's device
  box is its inward box (section 5); Workflow #392 DA-2b-B fix round 1 (the coordinator's ruling of
  2026-12-03; it replaces the DA-NEAREST sentence "A box with no whole device pixel is
  `collapsed`"): along an axis where the inward box keeps no pixel, the device box is the one pixel
  holding the centre of the box's exact device range, `⌊(a + b) · s / 2⌋`; every factor being at
  least 1, a box at least one base pixel long has an exact range at least one device pixel long,
  so that pixel's centre lies in the range (the point stays in the declared box; the pixel reaches a
  little past it). Only a box with no width or no height is `collapsed`. A point whose pixel lies in the device frame and in its device
  bound is sent there. DA-NEAREST (the coordinator's ruling in the slice's work order: a point may
  move, only inside its own box and by at most one device pixel): a point inside its bound in the
  scale frame whose pixel falls outside the device bound goes to the device bound's nearest pixel,
  along each axis on its own (a corner may move one along each); a point outside its bound in the
  scale frame is `contained_task_input_out_of_bounds` and is not moved. Every refusal sends
  nothing. So no point inside its bound is refused for its rounding, whichever point of its box
  was drawn (a declaration error must be the same on every run). Workflow #522 S4a (0.12.170): a
  caller may give an input's boxes and points their anchors, in the order of its points
  (`DisplayMap::send_input_anchored`, `device_input_anchored`: the `i`-th for the `i`-th point's box,
  or for the point itself where it was drawn in no box; a path drag's own box takes the first). A box
  with an anchor is placed with it strictly (section 3: wholly inside the scale frame, else
  `outside_frame`, nothing sent) and its points move with the anchor's zones; a point drawn in no box
  with an anchor moves with the anchor's zones, bound by the frame; a brake's end follows its corner
  as before. Workflow #522 S4c (`ledger` 17): the host, the task evidence and the Lab's declared
  operation give each box the anchor its effect intent's sampling region carries (`display_anchor`,
  read by `sampled_input_boxes`), which only an input that follows a target that declares its anchor
  carries ("Found boxes"); the Lab's press of an element has no effect intent and takes the anchor
  the package declares for the element's target instead (section 11); every other input leaves as
  before, byte for byte. Workflow #522 S4d: so does an input whose click declares its own anchor
  ("An operation's own anchor"), each of its regions carrying it.
  - *At most one device pixel* (on one axis, `s = num / den ≥ 1`, which every map has: a smaller
    factor is `scale_below_base`). A box `a ≤ v < b` whose device box `⌈a · s⌉ ≤ X < ⌊b · s⌋`
    holds a pixel sends its point `P = ⌊v · s + ½⌋`, and `⌊a · s + ½⌋ ≤ P ≤ ⌊(b − 1) · s + ½⌋`.
    Below: `⌊a · s + ½⌋ > a · s − ½ > ⌈a · s⌉ − 3/2`, so `P ≥ ⌈a · s⌉ − 1`. Above: `s ≥ 1` gives
    `(b − 1) · s + ½ ≤ b · s − ½`, so `P ≤ ⌊b · s⌋`, one past the box's last pixel `⌊b · s⌋ − 1`.
    Either way the nearest pixel of the box is at most one away. Fix round 1, a box whose inward
    box is empty along the axis: that needs `s < 2` and `b = a + 1` (a span of at least two base
    pixels, or a factor of at least 2, covers a whole device pixel), the point is `v = a` and its
    device box the pixel `p = ⌊a · s + s / 2⌋`; `s ≥ 1` gives `p ≥ ⌊a · s + ½⌋ = P`, and
    `s < 2` gives `p < a · s + 1`, so `p ≤ ⌊a · s⌋ + 1 ≤ P + 1`: again at most one. A point drawn in no box never
    moves: the scale frame has `L = round_half_up(W / s)` pixels on an axis of `W`, so
    `(L − 1) · s ≤ W − s / 2` and `P ≤ W − 1` (for `s > 1`; `P = v` at 1). A brake's end is the end
    it starts from as sent, within one pixel of `v · s` (`(0, 1)` above it when moved forward,
    `(−1, −½]` when moved back, `½` at most when not moved), plus `round_half_up(|d| · s)` with the
    sign of `d`, within `½` of `|d| · s`: it lies strictly within `3/2` of `(v + d) · s`, and for
    `v + d` in the scale frame (`0 .. L − 1`) that is at most one pixel outside `0 .. W − 1`. A
    vertical brake's end never moves for a drag the kernel makes: its corner's device bound starts
    at `⌈a · s⌉ ≥ ⌈100 · s⌉ ≥ round_half_up(100 · s)`, so the end lies at or below the top.
  - *Nothing moves where nothing moved before.* Under a factor whose double is whole (`den` 1 or 2:
    1, 3/2, 2, 5/2, 3, …) no point drawn in a box leaves its device box: the fraction of every
    `a · s` is 0 or ½, so `⌊a · s + ½⌋ ≥ ⌈a · s⌉`, and `s = 1` or `s ≥ 3/2` makes
    `⌊(b − 1) · s + ½⌋ < ⌊b · s⌋` (DA-3 fix 1's proof); the frame's last column and row are
    included (1279 at 3/2 is 1919). A point drawn in no box never moves (above). A brake's end
    stays in the frame on a base whose sides are even (1280×720 among them): it lies within
    `[x3 · s − ½, x3 · s + 1]` for its end `x3` in the base, `x3 · s + 1` only when `x3 · s` is
    whole (`x3` even when `den` is 2), and `W ≥ (L − ½) · s` keeps that inside `0 .. W − 1`. So
    under those factors every input on such a base is sent exactly as before, byte for byte, and
    every refusal is as before. The one case that differs: under a declared rule at exactly 3/2 on a base
    with an odd side `L` and a display side of `(3 · L − 1) / 2`, a drag with a pause and a brake
    whose brake ends at the base's last pixel could round one past the frame and was refused for
    some drawn ends; its end now moves into the frame. No base in use has an odd side.
  - *A box with no whole device pixel* (Workflow #392 DA-2b-B fix round 1, the coordinator's
    ruling of 2026-12-03, which replaces DA-NEAREST's "Not moved into a box": such a box stayed
    `collapsed`, and a package's first one-pixel `rect` tap ended every run on 1334×750 so). At
    1334×750 a box one base pixel wide has a whole device pixel inward on only 56 of the 1280
    columns and 60 of the 720 rows; every other one takes the pixel holding its centre: the base box
    (22, 234, 1, 1) is the device pixel (23, 244) (22.5 · 667/640 = 23.45, 234.5 · 25/24 = 244.27),
    where its point (22, 234) is sent. No two neighbouring one-pixel boxes take the same pixel (their
    centres lie `s ≥ 1` apart), and each pixel lies within the pixels its box's exact range
    covers. At 5/4 a one-pixel box at 1 or 2 modulo 4 takes 5k + 1 or 5k + 3. Under a factor whose
    double is whole every box at least one pixel long keeps a pixel inward, so nothing changes
    there. A point outside its own box, the scale frame or the device frame is refused as above,
    never moved.
- **Found boxes** (Workflow #392 DA-2b-B). The kernel makes every input in base pixels. A click
  that follows what recognition found (a `target`, `target_center` or `offset` click on its guard's
  template match or located text, and a select's candidate whose click box a `repeated_anchor`
  layout places from its anchor's match) has that box in the scale frame on a translated frame.
  Before the input is drawn the box goes back to the one base box of its size the map moves onto
  it, whole with the zone of its centre (`DisplayMap::base_input_box`): along each axis each zone
  places the centres of its third at its own stretch of the scale space, and the stretches do not
  overlap while the anchor area holds the base, so at most one zone puts the box there. The
  click's own offset is then added in base pixels as before, and its tap drawn in the base box
  lands where the box was found. A `target_center` tap is the base point the map places, by its own
  zone, at the centre of the placed box (`DisplayMap::base_point`), so a centre half a pixel past a
  third line, whose box and point would go by different zones, still lands at the box's centre. A
  box or a point whose centre lies in the room between two zones' stretches (on 1560x720 by height,
  a centre between 426 2/3 and 566 2/3 of the scale space, or between 993 1/3 and 1133 1/3) has no
  base place: `display_map_unresolved` (`between_zones`) at stage `display_input_map`, before
  anything is drawn or recorded, and nothing is sent. A fixed slot's `click` and every declared
  click box are base boxes already. Under every map but a translation each box and point is itself.
  Workflow #522 S1 (the coordinator's ruling of 12-14, item 5): along an axis whose room is
  negative the stretches overlap (the middle's moved back by half the room, the end's by all of
  it), so a found box may have a base box of its size in two zones; the first of start, middle and
  end is taken, and either moves whole, with the zone of its centre, onto the box as found, so the
  input drawn in it lands where the box was found. On 2400×1080 by the factor 1735 (room −98 down)
  the box found at (600, 420, 20, 20) goes back to the middle's (549, 469, 20, 20), not the end's
  (y 518). Such an axis has no room between stretches. Fix round 1 (the coordinator's rulings of
  2026-12-03 and the review's item 2), along each axis on its own:
  1. A click's `offset` is added where the box was found, in the scale frame (an offset is a
     length, section 4), and only that box goes back to the base, for a `target`, a
     `target_center` and an `offset` click alike: the click lands at the position found plus the
     offset whatever zone either lies in (added to the base box, as before this round, an offset
     across a third line moved the click by one zone's room more, 140 on 1560x720, silently).
  2. A box with a base box of its own size goes back to it, as above, byte for byte. A box with
     none (its centre in the room) is cut from one end only, by as little as can be (from its end
     first, then from its start, the end's at a tie), to the longest part that has one, and that
     base box is the click's: the point drawn in it lands inside the box as found, and the effect
     intent records that base box. On 1334x750 by height (the scale frame 1281x720, room 1) a box
     found with its centre at 853.5, (849, y, 9, h), takes (849, y, 8, h); one at 854.0,
     (849, y, 10, h), takes (849, y, 9, h), its part from 850 moved by 1. Only a box no part of
     which has a base box, wholly in the room, is `between_zones`.
  3. A `target_center` tap is the base point placed at the centre of the (cut) box as placed; when
     no base point is placed there, the one placed at the point of the placed box nearest that
     centre, the earlier at a tie (`DisplayMap::base_point_in`): on 1334x750 the box found at
     (851, y, 7, h), centre 854, taps 853. Only a box no point of which is placed is
     `between_zones`.

  Workflow #522 S4a (0.12.170): given the anchor the found box moves with, the box goes back to the
  base box of its size the anchor's zones move onto it (`DisplayMap::base_input_box_anchored`), and
  a `target_center` tap to the base point those zones place at the centre of the placed box
  (`base_point_in_anchored`): one zone per axis, so nothing lies between stretches, nothing is cut
  and nothing is `between_zones`; under every map but a translation each is itself. On 2400×1080 by
  the factor 1734 with the anchors on the safe area (section 3) the box found at
  (450, 100, 20, 20), its centre 460 between the start's stretch (centres below 443 2/3) and the
  middle's (from 478 2/3), is `between_zones` without an anchor and goes back to (398, 100, 20, 20)
  under `top`, its tap to (408, 110). Given no anchor both answer as `base_input_box` and
  `base_point_in`, byte for byte.

  Workflow #522 S4c (`ledger` 17): a click that follows a recognition target that declares its
  anchor (`display_anchor`: a `target`, `target_center` or `offset` click and a `rect_move` on its
  match or located text, and in the Lab an element that presses the target's centre, its own
  `click` or an offset from it) takes that anchor on a translation. The box goes back to the base in
  the anchor's zones alone (`base_input_box_anchored`, never `between_zones`, never cut) and must lie
  wholly inside the scale frame where the anchor places it again, else `display_map_unresolved`
  (`outside_frame`) at `display_input_map`, naming the target (`target_id`, fix round 1), with
  nothing drawn, recorded or sent and no later step run. Each sampling
  region of the effect intent records the anchor (`display_anchor`), and the input leaves placed
  with it, so the point lands where the box was found and the task evidence pairs it. A
  `target_center` tap is the base box's centre, drawn as the one-pixel box there so that its region
  carries the anchor. The Lab places a target's own `click` in its projection with the anchor too,
  strictly; one that does not fit leaves its element alone not actionable (section 11). Every
  other click, and every click under the identity and a pure scale, as before, byte for byte.
- **An operation's own anchor** (Workflow #522 S4d, `package` 51; [resource-declarations.md](resource-declarations.md),
  "A box's display anchor"). Until this slice an operation's own boxes and points (a `rect`, a
  `point`, a long press's box or point, a drag's two ends, a vertical-brake drag's press and corner)
  moved with the zones of their own centres, and a target's `click` with the target's anchor. A
  click may now name the one anchor all of them move with (`display_anchor` in the click), and a
  recognition target the anchor of its `click` (`click_display_anchor`, beside it; without it the
  target's). On a translation each such base box must lie wholly inside the scale frame where the
  anchor places it, else `display_map_unresolved` (`outside_frame`) at `display_input_map`, naming
  the operation (`pack_operation_id`), with nothing drawn, recorded or sent and no later step run;
  every sampling region of the effect intent records the anchor (`display_anchor`, `ledger` 17's
  member) and the host sends each point in the anchor's zones, so the task evidence and the Lab's
  declared operation read the same anchor and pair it. The inputs that recorded no sampling region
  are drawn, only when their click names an anchor, as S4c draws an anchored `target_center` tap: a
  `point` and a long press without a box as the one-pixel box at their point, whose region carries
  the anchor; a seedless draw records no evidence and sends it by its own zone. A path drag takes
  none: its effect intent may carry no sampling region (`invalid_input_sampling_action`), so no
  record could carry its anchor, and admission refuses the member there. A click that follows a
  found box keeps S4c's rule and takes none of its own. On 2400×1080 by the factor 1734 with the
  anchors on the safe area (section 3) a `rect` click's point at x 1254 under `top` lands at the
  device column 2265, one at x 512 under `right` at 1039, one at x 100 under `left` at 203, and
  one at y 200 under `center` at the device row 262. Every click that names none, and every click
  under the identity, a pure scale and a display within a pixel of the base's shape, as before,
  byte for byte.
- **Kinds.** A tap and a long press map their point; a swipe its press and its end; a drag with a
  pause and a brake its press and end, and its brake's cross `round_half_up(|d| · s)` with its
  sign from its end as sent (DA-NEAREST: the brake's end is bound by the frame, "Points"); a path
  drag its own box (inward) and every point, each inside that box. Durations, holds,
  slopes and the number of points never change. Keys, text and the reset carry no coordinate.
  Every input keeps its kind but a vertical-brake drag under a scale ("The vertical brake").
- **Records.** The task's effect intent keeps what the package asked for, in base pixels: the
  input, its sampling regions (the base boxes) and the device frame's size (`frame_extent`). The
  input intent records what is sent, in device pixels: the input of its provenance and its
  execution plan. No record gains a member (but, from Workflow #522 S4c, `ledger` 17, a sampling
  region's `display_anchor`, "Found boxes"); a reader that needs the scale finds it in the run's
  `task.geometry_observed` record (`display_map`, section 8). The Lab's `run evidence` reads them
  so: a step's `action` (its `point` and its `rect`) is the effect intent's, in base pixels, and a
  recognised target's `box` is the recognition record's, in device-frame pixels (section 8,
  "Evidence"). DA-3b: a vertical-brake step under a scale has the bundle's
  `single_touch_drag_with_vertical_brake_v1` in its effect intent (base pixels, its two sampling
  regions) and the `single_touch_drag_with_pause_and_brake_v1` sent in its input intent (device
  pixels), whose intent, as every such drag's, records no execution plan (register §1.58); both
  are `input.swipe`. `run evidence` shows the bundle's kind; the Lab's recording, which presses no
  brake drag, the diagnosis and the landing history, which read no input's kind, are unchanged.
- **The task evidence.** `actingledger task-evidence` pairs an input intent with the effect intent
  of its step in one coordinate system: with the run's last `task.geometry_observed` record before
  the effect intent naming a map (its `display_map`: never under the plain identity), the effect
  intent's input is converted by the product's own functions (`DisplayMap::admit_input`,
  `device_input`, display coordinates, the effect intent's sampling regions as its boxes) on the
  map of that record's base and the effect intent's `frame_extent`, with the host's rounding, and
  compared with the input sent; an input the product would have refused pairs with nothing
  (`source_mismatch`). Without such a record, under the plain identity, the comparison is the
  effect intent's input itself, byte for byte, as before this slice. The effect intent records no
  base, so that record is looked up backwards from the effect intent in the whole snapshot the
  command reads, not only in the page it reports: read in pages or whole, a run pairs the same.
  DA-3b: the same conversion turns a scaled vertical-brake step's effect intent into the drag with
  a pause and a brake sent, so the step pairs; an input that is not that drag still pairs with
  nothing. DA-NEAREST: the same conversion moves a point into its device box as the host moved it
  ("Points"), so such a step pairs with the point sent and with nothing at the point's rounding.
  Workflow #392 DA-2b-B: a record of a declared rule (`declared`, the game's or the instance's)
  builds the map under that rule (`scale_by`, `scale_area`, `anchor_area`), with the insets the
  record's frame carried (`frame.producer.safe_insets`) when it measures on the safe area, so a
  translated run's inputs pair, each point moved with its box; a record without one builds the map
  as before. Workflow #522 S1 (`ledger` revision 14): a record by `factor` names no `scale_area` and
  builds the map with its `scale_num / scale_den` as the factor. Workflow #392 DA-2b-R: the conversion is `ledger-forensics`' public `input_as_sent`,
  what the product sent for an effect intent's input by its run's records (`AsAsked`,
  `Converted` with the input in the device's display coordinates, or `Refused`); the pairing
  compares the input sent with it, byte for byte as before, and an interface that draws where an
  input landed converts by the same function.
- **The Lab's declared operations.** Until DA-5ab a Lab declared operation sent an input only on
  a frame of its package's size and refused any other, `display_map_unresolved`
  (`input_scale_unsupported`). DA-5ab replaces that refusal: its input leaves under the frame's
  map as a run's does (section 11). A base coordinate never leaves for a scaled frame unchanged.
- **The crop offset and the turn undone.** `DisplayMap::device_input` also adds a cropped frame's
  offset for a backend that takes display coordinates (`InputCoordinates::Display`) and undoes a
  turned frame's quarter turn for one that takes frame coordinates
  (`InputCoordinates::DeliveredFrame`; a vertical brake cannot keep its direction across a turn
  there: `orientation_mismatch`). The host refuses those maps until DA-2b, so the function and its
  tests carry them, no run.
- **Not in this slice.** The model's `anchored` click, a drag's `delta` and the box references
  (package members of task schema `0.10`, DA-5); moving the brake bound of `InputAction` and the
  device layer (DA-3b sends a scaled vertical brake without it, above); a path
  drag generated again in its device box (the host maps the points the kernel generated in the
  base box); a landing history kept per device box (it is kept per base box, which under one map
  names one device box); a step that takes its next frame after `display_map_stale` within the
  run; a geometry change after the last frame was taken (the rotation verification slice); drawing
  the points in the device box itself (DA-NEAREST sends the pure scales whose double is not whole
  by moving a point that rounds outside its box, "Points"); a Lab declared operation on a scaled
  frame, and the Lab's own inputs (DA-5ab, section 11). Still not done after Workflow #392 DA-2b-B,
  each refused as before rather than done another way: the Lab's observations and presses on a
  translated frame (the Lab reads no declaration, so its frames never map to a translation); a
  cropped frame and a turned frame (`translation_unsupported`, `orientation_mismatch`); a box found
  in the room between two zones' stretches (`between_zones`, "Found boxes"). A scan's moves and a
  list reading's viewports on a translated frame, refused at `display_region_map` until then, leave
  from Workflow #392 DA-2b-S (0.12.124) as every input does (section 8, "Scans"). Still not done
  after DA-2b-S fix round 2: a scan with a drag it makes whose box lies wholly in zones the map
  moves, beyond the scan's position tolerance, otherwise than its tracking area is refused before
  any input (`translation_unsupported` at `display_input_map`, section 8, "Scans"); it waits for a
  package to be able to declare which anchor a drag follows, or for the drag's boxes to be
  recorded in the zone the tracking area lies in. `between_zones` names only a box or a point
  found ("Found boxes"). A run's records name the rule its map was built by but not whether it was
  the game's or the instance's. Fix round 1: on a display wider (or taller) than the base's ratio, of
  room `R` beyond the base, the room between two zones' stretches is two strips of centres, after
  the start's third `⌊R / 2⌋` wide and before the end's `R − ⌊R / 2⌋` wide: on 1560x720 by height two strips
  of 140 scale pixels each (centres 426 2/3 .. 566 2/3 and 993 1/3 .. 1133 1/3), on 1334x750 one of
  one pixel (centres 853 1/3 .. 854 1/3). A box found with a part outside them is clicked in that
  part ("Found boxes"); a box or a `target_center` box lying wholly in one cannot be clicked, and
  is refused `display_map_unresolved` (`between_zones`) at `display_input_map` with nothing sent,
  never clicked elsewhere.

## 11 The Lab on a display that maps to the base (DA-5ab)

Workflow #392 DA-5ab (0.12.67; register §1.436). The owner decided for screen adaptation one set of
packages at the base size and a converter (board #392, decision 203); what the decision left
unwritten follows the default, and the coordinator ruled under it: **on a display that maps to the
package's base, the Lab speaks the base coordinates to an agent.** On a display of the base's size
nothing changes, byte for byte. Workflow #392 DA-2b-C1 (the coordinator's ruling): on a display
whose map is a translation, the Lab's requests the Runtime serves speak the scale frame ("On a
translation", below).

- **The one implementation.** A frame the Lab observes is read back from its picture, so it
  carries no producer geometry: its map is the frame gate's map of section 8 built without it (the
  frame shows itself). The kernel's `lab_scene_on_base` brings such a frame to the base with the
  frame gate's own code (its map and its one resample, area average); `lab_display_map` gives the
  same map for an input. Neither is a copy: the frame gate itself is built on them. Workflow #392
  DA-2b-C1 (0.12.125): the Lab's requests the Runtime serves, `observe --capture` and a Lab
  operation (`do --capture` with an element, a coordinate selection or a declared operation), take
  the rule a run of their instance takes, settled for each request as a run's preparation settles
  it and read as it is then: the game root's own `display-layout.json`, else the instance's rule
  (`instance.<id>.display_layout.*`, section 2), else none. Settling it records nothing (no
  `standard_pack_registered`), and of the game root it reads only `display-layout.json` (fix round
  1): without the file the game declares none; a file that cannot be read or is not a declaration
  of the game refuses the request with the root's code (`standard_pack_root_unreadable`,
  `standard_pack_root_invalid`); the root's other files, broken or not, change nothing (a run still
  refuses a broken root), except under an instance's rule by `calibrated`, which reads the root's
  calibration and takes each frame's stored factor (section 15). `lab_scene_under` and
  `lab_display_map_under` are the two above with that rule, the frame gate's own code with it, a
  frame of the base's size included (without a rule they are the two themselves); a declared
  operation's frames take the kernel's frame gate
  under it as a run's, and its input leaves under the same rule. A frame read back from its picture
  records no insets; under a rule that measures on the safe area such a request takes them from
  the source a run's frames take theirs from (fix round 1; section 9.3): an instance that is not a
  handset and declares no device model takes 0, as a run's frames do; a handset that declares none
  takes none, as a run's frames do, and the request ends `display_map_unresolved`
  (`safe_area_unavailable`) at `display_map_build`. An instance that declares a model ended the
  same way until Workflow #522 S5, since its declaration gives insets by the display's size and
  rotation and a frame read back from its picture records neither. From 0.12.170 each frame the
  Runtime captures for such a request keeps the geometry its capture recorded, and takes the
  insets the model's declaration gives that frame's logical display at its rotation (Workflow
  #522 S5b: from a source that records no rotation, the one form of that display), by the
  function and the model in effect a run's frame takes them by (section 9.3), so a frame of the
  Lab and a frame of a run take the same insets: an observation's frame, an operation's before
  and after frames and each arrival sample, and each frame of a declared operation (the kernel's
  frame gate reads it with them and its input leaves under them). An observation's transaction
  (its earlier frames, and the frames of a candidate layout's series) is read with the insets of
  the observation's own frame. Where the declarations refuse the frame (section 9.4) the request
  ends with the run's refusal, `display_map_unresolved` with its `safe_area_*` word at
  `display_map_build`, the frame's size and its path or setting, before any input: an observation,
  and an element's or a coordinate operation's at the observation (`before_projection`,
  `after_projection`), a declared operation's at the frame (`before_frame`, `after_frame`). A frame
  whose producer recorded no geometry, or whose size is not its logical display's (a cropped or a
  turned frame, which a frame read back from its picture cannot show as its display), takes none
  and ends `safe_area_unavailable` as before. An instance whose game declares no layout and which
  declares no rule is answered as before, byte for byte, and so is every instance that declares no
  model or whose rule measures nothing on the safe area.
- **On a translation** (Workflow #392 DA-2b-C1). Where the rule maps the frame by a translation,
  the Lab speaks the scale frame, `Wc × Hc`; under the identity and a pure scale it speaks as the
  rest of this section says. Evaluation is on the scale frame, every region of the recognition
  pack placed as a run's (section 8). The projection's frame is the scale frame (the kernel hands
  `project_observation_on_scale_frame` the size of the map's scale frame; any other size than it
  and the base is still refused), and every rectangle and point of the projection is a scale-frame
  pixel: a template's match as it was found; a declared box (a non-template target's `click`, a
  navigation edge's, page operation's or control point's own box) moved whole with the zone of its
  centre, its size kept and its point with it, as an input box is placed (section 3). Workflow #522
  S4c: a target's `click` whose target declares its anchor (`display_anchor`) is moved whole with
  that anchor instead, placed strictly as an input box with one is; fix round 1: one that does not
  lie wholly inside the scale frame leaves that element alone not actionable (`blocked_reason`
  `invalid_frame_geometry`, no `input`), the page and every other element as they are, since a run
  never presses that box. No projection mixes the two spaces. Its RGB8 hash is the scale frame's.
  On 1560×720 by height the scale frame is the device frame (`s` = 1); on 1334×750 it is 1281×720,
  not 1280×720.
  `ContainedPageObservation::validate` takes such a frame (it is the device frame or of its shape),
  so no interface revision moves. An element's press: its rectangle and point go back to the base
  as a run brings back the box a click follows (section 10, "Found boxes": the base box placed
  there, `base_input_box`, its longest part with one when the whole has none, and the tap at the
  centre of the box it is placed at, `base_point_in`; a box wholly between two zones' stretches is
  `display_map_unresolved` (`between_zones`) at `display_input_map` with nothing sent), then leave
  through the run's exit under the same map, drawn in those base boxes. Workflow #522 S4c: an
  element whose entry names a recognition target that declares its anchor (read from the package's
  declaration of that target) goes back in that anchor's zones alone, never `between_zones`, its tap
  the base box's centre, and leaves placed with the anchor. Workflow #522 S4d: a declared box whose
  own click names its anchor (a navigation edge's, page operation's or control point's
  `display_anchor`), and a target's `click` that names its own (`click_display_anchor`), are placed
  with that anchor strictly; one that does not lie wholly inside the scale frame leaves its element
  alone not actionable (`blocked_reason` `invalid_frame_geometry`, no `input`), the page and every
  other element as they are; its press goes back and leaves in that anchor's zones. A declared
  operation's
  input is the kernel's, in the base, and leaves under the same map. The map a request reads under
  and the map its input leaves under come from the one rule. A coordinate selection (`--tap`,
  `--swipe`, a recorded click) is refused before anything is sent, `display_map_unresolved`
  (`translation_unsupported`) at `display_input_map`; its detail names the device commands (`tap`,
  `swipe`, `long-tap`), which press in device pixels. The records: an element's or a coordinate
  operation's prepared `action` and `geometry` are scale-frame pixels (resolved from the before
  projection, as the client's evidence check resolves them again); a declared operation's attempts
  keep their `action` and sampling in the base; the input intent records what was sent, in device
  pixels.
- **Every live observation.** The frames of these observations go through it, and are evaluated
  and projected on the base (on a translation, on its scale frame: "On a translation", above):
  `observe --capture` (its transaction and every further transaction of
  a candidate layout's series); a Lab operation's before observation, its after observation and
  each arrival sample (`do --capture` with an element, `--tap`, `--swipe`, a recorded click); a
  declared operation's frames (the kernel's frame gate, as before) and its after projection; and
  the client's `--capture` forms, which evaluate Runtime captures in the Lab (`do --capture
  --dry-run`, `ensure --capture` with its guard frames and its polls, `wait --capture --page` and
  `--stable`). A plain `capture`, `ac_frame` and a device command's frame (`tap`, `swipe`,
  `long-tap`, `key` and their `--record`) are the device's own frame and take device pixels. The
  owner's direction of 12-20 (0.12.183): but for `--record` on a display that is a pure scale of the
  recording's base, whose frames the recording stores reduced to the base and whose presses take
  the recording's coordinates (section 12, "The base size and a recording").
  Workflow #392 DA-2b-C1b (0.12.126; the coordinator's ruling): a client form reads its instance's
  own rule in effect from the Runtime's facts (`instance.<id>.display_layout.*` in
  `config.parameters.instance.<instance id>`, by the configuration's own reading, from the `Status` and
  `RuntimeFactSnapshot` it reads the template allowance from) and judges every frame set under it
  by the frame gate (`lab_display_map_under`, with no insets) before anything is decided. Under the
  identity and a pure scale it evaluates as before, byte for byte. Where the rule maps the frame by
  a translation the form is refused, `display_map_unresolved` (`translation_unsupported`) at
  `display_map_build` with the frame's and the base's sizes, nothing decided or sent; its text
  names `observe --capture` and `do --capture` with an element id, which the Runtime evaluates
  under the rule. A rule that measures on the safe area is refused the same way
  (`safe_area_unavailable`): the client reads no insets. A rule that does not read back refuses the
  form with the reading's code (`invalid_fact_snapshot_record`, `config_value_invalid`). Workflow
  #392 (0.12.139): of a Runtime that declares `runtime-client` 22 or later the form judges each
  frame set by the Runtime's own answer instead ("The rule in effect", below).
- **The projection's frame.** On a mapped display the projection's frame identity is the device
  frame's artifact hash at the size of the projection frame, the map's scale frame (the base under
  a pure scale; on a translation the scale frame, `Wc × Hc`), and the observation's `frame` (the
  capture's artifact, with the device's size) stays the device frame's reference. A verifier reads
  the device frame by that hash from the ledger and recomputes the RGB8 hash as that of the device
  frame resampled once to the projection frame's size (section 8's one resample, area average); it
  does not take the projection's size for the base, which it is only under a pure scale.
  `ContainedPageObservation::validate` (the
  client's check of the receipt and of a Lab operation record's projections) takes a projection
  frame that is the observation frame itself, or of its ratio, no larger and with no side of zero
  (fix round 1: a zero side was taken before; Workflow #479 F-3b: "of its ratio" is the adapter's
  own test, `CaptureExtent::has_shape_of`, exactly or within a pixel, section 13, `runtime-client`
  13): what a pure
  scale brings that frame to. It knows the
  two sizes and not the package, so it cannot know the package's base: any base of the frame's
  ratio no larger than the frame passes, and so did a scale whose presses the input side did not
  send before DA-NEAREST (5/4, whose observation stands); that the projection is the package's base is the
  verifier's, with the package. No record gains a member and no interface revision moves; the map
  is not recorded, since the frame's size and the base settle it.
- **Refusals.** A frame the map cannot take is refused with the code a run gives the same frame,
  `display_map_unresolved` at `display_map_build` with the frame's and the base's sizes: another
  ratio `layout_undeclared`, a frame smaller than the base `scale_below_base`, the other
  orientation `orientation_mismatch`. It is never `observation_projection_failed`.
- **Presses.** Every point, rectangle and swipe a Lab operation takes is in the base (on a
  translation, "On a translation" above): a
  coordinate selection (`--tap`, `--swipe`, a recorded click), an element's press (its
  projection's rectangle and point) and a declared operation's input (the kernel's, its draw's
  boxes). On a frame of the base's size the input leaves as it was taken, byte for byte; on any
  other it leaves through the run's own exit, `DisplayMap::send_input` (`admit_input`, the frame it
  was decided on, `device_input` to the logical display, each point inside the inward device box of
  its box): at 3/2 the base point (640, 360) is sent as (960, 540) and the base column 1279 as 1919.
  Until DA-NEAREST a pure scale whose double is not a whole number (5/4) refused the operation at
  its `input` stage, `display_map_unresolved` (`input_scale_unsupported`); from DA-NEAREST it
  sends there too (section 10, "Points"): at 5/4 (640, 360) is sent as (800, 450). A coordinate
  selection's box is the one-pixel rectangle at its point, so on such a display that box often has
  no whole device pixel inward: at 5/4 a coordinate of 1 or 2 modulo 4 (1, 2, 5, 6, …) on either
  axis, at 1334×750 nearly every coordinate. Until Workflow #392 DA-2b-B fix round 1 such a press
  was refused `collapsed` at `display_input_map` with nothing sent; from it (the coordinator's
  ruling of 2026-12-03) the press takes the run's own exit unchanged and is sent at the device
  pixel holding its box's centre (section 10, "Points"): at 5/4 the base point (1, 2) is sent as
  (1, 3) and (641, 362) as (801, 453). An element's or a declared operation's box keeps a pixel. The records keep the base input (but on a translation, above; the prepared
  record's `action` and `geometry`, an attempt's `action`); the input intent records what was sent,
  in device pixels, as a run's does. The client's `ensure --capture` sends its route's inputs the
  same way. A recorded click (`do --capture --record`) is planned in the recording's coordinates.
  The train of DA-5ab and DA-5cd (its rule R4; section 12, [lab-recording.md](lab-recording.md),
  "A recording's size"): nothing recorded is sent before the recording is known to take it.
  `do --capture --record` judges the recording as `record stop` judges it (`record_size_not_base`)
  and one frame it captures through the Runtime before its press as a frame that enters the
  recording (`record_display_not_base` for a recording without a frame, `record_frame_size_mismatch`
  when the display changed during the recording), before anything is pressed or written; `observe
  --capture --record` judges the recording before it captures and the Runtime's device frame after
  it observed the same way, before the frame file or the recording is written. So no device frame
  enters a recording beside an answer in the base, and no recorded press is sent on a display that
  is not the recording's size. (DA-5ab and its fix round 1 refused both against the package's base,
  `record_frame_size_mismatch`; the train replaced that check with the recording's own.) The device
  commands' `--record` (`capture`, `tap`, `swipe`, `long-tap`) and `session app --record` record the
  device's frames and pixels, as they speak them, under the same judgement. The owner's direction of
  12-20 (0.12.183; the coordinator's rulings of 12-20 on recording on a scaled display): on a
  display that is a pure scale of the recording's base every recorded frame is reduced to the base
  as it arrives, and `tap`, `swipe` and `long-tap --record` take the recording's coordinates, each
  point leaving through `DisplayMap::send_input` under the frame's map with no rule, the box of one
  pixel at the point as its box (section 12).
- **The answers.** `frame_coordinates` on a mapped display is `{space: "base", base_pixels:
  [width, height], reduced_from: [device width, device height], orientation, applies_to}`; on a
  display of the base's size it is `{device_pixels, orientation, applies_to}` as before. The frame
  files and the previews an operation hands out (`observe --with-frame`, `--preview`, the after
  attachment's `frame_path` and `preview`) are the frames brought to the base. No client form of
  `do` sends its tap itself: `do --capture` without `--dry-run` is always the Lab operation, and `do
  --capture --dry-run` sends nothing (fix round 1 described a client form's `device.action` and
  `device.base_action`; that form was never reached, and the train's fix round 1 removed it). The
  MCP front's `ac_lab_observe` and `ac_do` answer the command line's line, and the first-generation
  server's `ac_lab_observe` and `ac_lab_do` (actingctl, until Workflow #434 LAB-7 deleted it) said
  the same in their descriptions (fix round 1). The train: `FrameCoordinates` (the kernel's) builds both forms, for these answers and
  for the answers about a stored scene (section 12), which name the same base form when the scene
  was reduced. Workflow #392 DA-2b-C1b (0.12.126): on a translation the projection's frame is the
  scale frame, and `frame_coordinates` is a third form, `{space: "scale_frame",
  scale_frame_pixels: [Wc, Hc], base_pixels: [width, height], reduced_from: [device width, device
  height], orientation, applies_to: ["target", "operation"]}` (`FrameCoordinates::projected`):
  every rectangle and point of the projection is the scale frame's, `orientation` is the scale
  frame's, and `applies_to` names the `do` arguments that act on it, an element and a declared
  operation; a coordinate press is refused there ("On a translation"). The client tells it by the
  projection's frame against the package's base: under the identity and a pure scale they are one
  size; on a translation they are not (a frame read back from its picture has no insets and no
  crop, so its scale frame is the base exactly when its map is no translation). On 1334×750 by
  height it is `scale_frame_pixels` [1281, 720] and `reduced_from` [1334, 750]; on 1560×720 both
  are [1560, 720]. The frame files and previews handed out are the device frame resampled once to
  the scale frame (section 8's one resample, the frame whose RGB8 hash the projection's frame
  identity is), the device frame's own PNG where the two are one size. A declared operation's
  answer (`do --operation`), whose attempts keep the base, states the form of its after
  projection's frame when it has one and the base's form without one, as before (the
  coordinator's ruling). Under the identity and a pure scale every answer is as before, byte for
  byte. The MCP front's instructions say the scale frame's form and name the device commands for
  a press by coordinates (`ac_tap`, `ac_swipe`, `ac_long_tap`).
- **Not in this section.** The stored scenes, which take the same function since the train
  (section 12); the recording on such a display, refused until the owner's direction of 12-20 and
  made from it on a pure scale, its frames reduced (section 12); the run evidence's recognised
  boxes, which stay in device-frame pixels (section 10, "Records").
  Workflow #392 DA-2b-C1 left to the next slice the client's own evaluating forms (`do --capture
  --dry-run`, `ensure --capture`, `wait --capture`), the frame files, `frame_coordinates` and the
  MCP front's descriptions, which Workflow #392 DA-2b-C1b does (above). Still left: the stored
  scenes and the layout probe (section 14), which read no rule; the recording's refusals.
- **The rule in effect** (Workflow #392, 0.12.137, `runtime-client` 22; the coordinator's rulings
  of 12-05). The Runtime answers how its own frame gate judges a frame of a size on an instance for
  a package of a game, of the base the caller names or else of the one coordinate space of the
  game's packages the Runtime has admitted (`DisplayRuleView`,
  [runtime-interface.md](runtime-interface.md), "The rule a frame is judged under"): the rule settled as a Lab request's is and where it came from (the game root,
  the instance, none), and the map's kind or the gate's refusal itself (`unresolved`, the outcome
  the gate gives, as outcomes serialize: `display_map_unresolved` with its `display_problem`,
  `stage` and the frame's and the base's sizes; without a base the registry gives none or several
  of, `base_undeclared` or `base_not_unique` at `display_map_build` with the frame's size alone),
  by the gate's own function (`lab_display_map_under`) for a frame read back from its picture,
  with the insets a Lab
  request's frame of the instance takes (above), so that it answers as `observe --capture` judges
  such a frame. Every source of those insets is the configuration (section 9.3): an emulator that
  declares no device model takes 0 and a rule on the safe area maps there; a handset that declares
  none takes none, which the gate itself refuses (`safe_area_unavailable`). Only an instance that
  declares a model needs what a device gives: its declaration's forms are named by the display's
  rotation, which only a device's frame records. The coordinator's rulings of 12-05 (item 19): the
  request may state that rotation (`rotation`, as a run's capture geometry records it); stated, the
  Runtime takes the insets the declaration gives such a frame, as a run's frame takes them (section
  9), and answers as the gate judges that frame, or the declaration's refusal; unstated (or
  `not_provided_by_source`), a rule on the safe area there is answered `rotation_unknown`, which
  does not say a run would be refused. Workflow #522 S5b (0.12.170): unstated, on an emulator
  instance (one bound to no handset) the Runtime takes what a frame from a source that records no
  rotation takes (section 9.3), the model's one form whose `display` is the frame's size when its
  file has exactly one, and answers as the gate judges the frame under its insets; with two or
  more forms of that size, with none, where the declaration refuses the model, and on a handset
  (the coordinator's ruling: its display turns both ways), the answer is `rotation_unknown` as
  before. `observe --capture`, refused `safe_area_unavailable` there
  until Workflow #522 S5, takes from 0.12.170 the insets of the frame the Runtime captures for it,
  as a run's frame does ("The one implementation", above). Workflow #392 (0.12.139; the
  coordinator's rulings of 12-05, items 5 and 6, and of 12-06): the three client forms (`do
  --capture --dry-run`, `ensure --capture`, `wait --capture`) ask it of a Runtime whose manifest
  declares `runtime-client` 22 or
  later, for each frame set they capture, naming the instance, the game their package's control
  names, the frame's size and the package's base, and no rotation (the Runtime capture they read
  records none). They judge by the answer: under the identity and a pure scale they evaluate on the
  Lab's side as before; a translation is refused `display_map_unresolved`
  (`translation_unsupported`) at `display_map_build` with both sizes; a refusal is refused with the
  answer's outcome itself, its code and values unchanged (so an instance that declares a device
  model under a rule on the safe area is refused `rotation_unknown`; from Workflow #522 S5b, 0.12.170,
  on a handset, or on an emulator instance whose declaration has not exactly one form of the
  frame's size, and an emulator instance whose model has one such form is judged under that form's
  insets, as the Runtime's own requests take them on a source that records no rotation); nothing is
  decided or sent on
  a refused set. A game root's own layout thus decides for them as for the forms the Runtime
  evaluates. The manifest is the Runtime manifest of the installation actinglab runs from
  (`runtime\BUILD-MANIFEST.json` of its root, of the selected slot's program root when the root has
  a selection), read by the parse rules of [component-interfaces.md](component-interfaces.md), as
  the rescue module reads a running Runtime's ([install-cli.md](install-cli.md), "Without a
  restart"). Of a Runtime that declares less, from no installation, or where the place, the manifest
  or its declaration cannot be read (the developer line then says what), they send no such request
  and read the instance's three keys as before, byte for byte. Since 0.12.198 (`runtime-client` 45)
  a client that observed the frame names it (`frame_id`) in place of a rotation, and the Runtime
  judges it at the rotation that frame's capture recorded, which it holds for the latest observed
  frames of each instance ([runtime-interface.md](runtime-interface.md), "The rotation of an observed
  frame"): so the three forms, `observe --capture --record`, `do --capture --record` before its
  press, and `tap`, `swipe`, `long-tap` and `session app` with `--record` ask of a Runtime that
  declares it. `capture --record` names the same verified observation whose picture it records:
  the single capture, or the second of the pair only after `--require-fresh` found a change.
  It asks without the identity on revisions below 45. The next frame of `do --capture --record`
  and `record start` by default ask without it. With an explicit `--display-frame-id` the start
  requires revision 45 or later and asks once at the last observed size. The answer must be a
  pure scale and name the retained phone frame's rotation (`frame_header` or `picture_shape`).
  This changes no first-frame check ([lab-recording.md](lab-recording.md), "A phone frame for
  the start"). A package whose control names no game
  is refused `package_invalid` there. `recover --capture` reads no display layout rule and is
  unchanged.
- **A second comparison on a resampled frame** (Workflow #392 RM-1, 0.12.141; section 8). The Lab's
  scenes of a frame larger than its package's base come from the gate's one place
  (`lab_scene_on_base`, `lab_scene_under`), marked as a run's are, so `observe --capture`, `do
  --capture`, the client forms and the offline readings of a saved frame judge a template short of
  its bar by the same second comparison, when it is on, and find the same score and box as a run on
  the same frame. `observe --capture`, `do --capture` and the client forms (`do --capture
  --dry-run`, `ensure --capture`, `wait --capture`, `recover --capture`) take the Runtime's switch
  in effect, off unless its configuration turns it on (the client forms read it with the
  instance's allowance, [runtime-config.md](runtime-config.md), "A second comparison on a resampled
  frame", "Live"). The offline readings of a saved frame read no Runtime: since 0.12.199 (`layout
  probe` with a calibration root since 0.12.198, section 14, "A first-frame candidate") they
  compare once, as the Runtime ships, and a second time only with `--smoothed-retry` (MCP
  `smoothed_retry`), given to judge as a Runtime whose switch is on, or to check saved frames
  before it is turned on; their answers say which it was (`smoothed_retry`;
  [actinglab-capabilities.md](actinglab-capabilities.md) lists the commands). An answer's template
  evaluation found so carries `smoothed`.

## 12 The Lab's offline scenes and the recording's size (DA-5cd)

Workflow #392 DA-5cd (0.12.67; register §1.437), as the train of DA-5ab and DA-5cd leaves it
(register §1.436 and §1.437, "Train"). Two things the Lab did with a display that is not its
package's size, now said and refused where they cannot hold. The Lab's live observation and its
presses on such a display are section 11's.

- **An offline scene of another size than its package.** Every offline evaluation of a scene, a
  stored image, takes it in its package's `coordinate_space` (its base, the recognition pack's):
  `recognize`, `detect-page`, `current-page`, `is-visible`, offline `observe`, `do --dry-run`,
  `ensure --dry-run` and `wait` on saved scenes, `tap-target --dry-run` and `navigate --dry-run`. A
  scene of the base's size is evaluated as it is, and its answer is byte for byte the one before
  DA-5cd. Any other scene is judged, reduced and answered exactly as a frame of its size is by the
  Lab's live observation (section 11), by the same function, the kernel's `lab_scene_on_base` (the
  frame gate's map, built with no producer geometry and no game declaration, and its one
  resample, area average): a scene of the base's ratio (Workflow #479 F-3b: exactly or within a
  pixel, section 13), not smaller and in its orientation, is
  reduced once to the base and evaluated there, a 5/4 one too (whether a press could land exactly
  is no reason to refuse a read; a press at 5/4 was refused where presses are admitted until
  DA-NEAREST, which sends it, section 11). Every rectangle and point of the answer is the base's,
  and the answer names
  `frame_coordinates` in section 11's base form (`{space: "base", base_pixels, reduced_from,
  orientation, applies_to}`; a frame set: each frame reduced, the current frame's size named): an
  answer that stated no `frame_coordinates` before states them for a reduced scene only, and
  offline `observe` and `do`, which state them for every scene, state the base form for a reduced
  one; `observe --with-frame` writes the reduced frame. Any other scene is refused before anything
  is evaluated, `lab_scene_size_unsupported` (exit 2 on a `--via` line; actinglab's own line and
  `serve --stdio --front mcp` exit 1 for every refusal), its values the gate's word `display_problem`
  (`layout_undeclared` another ratio, `scale_below_base` a scene smaller than the package,
  `orientation_mismatch` the package's other orientation), the scene's size (`frame_width`,
  `frame_height`) and the package's (`base_width`, `base_height`). Two refusals of a size, one cause
  each: `lab_scene_size_unsupported` is a stored scene's, `display_map_unresolved` a live capture's
  (section 11), and neither answers for the other's cause; the client's `--capture` forms reduce a
  Runtime capture once, on section 11's path. Before DA-5cd such a scene was refused
  `validation_failed` with the sizes in its message.
- **The base size and a recording.** The base size is the `coordinate_space` every standard
  package declares today, 1280×720. Nothing a package, a game root or its `display-layout.json`
  declares names a base of its own, so it has one named home, the contract crate's
  `STANDARD_PACK_BASE_SIZE`. A recording is made at the base size ([lab-recording.md](lab-recording.md),
  "A recording's size"): `record start` reads the instance's display as the Runtime last observed
  it (its `display.frame_extent` fact, [instance-fact-store.md](instance-fact-store.md), "Display
  facts", one read from memory with no device step) and refuses a display of another size,
  `record_display_not_base`, before anything is written or paused. That is an early warning; the
  guard (fix round 1) is the recording's header: `record start` writes the base size in it
  (`base_size`), and the first frame that enters the recording is checked against it before it is
  stored, a frame of any other size refused `record_display_not_base` with nothing written. `record
  stop` refuses a recording whose frames are not the base size, `record_size_not_base` (fix round 1:
  a header that names a base size, frames of any other size; one that names none, made before,
  frames of a larger display of the base size's ratio, a pure scale the adapter maps onto it), and
  converts nothing. The train (its rule R4: nothing is sent before the recording is known to take
  it): every path that records asks that judgement before anything goes to the device, and judges
  the frame it took as a frame that enters the recording, whether or not it stores it: `tap`,
  `swipe` and `long-tap --record` and `session app --record` before they capture (also when the
  open step is marked, so that the frame before the press is not stored) and the frame before the
  press (the train's fix round 1: a frame that would be the recording's first is judged, before it
  is stored, as if the recording already had its size, so that a recording whose header names no
  base size takes no first frame `record stop` would refuse: `record_display_not_base`, nothing
  sent; and a recording the Lab re-creates writes the base size in its header); `do --capture
  --record` the frame it captures through the Runtime before its press (its size as the Runtime's
  observation answers it);
  `observe --capture --record` before it captures and the Runtime's frame after it observed (section
  11, "Presses"). Three codes, one cause each: `record_display_not_base`, this instance's display
  is not the base size and the recording has no frame yet (`record start`, by the display last
  observed, and the first frame); `record_size_not_base`, this recording is not at the base size
  (`record stop`, `record ready`'s item, a frame added to it, every recorded step before it sends
  anything); `record_frame_size_mismatch`, a frame of another size than the recording already has
  (the display changed during the recording). The owner's direction of 12-20 (0.12.183; the
  coordinator's rulings of 12-20 on recording on a scaled display; [lab-recording.md](lab-recording.md),
  "A recording's size", "On a display that is a pure scale of the base"): a display the Lab's map
  with no rule takes as a pure scale of the base (this section's offline set: 1920×1080, 1600×900,
  1334×750, …) is recorded on. Each device frame is reduced to the base as it arrives by
  `lab_scene_on_base` and encoded RGB8, the bytes `observe --with-frame` hands out, its entry's
  `scaled_from` the device's size; the recording's first such frame, and `record start` on such a
  display, need the recording's game (`record_game_missing`) and ask the Runtime the rule in effect
  (section 11, "The rule in effect"), a translation refused `display_map_unresolved`
  (`translation_unsupported`) and a question that cannot be answered refused with its own code; a
  change of display is judged by the device's size; and the presses of `tap`, `swipe` and
  `long-tap --record` take the recording's coordinates and leave through `DisplayMap::send_input`
  under the frame's map, the box of one pixel at each point (section 10, "Points").
  `record_display_not_base` is so a display that is neither the base size nor a pure scale of it.
  On a display of the base size nothing changes, byte for byte.
- **A rule given** (Workflow #522 S2; the coordinator's ruling of 12-14 on board #522). `recognize`,
  `detect-page`, `current-page` and `is-visible` take a display rule for their saved frames, the
  rule an instance writes by `factor` (section 2.3): `--factor-milli <n>` (MCP `factor_milli`,
  1000 to 8000, the range of `instance.<id>.display_layout.scale.factor_milli`), `--anchor-area
  screen|safe_area` (the screen without it) and, for the safe area, `--inset-left-px`,
  `--inset-top-px`, `--inset-right-px` and `--inset-bottom-px` (the frame's own pixels, 0 without
  them; a saved frame shows itself, so they are its display's insets). With it every frame of the
  set is brought by the kernel's frame gate under that rule (`lab_scene_under`: the map built with
  the rule and its one resample, the code a run of such an instance takes), whatever its size, and
  read on its scale frame, every region placed by the map as a run's (section 8, "Translations");
  `frame_coordinates` are the base form under a pure scale, the scale frame's form under a
  translation (section 11, "On a translation") and absent under the identity; the answer carries
  `display_rule {factor_milli, anchor_area, insets{left, top, right, bottom}}` after its other
  members. A frame the gate refuses under the rule is `lab_scene_size_unsupported` with the gate's
  word (a frame of the base's other orientation `orientation_mismatch`, insets that leave no width
  or height `collapsed`). Refused `validation_failed` before the package is loaded: a factor
  outside its range (`out_of_range`, with `range_min` and `range_max`), the anchor area or an inset
  without a factor and an inset above 0 with the anchors on the screen (`conflicting`). A package
  that declares no base is `package_invalid`. Without the options every reading and every answer is
  as before, byte for byte, and such a frame is still refused.
- **Still open.** The owner ordered recording on a scaled display in base coordinates (its frames
  reduced as they arrive, its presses mapped by section 10) for the pure scales (the owner's
  direction of 12-20, above); its other half, a display the rule in effect maps by a translation
  (zones moved apart, a safe area, a factor), stays refused until the owner's word, and so does
  converting a recording made on a scaled display before 0.12.183. A display the Runtime does not
  know (no contained task has run on the device, or nothing listens) no longer starts a recording
  of another size: the start goes on, and the first frame is refused unless it is the base size or
  a pure scale of it (fix round 1; 0.12.183).

## 13 A display within a pixel of the base's shape (F-3b)

Workflow #479 F-3b (0.12.75; register §1.487); the rule is the coordinator's ruling in the slice's
work order, not the owner's words. A package is written against its base (1280×720 for the games in
use). Without a declared rule a display of another size mapped to the base only when its shape was
exactly the base's, `W · Hb = H · Wb`. A 1334×750 display (960480 against 960000) and a 1366×768
one (983520 against 983040) failed that product by a third of a pixel and were `layout_undeclared`,
so the Lab, which never has a rule, could not read a frame of them, and every game would have had to
declare a rule for them. This is a fact about displays, not about a game.

- **The rule.** A display with **no declared rule** is of the base's shape
  (`CaptureExtent::has_shape_of`, in the contract crate, the one function the map and the client's
  check of a projection frame ask) when `W · Hb = H · Wb`, or when neither of its sides is the
  base's own length and its size, scaled to the base by its width, comes out at the base's height
  after rounding to whole pixels (`round_half_up(H · Wb / W) = Hb`), or, scaled by its height, at
  the base's width (`round_half_up(W · Hb / H) = Wb`). Such a display is the base's display scaled:
  a pure scale, each axis by its own factor, `sx = W / Wb` across and `sy = H / Hb` down, each
  reduced (`DisplayMap::scale`, `DisplayMap::height_scale`). Its scale space and scale frame are
  `round_half_up(W / sx) × round_half_up(H / sy)`, the base itself, its anchor area all of it, and
  its kind `scale`, with the members an exactly proportional display's map has; a factor below 1 is
  `scale_below_base`, as a smaller display of the exact shape is. Of exactly the base's shape the
  two factors are one fraction and the map is the one before this slice, member for member. No
  insets may be in use, as before.
- **The sizes it was reasoned on**, against 1280×720:

  | Display | `W·Hb`, `H·Wb` | Scaled by its width: rows | Scaled by its height: columns | Without a rule |
  |---|---|---|---|---|
  | 1334×750 | 960480, 960000 | 719.64, so 720 | 1280.64, so 1281 | a pure scale, 667/640 across, 25/24 down |
  | 1366×768 | 983520, 983040 | 719.65, so 720 | 1280.63, so 1281 | a pure scale, 683/640 across, 16/15 down |
  | 1335×750 | 961200, 960000 | 719.10, so 719 | 1281.60, so 1282 | `layout_undeclared`, as before |
  | 1280×719 | 921600, 920320 | 719 | 1281.78, so 1282 | `layout_undeclared`, as before |

  1335×750 is not such a display. On a landscape base the second test admits nothing the first
  does not (it asks `|W·Hb − H·Wb|` at most `H / 2`, the first at most `W / 2`), on a portrait base
  the reverse; either suffices.
- **Its limits** (fix round 1). The rule is for real displays, whose bases are hundreds of pixels
  on a side. Its tolerance is the rounding to a whole pixel of the base, half a base pixel whatever
  the base's size, so on a very small base it admits shapes far from the base's: against an 8×4
  base it admits 9×5 (36 against 40; scaled by its width, 5 · 8 / 9 = 4.44 rows, so 4). A display
  one of whose sides is the base's own length is not of the base's shape, whatever its other side;
  on a base about twice as wide as it is high or wider that guard refuses a size the rounding
  would admit (one pixel more across passes the test by the width when `Wb ≥ 2 · Hb − 1`; on a
  base as tall, one pixel more down the test by the height): against 2400×1080, 2401×1080 (scaled
  by its width, 1080 · 2400 / 2401 = 1079.55 rows, so 1080) is `layout_undeclared`. On 1280×720
  the guard decides nothing: no display with one side of the base's length meets either test. The
  code is as this section says for every base, these too.
- **How far a point can be off.** A base point goes to `(round_half_up(x · sx), round_half_up(y ·
  sy))`, the nearest device pixel of the point scaled by its own axis's factor (half a device
  pixel, as under every pure scale), and a device point goes back by the same two factors,
  `round_half_up(X / sx)` and `round_half_up(Y / sy)`; both factors exceed 1, so every base point
  sent so comes back to itself. That holds for a point drawn in no box: a point drawn in a box of
  one base pixel with no whole device pixel is sent at the pixel holding the box's centre (section
  10, "Points"), which may come back one base pixel past it. A press maps by the same two
  factors. A picture of the base drawn at one
  factor (a game that scales its base onto the display by its width, or by its height) lies at
  most `|W·Hb − H·Wb| / Hb` device pixels across and `|W·Hb − H·Wb| / Wb` down from the two-factor
  placement, at the base's far edges, beyond that rounding. For 1334×750 that is 480 / 720 = 0.667
  device pixel across (0.640 base pixel) and 480 / 1280 = 0.375 down (0.360 base pixel); for
  1366×768 0.667 across (0.625 base pixel) and 0.375 down (0.352 base pixel). The worst case over
  the two axes is across, 2/3 of a device pixel for both sizes: 0.640 base pixel on 1334×750, 0.625
  on 1366×768. Over every display the rule admits for 1280×720 it is at most `Wb / (2 · Hb)` =
  0.889 base pixel across and `Hb / (2 · Hb − 1)` = 720 / 1439 = 0.5003 base pixel down.
- **What a pure scale lets the rest do.** The run's frame gate and the Lab take such a frame as
  they take any pure scale (sections 8, 11 and 12): it is resampled once to the base's size (REC-5,
  area average, each axis by its own ratio) and recognised there, and its evidence boxes go back by
  the two factors, outward. The Lab's live observations and its stored scenes of such a size answer
  on the base, `frame_coordinates` in section 11's base form (`reduced_from` the device's size),
  where they were refused `display_map_unresolved` and `lab_scene_size_unsupported`
  (`layout_undeclared`). The client's check of an observation's projection frame takes the frame
  reduced to such a base. Until Workflow #392 DA-NEAREST the input side sent only under factors
  whose double is whole (section 10, `admit_input`, asked of both factors), so a press on such a
  display was refused at its input, `display_map_unresolved` (`input_scale_unsupported` at
  `display_input_map`), with nothing sent, as on a 5/4 display (it was `layout_undeclared` at
  `display_map_build`). From DA-NEAREST (0.12.111) it is sent: `device_input` converts it by the
  two factors (a length down, a brake, by `sy`), and a point that rounds outside the device box of
  its own box goes to the box's nearest pixel (section 10, "Points"): (1, 1) drawn in (1, 1, 2, 2),
  inward (2, 2, 1, 1), is sent at (2, 2), and the base's far corner (1279, 719) at (1333, 749).
- **The interface revision** (fix round 1; [component-interfaces.md](component-interfaces.md), the
  `runtime-client` row of revision 13). The client's check of a projection frame
  (`ContainedPageObservation::validate`, `reduced_to`) asks the same function, so it takes a frame
  reduced from such a display, which a client library of revision 12 or lower refuses: there the
  receipt of an `ObserveContainedPage` or a `RunContainedLabOperation` that carries one is
  `runtime_receipt_invalid`, and the library's connection latches. It shows only on a display of
  such a size. So this is `runtime-client` 13: the Runtime declares [12, 13], `min` where it was,
  and a console and a Lab pinned beside it are built from a build of revision 13 before such a
  display is observed. `ledger` does not move.
- **What is unchanged.** A declared rule decides first, as before: 1334×750 by width is the rule's
  pure scale with one factor, 667/640, on both axes; by height the rule's translation onto 1281
  columns, `translation_unsupported` (from DA-2b-A recognised there, its room of one column at the
  end, its input refused, section 8). An exactly proportional display maps as before, byte for
  byte. A display that meets neither test is `layout_undeclared`, a turned frame `orientation_mismatch`
  and a translation or a cropped frame `translation_unsupported`, as before. A run's
  `task.geometry_observed` names such a map's `display_map` as it names an exactly proportional
  display's (`kind` `scale`, `scale_num` and `scale_den` the width's factor, `scale_width` and
  `scale_height` the base, `scale_by` `width`, `declared` false); the height's factor is the frame's
  height over the base's. No record, receipt, status member or package gains a member or a value, no
  closed list gains a word and no code is added; the one interface revision that moves is
  `runtime-client`'s, to 13 (above). A recording is still
  made at the base size: until the owner's direction of 12-20 `record start`'s display check and
  the first frame's judgement refused such a display `record_display_not_base`; from 0.12.183 they
  take it as the pure scale it is, and its frames are reduced to the base as they arrive (section
  12), while `record stop` refuses frames of such a size in a recording `record_size_not_base`
  (section 12). Two paths that ask the map whether a size is the base scaled count these sizes too:
  a recording whose header names no base size (made before 0.12.67) holding frames of such a size is
  `record_size_not_base`, as one of 1920×1080 frames is; and an ending's frame of such a size is
  converted to its recording's size, as one of twice its size is
  ([lab-recording.md](lab-recording.md), "Endings").

## 14 The layout probe (DA-L0)

Workflow #392 DA-L0 (0.12.83; register §1.521); the rules are the coordinator's rulings in the
slice's work order, not the owner's words. On a frame wider than 16:9 an application does not
enlarge its 16:9 interface: some elements stay centred, some follow an edge or a corner, some
stretch, some move inward by a cutout's inset. Before anyone declares how an application lays out
such a frame, somebody has to measure, per application and per page, what each element does. The
Lab's offline operation `layout probe` (MCP `ac_layout_probe`; the operation table's row, slice
`392-DAL0`) measures it from one saved frame. It describes: it writes no declaration and decides
nothing, and the run path is as before (a run on a frame wider than the base's ratio is still
refused at its first frame, section 8; from DA-2b-A only without a game's declaration that maps it
as a translation, section 8, "Translations").

- **What it reads.** A saved frame (`scene`, a PNG) and a package (`package` or `zip`), read as the
  offline `recognize` reads them (section 12: the externally verified bundle, its recognition pack
  and its page set, and the scene file); `page` names one page of the package, and without it
  every page is answered; `tolerance_px` (default 4) is how far, in scale-frame pixels, a mark may
  lie from a place and still be at it. No capture, no input, no run, no Runtime; nothing is
  written.
- **The frame.** A frame the run path's frame gate takes as the base's (section 8: the base's
  size, or its shape within a pixel as `CaptureExtent::has_shape_of` says, the kernel's
  `lab_scene_on_base`) is that gate's reduced frame: the base itself, no room, its factor the
  frame's height over the base's (fix round 1: a frame a pixel off the base's shape, 257x144 or
  255x144 for a base of 128x72, has no room, as the run path, where it had a room of 1 or was
  refused). Any other frame of the base's orientation, at least the base's height and whose width
  over its height is not below the base's (`W · Hb ≥ Wb · H`) is taken. It is brought to the base's
  height by the map this crate builds under the rule "by height, on the screen" (section 2.3,
  `s = H / Hb`, reduced) and resampled once by the function the frame gate resamples a frame of the
  base's ratio with (REC-5, area average, section 8): the **scale frame**, `round_half_up(W / s)`
  by `Hb`, the base's width and the **room** `R`. Any other frame is refused before anything is
  searched,
  `lab_scene_size_unsupported` (section 12's refusal: exit 2 on a `--via` line; actinglab's own
  line and `serve --stdio --front mcp` exit 1 for every refusal), with one word of
  `display_problem`, in this order: the base's other orientation (for a landscape base, a frame
  whose height exceeds its width) `orientation_mismatch`; lower than the base (a factor below 1)
  `scale_below_base`; narrower than the base's ratio `ratio_below_base` (a word of DA-L0's, which
  no map gives). `layout_undeclared` is never the probe's.
- **The marks of a page.** Every mark the page's rules name is answered, each once with the first
  rule that names it, in this order: its `required`, the members of its `any_of` groups, its
  `optional`, its `forbidden`; each mark's `rule` says which (`required`, `any_of`, `optional`,
  `forbidden`). Nothing a page names is left out: a mark the probe does not search is listed in
  `not_probed` (below).
- **A mark.** Each template mark, each once over the chosen pages, is searched over the whole scale
  frame, its declared region aside: its template scored as recognition scores it, with the pack's
  metric, the mask recognition scores it with (the recognition pack's `scored_mask`), the factors it
  searches at (`searched_factors`), on the exact score maps (the search of a template declared over
  the whole frame). Its best place (a rectangle in scale-frame pixels), its score and its threshold
  (the recognition pack's `template_threshold`: the mark's own, else the pack's default) are
  answered; it is **found** when its score reaches its threshold. `matches` is how many places
  reach the threshold, overlapping places taken once (the score maps' `matches_at_least` and
  `suppress_overlaps` with an overlap of 0); above one the mark is `repeated`: its best place is
  answered and it takes no part in the reading. Its colour check, its luma floor and its declared
  uniqueness are no part of the measurement. A mark that is no template (a colour, a colour digest,
  a colour share, an OCR or NN target, a check, a value test) and a template this build cannot evaluate are listed
  in `not_probed` with their rule, their kind and their declared rectangle in the base (null where
  they declare none).
- **The base place** (fix round 1). A package keeps a template mark's search box and its image,
  not where the image was cut. A recording's default box is the crop grown by
  `LAB_RECORDING_DEFAULT_SEARCH_MARGIN` (`m`) on each side and clamped to the base
  (`default_search`), so a mark nearer an edge than `m` has a box cut off on that side, and the
  middle of the box is not the mark's place. The base place is taken on each axis by that rule read
  backwards, with the box's start `b`, its end `e`, the template's own length `t` (the image's size
  as the package holds it) and the base's length `F`: a box off the start edge (`b > 0`) puts the
  crop at `b + m`; a box at the start edge and off the end edge (`b = 0`, `e < F`) puts it at
  `e − m − t`; and either is taken (`default_growth`) only where the crop lies in the base and the
  recording's own `default_search` grows it back into exactly the box. Anything else is `unknown`
  on that axis: a box across the whole axis, a box of another size (a search area someone
  declared), a template declared over the whole frame (`full_frame`) or relative to another mark
  (`template_relative`), which declare no box. Each mark answers its declared box (`region`), its
  template's size (`template`) and its base place axis by axis (`base{x{at, by}, y{at, by}}`,
  `by` `default_growth` or `unknown`, `at` null where unknown). `dx` and `dy` are the best place's
  offset from the base place, each null on an axis where the base place is unknown. (Before fix
  round 1 the base place was the template centred in the box: a mark 10 pixels from the left edge,
  its box cut off at 0, came out 19 pixels left of its place and `other`.)
- **Classes.** The places are `start` (`dx` 0), `centre` (`⌊R / 2⌋`, as the middle of section 3)
  and `end` (`R`). A found mark whose `dy` lies within the tolerance of 0 (or is unknown) and whose
  `dx` lies within it of a place is at that place; any other found mark with a `dx` is `other`
  (the offsets say where); a mark not found is `missing` (its best score and its best place still
  answered). A found mark whose base place across is unknown has no class (`class` null): it is
  counted under `unknown` and takes no part in the reading. Without room the three places are one:
  a found mark within the tolerance of 0 both ways is `as_mapped`. **Too small:** where the room is
  above 0 and `⌊R / 2⌋ ≤ 2 · tolerance` (the windows of the start and of the centre overlap; those
  of the centre and of the end lie at least as far apart), `room_too_small` is true and no mark is
  classed or counted: every `class` is null and every count 0. With the default tolerance 4 a room
  of 17 is too small (`⌊17 / 2⌋ = 8 ≤ 8`) and a room of 18 is not (`9 > 8`); a tolerance of 5 makes
  18 too small (`9 ≤ 10`).
- **Per page and overall.** Each page answers its marks, its `not_probed` and a summary: how many
  marks it searched and how many were found, the counts by class (and `unknown`), the distinct `dx`
  of its found marks with their counts (an inset shows as a value beside 0 or beside `R`), and one
  line of reading. The reading reads the found marks that **take part**: a known base place
  across, not `repeated`, not `forbidden`. In this order: "the room is too small to tell"; no
  template mark the page looks for (forbidden marks aside), "no template mark to probe"; none of
  them found, "not this page"; found marks but none that takes part, "no found mark to read: its
  base place across is unknown or it is repeated"; without room, "as mapped: a frame of the base's
  ratio" when every mark that takes part is `as_mapped`, else "not where the base puts them: the
  offsets say where"; every one at the centre, "a centred base-ratio window"; otherwise, joined by
  "; ", "edges are followed" (marks at the start and at the end; "the start edge is followed" or
  "the end edge is followed" for one of them) and "an inset of about N" for each distinct inset (an
  `other` mark within the tolerance down or with an unknown `dy`, inward of an edge and nearer to
  it than to the centre, `N` its distance from that edge), or, where none of these holds, "neither
  a centred window nor a followed edge: the offsets say where". The reading describes the
  measurement; nothing reads it as a decision. `overall` is the summary of every template mark of
  the chosen pages, each once, as the first page that names it answers it (its rule there).
  The answer's first member, `pages_by_share`, orders the chosen pages by the share of their
  template marks found, the highest first, pages of one share in the package's order: the frame
  shows one page, and the caller reads the best.
- **A rule given** (Workflow #522 S2; the coordinator's ruling of 12-14 on board #522). With
  `factor_milli` (`--factor-milli`, 1000 to 8000), `anchor_area` (`screen`, the default, or
  `safe_area`) and the safe area's four insets (`inset_left_px`, `inset_top_px`, `inset_right_px`,
  `inset_bottom_px`, the frame's pixels, default 0), the rule an instance writes by `factor`
  (section 2.3), the frame is brought by the kernel's frame gate under that rule
  (`lab_scene_under`, the map and the one resample a run of such an instance takes), whatever its
  size, and measured on that scale frame. Each axis has its room, the anchor area's length less
  the base's, of either sign (`room` across, `room_down` down), and its places, the anchor area's
  start plus 0, `⌊R / 2⌋` (towards negative infinity) and `R` (`places`, `places_down`). A found
  mark whose `dy` (when known) lies within the tolerance of a place down is classed across as
  above, by the places across; one whose `dy` lies at no place down is `other`. Too small: either
  axis's room not 0 with its two nearest places at most twice the tolerance apart. Each mark also
  answers `across` and `down`, `{place, off_by}`: the place its offset lies nearest (`start`,
  `centre` or `end`, the earlier at a tie) and how far from it, signed (both null where that axis's
  base place is unknown). The answer names `rule {factor_milli, anchor_area, insets{left, top,
  right, bottom}}` after `base`; a frame the gate refuses under the rule is
  `lab_scene_size_unsupported` with the gate's word. The anchor area or an inset without a factor,
  sweep or calibration root, and an inset above 0 with the anchors on the screen, are `validation_failed`
  (`conflicting`) before anything is read.
- **The sweep** (Workflow #522 S2; the coordinator's ruling of 12-14 on board #522). With `sweep`
  the factor is not given but found. The range is `sweep_from_milli` to `sweep_to_milli`, by
  default the lower of the frame's width and height over the base's, rounded down, to the higher,
  rounded up, each held to 1000 to 8000. The coarse scan takes the range's start, then
  `sweep_coarse_milli` (default 10) at a time, and its end where no step lands on it; the fine
  scan takes, `sweep_fine_milli` (default 1, no longer than the coarse step) at a time, the
  factors within a coarse step either side of the coarse scan's best that it has not scored. Each
  candidate brings the frame by the frame gate under the rule of that factor (with the anchor area
  and the insets given) once, and searches each mark it judges by once as a mark is searched above:
  the same resample, the same comparison (the exact score maps with the pack's metric, mask and
  factors), the same threshold and the same allowance as a run's recognition, and never the second
  comparison on a resampled frame (section 8), which would widen the peak. The marks it judges by
  are `sweep_marks` (comma-separated template marks of the pack), else the template marks the page
  `page` requires; neither is `validation_failed`, as is a mark the pack does not hold as a
  template this build searches, before the frame is read. A candidate's score is the lowest of its
  marks' scores; it **qualifies** when each of them is found (its score reaches its threshold, under
  the allowance) and found exactly once (`matches` 1). **Early stop:** the coarse scan, smallest
  first, stops once its best score so far is at least 0.800 and two coarse steps in a row lie more
  than 0.050 below it; a step that does not lie so far below starts the count again, since
  neighbouring steps jitter. The constants are the kernel's (`CALIBRATION_HIGH_MILLI`,
  `CALIBRATION_DROP_MILLI`, `CALIBRATION_DROP_STEPS`; the Lab names them
  `LAYOUT_PROBE_SWEEP_HIGH_MILLI`, `LAYOUT_PROBE_SWEEP_DROP_MILLI`,
  `LAYOUT_PROBE_SWEEP_DROP_STEPS`). **The best** is the highest
  score; factors that bring the frame to the same scale frame score alike, so of a run of
  neighbouring candidates of that score the middle one (the lower of two middles). **The time
  limit** `sweep_limit_s` (1 to 600, default 60) holds for the whole sweep, read on the Lab's clock
  before each candidate but the first: past it no further candidate is scored and the sweep is not
  complete. The answer is the whole answer of a rule given at the best factor, with `sweep
  {from_milli, to_milli, coarse_step_milli, fine_step_milli, limit_s, marks, curve[{factor_milli,
  score, qualified}], best{factor_milli, score, qualified}, stopped_early, complete}` last: every
  candidate scored, by factor; whether the coarse scan stopped early; `complete` false where the
  time limit ended the sweep where it got. A best that does not qualify is answered as it is. With
  `factor_milli` it is `validation_failed` (`conflicting`), as is a sweep option without `sweep`.
  Workflow #522 C1 (since 0.12.183; the coordinator's rulings of 12-20 on the first-run
  calibration): the sweep and the scoring of a candidate are the execution kernel's
  (`display_calibration`), the code the Runtime's first-run calibration runs, which besides
  takes steps of 0.1, 0.01 and 0.001, a wider range swept only when the frame's range has no
  qualifying candidate, and a placement by where the marks lie; the probe gives it its range and
  its two steps and none of these, so its answer is as before. A candidate whose scale frame cannot
  hold a mark's template scores 0 and does not qualify, where it failed the sweep before.
- **What the answer holds.** Mark and page ids, rectangles, offsets, scores and thresholds,
  counts, the frame's size, the base's, the factor and the scale frame's size, the room, the
  tolerance, the places, the classes and the readings; no pixel, no text read from the frame and no
  crop of it, so that an answer about a frame that shows account data is safe to paste. Its
  members: `pages_by_share[{page, found, probed}]`, `frame{width, height}`, `base`, `factor{num,
  den}`, `scale_frame`, `room`, `tolerance_px`, `places{start, centre, end}`, `room_too_small`,
  `pages[{page, marks[{id, rule, region, template{width, height}, base{x{at, by}, y{at, by}},
  best, score, threshold, matches, repeated, dx, dy, class}], not_probed[{id, rule, kind,
  region}], summary}]` and `overall`; a summary is `{probed, found, counts{as_mapped, start,
  centre, end, other, missing, unknown}, dx_values[{dx, count}], reading}`. Workflow #522 S2:
  under a rule given (or swept) also `rule` after `base`, `room_down` after `room`,
  `places_down` after `places`, each mark's `across` and `down` after `class`, and with a sweep
  `sweep` last; without one none of them, so the answer is as before, byte for byte.
- **What is not changed.** The kernel's frame gate (section 8), the host's input and the adapter's
  admission (section 10) and every run: a run on a frame wider than the base's ratio is refused at
  its first frame exactly as before (DA-2b-A: without a declaration that maps it as a translation,
  section 8). The recognition pack scores as before: fix round 1 made its
  `scored_mask` and `searched_factors` public and wrote the order of a template's threshold once
  (`RecognitionPack::template_threshold`), which its own evaluations, the kernel's selection check
  and the probe call. No interface revision moves and no configuration key is added. Workflow #522
  S2 the same: the rule given and the sweep are the Lab's, offline; they write no record, no fact
  and no declaration, and no code is added (the refusals are `validation_failed` and
  `lab_scene_size_unsupported`, an unfinished sweep the answer's `complete`).

### A first-frame candidate (Workflow #522 C4)

`layout probe --scene <png> (--package <path> | --zip <file>) --calibration-root <game directory>`
(MCP `ac_layout_probe`, `calibration_root`) opts into a separate answer. The root's directory
name, `bundle.json`, `pages.json` and `display-calibration.json` must agree with the package's
game. The given package must be the listed `recognize_only` feature package for its server,
with the exact page set. The probe checks **all** declared page and mark references against that
package with the template variants given. It opens no other package. A missing file or wrong
package is `package_invalid`; the root readers' declaration and reference failures are
`standard_pack_root_invalid` with their problem and JSON pointer.

The template allowance, template variants, anchor area and four insets apply as above.
`sweep_limit_s` (1 to 600, default 60) bounds the whole measurement, including its page checks.
`page`, `tolerance_px`, `factor_milli`, `sweep` and the other sweep options conflict with
`calibration_root` (`validation_failed`). Without the root the original answers, including the
two-step sweep and its partial answer on expiry, are unchanged.

Since 0.12.198 the page check judges as a run's does. A template short of its bar on the resampled
frame is compared once, as the Runtime ships (`execution.smoothed_retry.enabled` is `false`; the
other offline readings since 0.12.199, section 11), and not a second time, both sides smoothed;
until then the probe did, and could recognise a page on a frame a run refused
`calibration_unverified`. Where the Runtime's key is `true`, give `--smoothed-retry` (MCP
`smoothed_retry`), which compares the second time; without the root it is `validation_failed`
(`conflicting`). The answer, and a refusal's `details`, say which it was: `smoothed_retry`. The OCR
provider is still the Lab's own, on the CPU, whatever the Runtime's `vision.execution_provider` is.

The kernel uses the run's first-frame plan: the frame range above, lowering its start to include
the safe area's ratios when anchored there; steps 100, 10 and 1 in thousandths, with the same
early stop, fallback to 1000–8000 and finest step following the marks' positions, and since
0.12.198 the factor the marks' places give (section 15), so that the candidate is the one a run
finds on that frame. It tries pages in declaration order. A placement must qualify and have a
worst position residual at most two scale-frame pixels. At its factor the full package page rules
must match the declared page and no other whole page on this same frame; overlays may coexist. An
unsuccessful measurement fails `display_map_unresolved` at `display_calibration` (`calibration_unmatched`,
`calibration_misplaced` or `calibration_unverified`); gate and recognition failures keep their
own code. Since 0.12.197 that refusal's `details.outcome.values` name what was measured, by the
keys and the rules of a run's failure (section 15, "What a failure measured"). Expiry is
`contained_task_deadline_exceeded`, never a partial candidate.

The first such page answers `status: first_frame_candidate`, `second_frame_required: true`,
`page`, `marks`, `frame`, `base`, `rule` as above (its `factor_milli` the candidate),
`from_milli` and `to_milli` (initial range), `steps_milli`, `widened` (this page used the
fallback), `limit_s`, `score` (lowest mark score), `misplaced_px` (worst residual) and
`tolerance_px`; since 0.12.198 also `refinements`, one outcome per factor the marks' places gave,
in the order the pages were tried, with the code and the values of a run's record of it (section
15), absent where they gave none, and `smoothed_retry`; a refusal has the same two members beside
`outcome` in its `details`. The probe reads one saved image. It does not contact the Runtime, take a
second frame, send input, select an instance rule or write a fact. Only a run verifies a second
frame.

### The boxes of a page (Workflow #522 C)

The coordinator's rulings of 12-20 on the layout boxes row (0.12.183). Whoever adds `display_anchor`
to a package needs to see, for one display and one rule, where every box of a page lands and
whether it fits. The Lab's offline operation `layout boxes` (MCP `ac_layout_boxes`, beside `layout
probe`, offered wherever it is) answers that. It reads a saved frame (`scene`: only its size and,
for the picture, its pixels) or only a frame's size (`frame_width_px` and `frame_height_px`, 1 to
8192 each), a package (`package` or `zip`), one `page` or every page, and the rule `layout probe`
takes (`factor_milli`, `anchor_area`, the four insets; without it, no rule). Each argument out of
its bounds, a frame and a size both or neither, and the anchor area or an inset without a factor
are refused `validation_failed` before any file is read; a page the package has not is refused as
`layout probe` refuses it, naming the package's pages; a package that does not read is
`package_invalid`, a frame that does not read the offline readers' refusal, and a size the frame
gate's map refuses `lab_scene_size_unsupported` with its word. It captures, presses, sends,
records and recognises nothing; no code is added and no interface revision moves.

- **The map** is the one the kernel's frame gate builds for a Lab frame of that size under the rule
  (`lab_display_map_under`), as a run of an instance of that rule maps its frame.
- **The boxes of a page**: each recognition target the page names (`required`, `any_of`,
  `optional`, `forbidden`), those its candidate layouts search or read (a layout's `anchor`, its
  slots' targets) and those a check or a value test among them reads, each once: a template's
  search region and its rectangular colour check, a colour probe, a colour digest, a colour share
  (`color_share`), an OCR target's
  text area or the region it locates its text in, an NN target's region, and the `click` of a
  colour, OCR, NN or click-only target; each candidate layout of the page, its slots' rectangles
  and clicks, its readable band and its shared read's region; each operation whose `from` names the
  page, the own boxes and points of its click (a box, a point, a long press, a drag's two ends, a
  vertical-brake drag's press and corner, a path drag's box); and the tracking area of each select
  step's or list reading's scan over a layout of the page. A region relative to a match or between
  two templates, `full_frame`, a click that follows a found box and a template's `click` are placed
  by no map and are not listed.
- **Where a box lands**: by the adapter's own placement, the one a run takes
  (`DisplayMap::place_region`, which `map_region` and `map_input_box` cut to the frame; no second
  implementation), with the anchor its package declares on a translation alone. Each box answers
  `page`, `owner {kind: target|operation|layout, id}`, `kind`, `member` (the owner's member it is),
  `base`, `anchor {by, word, rule}`, `scale_frame` (where it lands before the frame cuts it),
  `device` (its device box outward for a region, inward for an input box, the pixel of a point) and
  `status`: `inside` (wholly in the scale frame), `clipped` (a run reads or presses the part the
  frame keeps) or `outside` (a run takes nothing of it: nothing of it in the frame, or a box placed
  strictly with an anchor not wholly in it). On a translation, `anchor.by` is `declared` (the
  box's anchor), `layout` (the candidate layout's anchor) or `derived` (the rule the map placed
  it by: `centre_zone` with the anchor of its centre's zones, `own_zone` for a point drawn in no
  box, `corner_zones`, or `every_zone` for a search hint grown under a rule by `factor`). Both
  `declared` and `layout` give the declared `word` and a null `rule`. Under the identity or a pure
  scale, `anchor.by` is `inactive` with the declared word, if any: every box lies at its base
  place, `inside`.
- **A layout's anchor** (0.12.184; section 8). A layout's `display_anchor` places its slots'
  rectangles and clicks, readable band, rectangular shared read and each scan's tracking area.
  This includes scans owned by a select step or list reading. With the anchor, the shared read
  is a strict positional box; without it, a search hint as before. A repeated anchor's template
  keeps its own placement. Each status judges one box: an `outside` anchored slot rectangle,
  band or shared read prevents projection of the layout in a run, an `outside` anchored slot
  click prevents that tap, and an `outside` anchored tracking area prevents the scan.
- **The answer** holds `frame`, `base`, `rule` (with a rule only), `map {kind, factor,
  factor_down, scale_frame, anchor_area, room, room_down}`, `boxes`, `counts {inside, clipped,
  outside}` and `out` (with `out` only): ids, words and rectangles, no pixel, no text read from the
  frame and no recognition result.
- **The picture.** With `out` the frame (given only its size, a black frame of that size), every
  placed box's device rectangle outlined on a copy by the recording review's drawing: a box with a
  declared anchor in use (`declared` or `layout`) in green, every other one in blue, a box that
  does not fit in red, over the others. It is written to a temporary file beside `out` and renamed
  over it; nothing else is written, nothing enters the ledger or an export directory, and under
  `--dry-run` it is refused (`dry_run_unsupported`).

## 15 First-run calibration

Workflow #522 C3, since 0.12.184. Where the game has no `display-layout.json` and
the instance declares `calibrated`, the run resolves its factor after declaring the
safe area on its frame and before retaining geometry. This holds for every capture
of the run, including its layers. A new frame of the same shape keeps its factor.
A different shape reads its own [instance record](instance-fact-store.md#display-calibration-workflow-522-c3-since-012184).
A hit uses the recorded factor without measuring. The key includes the display geometry,
the anchor area and generation, and a SHA-256 over the algorithm version, declaration
bytes, page roles, feature package identity and measured content hash, and the instance's template
settings. The game declaration, or a rule that already gives a factor, takes precedence
as before.

On a miss the run tries `display-calibration.json` pages in order, on its own frame,
with its server's feature package, variants and allowance. It uses section 14's exact
scores, steps 100, 10 and 1 in thousandths. The first range spans the frame/base ratios
(also the lower bound of the inset area for safe-area anchors); only a miss widens it to
1000 through 8000. Every factor consumes the run's deadline. Each template must match
exactly once. The finest step follows placement: of the qualifying candidates take
the smallest worst position difference, then the highest worst score and the middle
of a tied run. The tolerance is two scale-frame pixels.

**The factor the marks' places give** (since 0.12.198). A template's score says less exactly
how large a page is drawn than where its marks lie, so where the sweep placed a candidate every
mark of which matched, within the tolerance or beyond it, the marks' places give the factor once
more:

- On the device a mark's middle lies at its anchor plus the factor times its base offset from that
  anchor: along each axis the start, the middle or the end of the anchor area, by the mark's
  declared anchor, else the one its position difference was taken from. The middle of the template
  is read, not its corner. Of every qualifying candidate of the finest step the least squares over
  all marks, on each axis whose base place is known, give one factor; their mean, to the nearest
  thousandth, is the marks'. No further search is made for it.
- **Far enough from the anchors.** None is given where one mark one scale-frame pixel off along one
  axis would move the factor by more than 0.005, half the sweep's middle step: where
  `factor × largest offset > 0.005 × the sum of the squares of all offsets`, in base pixels. So a
  mark alone needs an offset of 200 times the factor (400 at a factor of 2), two equally far half
  of it each, four a quarter; a mark at 500 and one at 100 are enough at 2, two at 190 are not.
  Marks that all lie close by their own anchors measure no factor.
- None is given either where it lies more than 0.1, the sweep's coarsest step, from the placed
  candidate, outside the factor's bounds, or is the placed candidate's own; nor on a display that
  is the base's or a pure scale of it.
- It is measured on the same frame, within the run's deadline. It is taken only where each mark is
  found, the farthest lies within the tolerance and no farther than under the placed candidate, and
  the page's rules hold under it as below. Otherwise the placed candidate is judged as if there had
  been none, also one beyond the tolerance. It is tried once.
- **A mark is found by its place there** (since 0.12.199; until then as under any candidate, exactly
  once and at its bar): the best of the places that overlap where the factor puts it, on the axes its
  base place is known on, scores no more than 0.05 below its bar (its threshold, less the instance's
  allowance; `CALIBRATION_REFINE_DIP_MILLI`), and how far that place lies off is its position
  difference. The score of a mark rises and falls from one factor to the next by how the scale
  frame's pixels happen to fall on it, and its place does not: so where the places have given the
  factor, a score a little short of a bar the mark reached under the placed candidate says nothing
  against it. 0.05 is more than that rise and fall comes to; a mark that falls farther short is not
  found. Another part of the frame that looks like the mark is not counted, nor taken for it,
  whatever it scores: the placed candidate found the mark once. The 0.05 is for the mark's own place
  alone: where that falls farther short and another place reaches the bar itself, the mark lies
  there, out of place (`calibration_misplaced`); one that only comes within 0.05 of the bar is
  nothing, and the mark is not found (`calibration_unmatched`). A base place known on one axis alone
  is a strip across the frame: exactly one place of it may score no more than 0.05 below the bar, or
  the mark is not found. A mark whose base place is known on no axis has no place to be found by: it
  must reach its bar, once, as under any candidate.

A candidate as far out of place as the placed one is taken: where the places tie, they decide and
not the score.

What became of it is one record of the run, a `runtime.lifecycle_observed` of the existing phase
`device_state_observed`, info by its code and no failure, with `page_id`, the placed candidate's
`factor_milli` and `misplaced_px`, and `refined_factor_milli`, `refined_misplaced_px` and since
0.12.199 `refined_score_milli`, the lowest score of a mark under it in thousandths, rounded down
(absent where its scale frame holds no template, so that nothing was measured):
`display_calibration_refined` where it was taken, `display_calibration_refinement_refused` where it
was not, whose `display_problem` says why (`calibration_unmatched`, with no `refined_misplaced_px`;
`calibration_misplaced`; `calibration_unverified`, with the target that kept the page from being
recognised, as in a failure below). A run records the same one once; one alike in all but
`unmet_target_score_milli` and `refined_score_milli`, which a moving picture changes from frame to
frame, is the same, and the record has the first frame's. Of such a record a page shows the ids and
the numbers in its `forensic` profile alone, every other one the code, `display_problem` and
`unmet_target_problem`; the line of it in the daemon's log has them all. The stored row keeps its
members, its `factor_milli` the factor taken. The algorithm version in the key is as it was: a row
an earlier version stored is used as it is, and an instance measures anew when its generation is
raised.

Under the candidate's ordinary `factor` rule, the feature package must recognise the
declared page and no other whole page (overlays may coexist), on this frame and on a
second frame of the same shape about 500 ms later. Both are run captures. Only the
verified second frame is returned to the kernel, after storing the result. Mapping,
geometry evidence and input use the existing factor path and ledger vocabulary.

Failure is `display_map_unresolved`, stage `display_calibration`, frame and base sizes,
with `calibration_undeclared` for missing declarations, features or unusable marks (since
0.12.186 a `display-calibration.json` that is no declaration, or whose references do not hold,
adds its `path` and the `json_pointer` where it breaks; until then these two stood alone);
`calibration_unmatched` for no qualifying factor; `calibration_misplaced` for a residual
beyond tolerance; `calibration_unverified` when verification does not hold. No factor
is stored or input sent on failure. Only the last three can count as a missed frame in
the arrival wait after launch or restart: that wait keeps its original window and
failure; since 0.12.205 a wait that ends on such a frame names that frame's refusal as its
failure's cause (`caused_by`). An exhausted run deadline, failed capture or failed publication
keeps its own error.

**A first frame that gives no factor** (Workflow #522, since 0.12.205). A run the policy dispatched
that ends on its first frame, before its main package started, with one of the last three, or with
a frame of the other orientation than the base's (`orientation_mismatch` at `display_map_build`),
met a screen nothing is known of, as a run on a page no package knows: it ends with
`contained_task_page_unknown`, the refusal whole as its cause. Where its entry check asked for that
frame, the check is recorded as one that matched no page, so the run failed at its entry and nothing
counts against its rule ([policy-suspension.md](policy-suspension.md), "A failure at the entry").
The ladder then recovers it: the return-home package's run measures on its own first frame, and
where that gives no factor either, the application is restarted and the startup package's wait
measures. Nothing is pressed before a factor is known, and the key of the stored row is as it was. A
ladder whose rungs all fail ends exhausted, each of their runs naming the refusal, and so does the
warning that tells a person of the instance (`caused_by`). A person's run ends with the refusal
itself, and so does a run the host starts itself, a rung's among them, so that the climb goes on to
its next rung at once. `calibration_undeclared` and every other refusal end a run as before: no
other frame remedies them.

**What a failure measured** (since 0.12.197). The last three also name, in the failure's values,
one declared page and its candidate:

- `page_id`: the declared page. Of several the reason holds for, the one that came nearest: the
  higher score where nothing was placed, else the smaller position difference, then the higher
  score; the earlier declared of two alike.
- `factor_milli` and `score_milli`: the candidate chosen and its lowest mark score, in thousandths,
  rounded down. `calibration_unmatched` chooses none and names the candidate of the highest score.
- `misplaced_px` and `target_id`: how far, in scale-frame pixels and never negative, the farthest
  mark lies from its place, and which mark that is, the earlier declared of two as far. Not on
  `calibration_unmatched`.
- `page_ids`, on `calibration_unverified` alone: every page recognised, overlays too; empty when
  none was, absent when the second frame had another shape and no page was judged.
- Since 0.12.198 `unmet_target_id`, `unmet_target_problem` and `unmet_target_score_milli`, on
  `calibration_unverified` alone, where the declared page was not recognised, on the first frame or
  on the second: the first target that kept it from being recognised (a `required` one that did not
  pass, else the first of an `any_of` group none of which passed, else a `forbidden` one that did;
  of a check, its first member that did not pass), why, and the score of its template or the
  confidence of its read in thousandths, rounded down. Without them another whole page was
  recognised beside the declared one, which `page_ids` tells.

`unmet_target_problem` is one of:

| Word | The target | `unmet_target_score_milli` |
|---|---|---|
| `template_below_threshold` | its template's best place scored below its bar | that score |
| `color_mismatch` | its colour, colour digest or colour share is another, or its template was found and the colour checked beside it is another | the template's, if any |
| `color_unplaced` | its template was found where the place its colour is checked at leaves the frame | the template's |
| `luma_below_floor` | its template was found in a window below its `luma_floor` | the template's |
| `match_not_unique` | it declares `unique` and was found twice | the best place's |
| `anchor_not_matched` | a template its text hangs on was not found (of a region between two, or was found twice), so nothing was read | that template's |
| `region_too_narrow` | the two templates its text lies between leave it too little width, so nothing was read | none |
| `text_not_read` | the read gave no text | the read's confidence, if told |
| `text_mismatch` | the read gave a text, none of the expected, whatever its confidence | the read's confidence, if told |
| `text_outside_cells` | an expected text was found outside every cell declared | the text's confidence |
| `label_missing` | the classifier gave none of its labels | none |
| `low_confidence` | an expected text or label was read below its least confidence | that confidence, if told |
| `value_unresolved` | a side of its value test could not be read as a value | none |
| `value_not_met` | the values of its value test do not compare as it asks | none |
| `forbidden_passed` | the page forbids it and it was found | its score or confidence, if any |

What was read is never among them: a text can be the account's own. A box that does not fit the
frame, a provider that fails or runs out of its time, and any other recognition that ends without an
answer are no unrecognised page: they keep their own code (`display_map_unresolved` with
`outside_frame`, `contained_task_vision_provider_failed`, `contained_task_recognition_failed`).

They are ids, words and numbers, never a pixel. The receipt and the run's `task.failed` record hold
them; a public projection and an answer in codes mode keep `display_problem`, `stage` and
`unmet_target_problem` alone, the words, as of any outcome. A miss that the arrival wait takes as a
missed frame names nothing, but the last one of a wait that ends on it (since 0.12.205). Since
0.12.198 the candidate named is still the one the sweep placed where the factor the marks' places
gave was refused; that factor is on its own record alone.

**The entries that only read** (the coordinator's rulings of 12-20 on the first-run
calibration, items 21, 22 and 26). A Lab request the Runtime serves (`observe --capture`, a
Lab operation, a realtime judgement), a recovery ladder's comparison of a frame with the
return-home package's entry pages, and `DisplayRuleView` never sweep and never store: they
look for the row of their frame's exact key by the run's own load and lookup, and where it
is there they map by its factor as by a rule that gives it (`by` `factor`), an input
included. Without one they answer `display_map_unresolved` (`calibration_missing`) at
`display_map_build` with the frame's size, and send nothing.

- **The key.** A Lab request and a comparison take the size, the rotation and the insets of
  the frame the Runtime captured for them, the insets as under a factor given (section 9.3),
  each frame its own; the server is their package's. `DisplayRuleView` takes the size it is
  asked, the rotation it states (since 0.12.198 or the one the frame it names recorded, section
  11) and the insets it answers a factor given by, and the server
  of the instance's configured identity, else of the last package admitted on it. A rotation
  not stated is an unknown one, which only a row measured on a source that records none has.
- **No key.** Where a frame's insets cannot be known, or the view has no base, the answer is
  the one a factor given gets there (`safe_area_unavailable`, the declaration's refusal,
  `rotation_unknown`, `base_undeclared`, `base_not_unique`).
- **More than a missing row.** Where the calibration is undeclared, `calibration_missing` is
  caused by that `calibration_undeclared` (a Lab request is then refused before it captures
  anything). A record that cannot be read whole holds no row: `calibration_missing` is caused
  by `display_calibration_record_unreadable`, warned once per request as a run warns, by the
  view, which records nothing, in the daemon's log alone. A game root that cannot be read
  refuses the entry with the root's code, as it refuses a run.
