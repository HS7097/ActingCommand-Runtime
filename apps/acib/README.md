# acib, the ActingCommand iOS Bridge

`acib` (in Chinese 「iOS 调试桥」) is the project's own bridge to iOS devices (board #479). It is a
program of its own: the Runtime will speak to it as a separate process, as it speaks to adb.
Nothing of the workspace depends on it.

## This version (ACIB-0, ACIB-1 in 0.12.73; ACIB-2, ACIB-3 in 0.12.74; ACIB-3b, ACIB-3c in 0.12.75; ACIB-3d in 0.12.76; ACIB-TOUCH in 0.12.111; ACIB-FRONT, ACIB-FRONT2 in 0.12.112; ACIB-WAYS in 0.12.125; ACIB-APPSVC in 0.12.127; ACIB-DEFAULT in 0.12.132)

Each run is one command; it prints **one JSON line** on standard output and ends with status 0
when the command was answered, or 1 when it was refused or failed. A refused or failed line
names a `problem` word of this program (the words are its own, not Runtime outcome codes) and,
where the library gave one, its error text in `error` (of `probe`'s ways, and of `running`,
`launch` and `stop` from the installation proxy's lookup on, only the error's kind, in
`error_kind`). The one file it writes is the picture `screenshot` takes, at the
path `--out` names; it removes that file again when the picture could not be written whole into
it. With `--out -` it writes no file: the picture's bytes follow the line on the standard output
(below).

**Two commands change what the phone runs and shows: `launch` and `stop`;** (ACIB-TOUCH) and
five more: `stream`, which starts the screen's media stream and stops it again, and `tap`,
`long-tap`, `swipe` and `drag`, which touch the screen ("Touching the screen", below); (ACIB-FRONT)
and `release`, which starts and stops the stream and lifts every contact; (ACIB-WAYS) `stream
--leave-on` leaves the stream on after `acib` ends, until `release` stops it. Every other command only
reads, `front` and `app-state-probe` among them ("Is it in front", below). (ACIB-3d, fix round 2) The library's calls that would restart, shut down or
otherwise change the phone, or install, remove or change an application, are named in "Calls this
program never makes", below. `launch` starts one application, (ACIB-DEFAULT) by default through
CoreDevice's application service, with `--via instruments` through the instruments server's process
control (whether it then comes to the front the library does not say: to be observed on the
phone); with `--relaunch` it first ends that application if it runs (what was not saved in it is
lost). It is undone by `acib stop` with the same bundle, or by the person on the phone (the home
gesture leaves it; the app switcher ends it); `acib` does not bring back what was in front
before. `stop` ends the application's own processes at once: (ACIB-DEFAULT) by default it asks the
application service to send each of them the signal `kill`; with `--via <kill>` it asks the
instruments server to kill them (its `killPid:`, sent in the form `--via` names, below; the
library does not name the signal); either way what was not saved in the application is lost. It
leaves the processes of its extensions (a widget, say)
to the system, as a person who swipes the application away does. It is undone by `acib launch`
with the same bundle, which starts the application anew, not in the state it was in. A `launch`
or `stop` whose deadline passes, or a `launch` or `stop` answered with any problem (below), may
already have changed the phone: `acib running` tells what runs. (ACIB-3d) On a phone with iOS
27.0.1 the library's own form of the kill ended nothing, sent as the library sends it and (fix
round 1) with its answer waited for, the way `primitive` (below). (ACIB-TOUCH) On 2026-12-01, on
the same phone, the way `archived` ended the application in each of three rounds and `primitive`
in none of six tries (below): `archived` was the default of `stop` from 0.12.111 to 0.12.131.
(ACIB-APPSVC) Each of the two takes `--via appservice` too: `launch` then asks CoreDevice's
application service to launch the application, and `stop` asks it to send each of the
application's own processes a signal (`--signal kill`, the default, or `term`), in place of the
instruments server's process control ("The application service's way", below). **(ACIB-DEFAULT)
Since 0.12.132 the application service is the default of both:** `launch` and `stop` without
`--via` ask what they ask with `--via appservice`, and `stop` without `--signal` sends `kill`;
`launch --via instruments` and `stop --via <kill>`, the defaults of before, are taken only when
named and ask what they asked before (why: "The application service's way", below).

usbmuxd is reached where the library finds it on this platform: on Windows the TCP port 27015
of 127.0.0.1, which the device service of Apple's own software serves. Pairing is not part of
this version: a device whose pairing record usbmuxd does not hold answers `not_paired` (to
`services`, `images`, `apps`, `screenshot`, `orientation`, `running`, `launch`, `stop` and
`probe`, and to the second half of `info`).

It never prints, logs or writes a device's serial number, UDID, name or address, nor anything of
a pairing record (the record is asked for, kept in memory for the command and never shown). A
library error whose text could carry such a value is shown by its kind alone; a remote service's
name or entitlement, or a member name of the image mounter's listing, that could carry one is
shown as `withheld`. Which applications a person has installed is
theirs: `apps` names only the ones whose bundle identifier holds the text asked for, and none
when they are more than its bound or more than half of the user's applications. What is on the
screen is theirs too: of a picture `screenshot` prints only its format, width and height as its
header gives them and its length; no pixel, no text in it or recognised in it is printed,
logged or kept anywhere but in the file `--out` names, or on the standard output after the line
when `--out -` asks for it there. A salt is never printed, logged or written, and neither is
the identifier a key was made from; a key is printed only when its salt's flag was given. The
phone's applications and processes are a person's too: `running`, `launch` and `stop` answer of
them (ACIB-3c: the installation proxy's record of the one bundle, the instruments server's list
of running processes) only the one bundle asked for (as the command line gave it), whether it is
installed and runs, the pids of its own processes and of its extensions', and of the list a count
(`located`) and a word (`application_located`). No other
application's name, bundle identifier, path or pid is printed, logged or kept: the record and the
list stay in memory for the command, the answer types have no member that could hold one, and an
error from the lookup on is shown by its kind alone, never by its text; of `probe`, an error of
the application service too (the library hands the phone's refusal as the text of its error
dictionary, which can name other applications), and (ACIB-APPSVC) of `launch` and `stop` given
`--via appservice`; of the application service's answer to a launch only the pid is shown, and of
its answer to a signal nothing (the executable's location and the audit token they hold are never
printed, logged or kept). (ACIB-TOUCH) The screen's media stream that
`stream` and the gestures start is never written to disk. By default its datagrams are counted
as they are taken off their sockets, their bytes dropped unread. Only `stream --usb-only` examines
a bounded sample in memory, decoded only with `--verify-decode` ("USB-only observations",
below). By default, of the display answers only
their shape is shown (kinds, counts, booleans, member names cut as a service's name is), of a HID
surface its number and usages and never its product's name, and of every error of these services
only its kind. (ACIB-FRONT) The application state notifications `app-state-probe` (and,
ACIB-FRONT2, `front`) listens to name an application, its executable, its pid and its state, of
every application on the phone: they stay in memory for the command, and of every application but
the one bundle asked for only counts are printed.

**No log subscriber, ever, without redaction.** `acib` installs no log subscriber and no
logger. The library itself traces, at warning level, the whole error dictionary a phone answers
a CoreDevice request with (idevice 0.1.68, `services/core_device/mod.rs`: "XPC response did not
have an output"), which can name other applications, their paths and their processes, and other
texts of the phone's answers beside it; and (ACIB-3c) its instruments client traces, at debug
level, every message it sends and reads (`services/dvt/remote_server.rs` 727 and 865), the
phone's list of running processes among them; (ACIB-FRONT) its reader of a notification traces, at
warning level, a member it does not know with its value (`services/dvt/notifications.rs` 118);
with no subscriber those events go nowhere. A
subscriber or a logger may be added only with a redaction that holds all of the above. A test
fails on any new dependency of `acib` (a tripwire against adding one unnoticed, not a proof that
none of its dependencies could install one), and a comment where `main` would install one says
why.

## Keys: naming a phone across connections

A device's session number (`device`) belongs to one connection: it changes when the phone is
plugged in again, so nothing can be bound to it. A **key** names the phone itself: `acib` makes
it of the identifier usbmuxd lists for the device (the library's `UsbmuxdDevice::udid`, which it
reads from usbmuxd's `SerialNumber` for a USB row and a network row alike) and a salt, as
`sha256(salt ‖ 0x00 ‖ "device_serial" ‖ 0x00 ‖ identifier)`, written `sha256:` and 64
lowercase hexadecimal digits. That is byte for byte the Runtime's own fingerprint of a handset's
serial (the ledger's `Sha256SecretFingerprinter`, the field `device_serial`); one test vector,
asserted in this program's tests and in the ledger's, holds the two together. Under the
installation's secret, a key is the fingerprint the Runtime records for the device. The same
phone under the same salt has the same key at every listing; under another salt it has another
key, and a key holds neither the identifier nor the salt, only their digest.

- **Salts come only from the environment.** A flag names an environment variable of this
  process, never the salt itself: `--key-salt-env <NAME>`, and for `devices` also
  `--binding-salt-env <NAME2>`. A salt is 16 to 1024 bytes of UTF-8, the bounds of the Lab's
  `--key-salt-env`. A variable that is unset, empty, not UTF-8 or outside those bounds answers
  `key_salt_unusable` (`binding_salt_unusable` for the second), before usbmuxd is asked. A
  variable name that is empty or holds `=` is `command_line_invalid`.
- **Two salts, one call.** The installer lists the phones under a salt of its own, and the Lab
  binds a phone under the installation's secret: `devices --key-salt-env <NAME>
  --binding-salt-env <NAME2>` gives each row both keys, `device_key` under the first salt and
  `binding_key` under the second, so a row chosen by its first key can be bound by its second.
- **A phone by its key.** Every command that takes `--device <n>` takes, in its place,
  `--device-key <key> --key-salt-env <NAME>`: the device usbmuxd lists whose key under that
  salt is `<key>`. Rows with one key are rows of one phone, listed with one identifier: of a
  phone listed both over USB and over the network its USB row is taken, whichever of the two
  usbmuxd lists first, and of a phone listed only over the network its network row. (That
  usbmuxd lists a phone's network row with the identifier of its USB row has not been checked
  on a device; where it does not, the two rows have two keys and each key finds its own row
  alone.) The two flags go together; `--device` beside `--device-key`, either of the two
  without the other, or a key not written as `sha256:` and 64 lowercase hexadecimal digits is
  `command_line_invalid`. No listed device with that key answers `device_key_unknown`. The
  line's `device` stays the session number of the connection the device was found on (it
  identifies nobody), and the line gains nothing else. USB-only observations instead require
  a unique matching USB row and withhold its number.

## The commands

Every command takes `--timeout-ms <ms>` (default 30000); a command not finished by then answers
`deadline_passed` (for `screenshot`, with the `stage` it was waiting in, below; for `running`,
`launch` and `stop`, with the `stage` it was waiting in and `stage_ms`, below; for
`orientation`, per reader; for `probe`, per way, below; ACIB-TOUCH: the touch commands keep a
reserve of it to end what they started, below). `<n>` is the device's usbmuxd session
number, as `acib devices` lists it; wherever `--device <n>` is written below, `--device-key
<key> --key-salt-env <NAME>` may stand in its place.

- `acib devices [--key-salt-env <NAME> [--binding-salt-env <NAME2>]]`: the devices usbmuxd
  lists now, each with its session number (`device`) and its connection (`usb`, `network`, or
  `unknown` for one usbmuxd names otherwise); with `--key-salt-env`, each with its `device_key`
  under that salt, and with `--binding-salt-env` too, its `binding_key` under the second salt
  (`--binding-salt-env` alone is `command_line_invalid`). Without the flags the line is as
  before.
- `acib info --device <n>`: without a session, `product_version`, `product_type`,
  `build_version` and `device_class`; then `paired`, whether usbmuxd holds a pairing record of
  this host for the device. When paired, a session is started with that record and
  `password_protected` and `developer_mode` are read, each `{"value": <bool>}` or
  `{"refused": "<the word the device refused it with>"}`. When not paired, the line keeps the
  first values and answers `not_paired` (status 1); a failure in the second half keeps them too.
- `acib services --device <n>`: in a session, the tunnel of iOS 17.4 and later (the lockdown
  service CoreDeviceProxy, with the library's own TCP stack inside this process: no network
  adapter is created and no administrator right is needed), the remote service discovery
  handshake, and its answer: the services sorted by name, each with its `name`, the `port` it is
  served on inside the tunnel and the `entitlement` the handshake names for it (which tells
  whether it needs the trusted tunnel), and their `count`. No service is opened. With
  `--service <name>` (one service's name, as the list names it: ASCII letters and digits, `.`,
  `-` and `_`) the line names that service alone, in `service`, with what else the handshake
  says of it (idevice 0.1.68, `services/rsd.rs`): `name`, `port`, `entitlement`,
  `uses_remote_xpc` (its properties' `UsesRemoteXPC`; `false` also when they do not say),
  `service_version` (its `ServiceVersion`) and `features` (its `Features`, in the handshake's
  order), each of the last two only when the handshake gives it; a name, an entitlement or a
  feature that could carry an identifier is `withheld`. A name the handshake does not list
  answers `service_not_listed` (status 1). For example `acib services --device 3 --service
  com.apple.coredevice.appservice` tells which features the application service names, among
  them whether it offers the streamed list of applications (`probe`, below).
- `acib images --device <n>`: in a session, the image mounter's read-only queries, each in
  `queries` with what it answered: the listing of what is mounted (`copy_devices`: `listed`,
  each entry with the names of its members, never a value), then the lookup of the image types
  `Personalized` and `Developer` (`lookup_image`: `found` or `not_found`; a signature is never
  shown). A query that failed answers `failed` with the library's `error_kind`. `not_found`
  means only that the answer held no image signature: the library's lookup looks for the
  signature alone, so a phone's answer that carries no signature for another reason (one that
  reports a failure otherwise than in an `Error` member, or one of a shape the library does not
  expect) reads `not_found` too; an answer with an `Error` member is a library error, `failed`.
  `mounted` is `true` when the listing holds an entry, or when the listing failed and a lookup
  found an image; `false` only when the listing answered an empty list, no lookup found an image
  and no query failed; and `"unknown"` for everything else: an empty listing beside a lookup
  that found an image is `"unknown"`, because the two answers disagree, and so is an empty
  listing beside a failed query. That an empty listing means nothing is mounted has not
  been checked on a device that has a personalized image mounted. Nothing is mounted and
  nothing uploaded.
- `acib apps --device <n> --contains <text> [--max-matching <m>]`: in a session, the
  installation proxy's list of the user's applications: how many bundle identifiers hold
  `<text>` (at least three characters, compared without regard to case) as `matching_count`, the
  count of all user applications as `user_applications`, and those identifiers, sorted, as
  `matching`. `<m>` (1 to 20, default 5; a larger bound is `command_line_invalid`) is the most
  identifiers named. The identifiers are named only when the matching ones are at most `<m>`
  and at most half of the user's applications (`2 * matching_count <= user_applications`);
  otherwise the line names none (no `matching`), keeps the two counts and answers
  `too_many_matching` (status 1). For example, with the default bound: 2 matching of 4 user
  applications are named; 3 of 4, 6 of 40, or the one user application of a device matching,
  are not. So neither the whole list nor most of it is ever printed, and nothing else of an
  application's record (no display name, path, version or signer).
- `acib screenshot --device <n> --out <file|-> [--via <way>]`: in a session, through the tunnel
  of `services` and the remote service discovery handshake, one picture of the screen as the
  device gives it, written byte for byte (not re-encoded) to `<file>`, or with `--out -` to the
  standard output after the line (below; a file named `-` is `./-`). `<file>` must not exist,
  and the directory it is to be made in (the current one for a bare file name) must: a path
  that names anything already is refused with `out_exists`, and one whose directory does not
  exist or is no directory with `out_unwritable`, both before the device is asked.
  The line names the way used as `via`, the picture's `format` (`png` or `jpeg`), `width` and
  `height` as the picture's own header gives them (read by a few lines of this program's own,
  with no image library), its length in `bytes`, `elapsed_ms` with `request` (the screenshot
  request alone) and `command` (the whole command), and `out`. A picture whose header ends too
  early or is of no format read here keeps its file and its length and answers
  `picture_header_truncated` or `picture_header_unknown` (status 1). A way the device refuses
  answers its word (`service_not_listed`, `service_unreachable`, `service_handshake_failed`,
  `channel_refused`, `screenshot_failed`, and those of the session and the tunnel) and writes
  no file. `out_unwritable` is the word of a file that could not be made at all: then nothing
  was written. A picture that could not be written whole into the file made (a full disk, say)
  answers `out_write_failed` with the system's error and `out_left`: the program removes the
  file it made (its own: it was made where nothing was), and `out_left` is `true` only when
  that removal failed too, a file then being left at `<file>` with a part of the picture or
  none of it. A screenshot whose deadline passes names in `stage` the step it was waiting in:
  `session` (usbmuxd's device list, the pairing record and the lockdown session that starts the
  tunnel's service), `tunnel` (the tunnel and the remote service discovery handshake),
  `service_handshake` (the connection to the way's remote service and its own handshake),
  `server_first_message` (the first message of the instruments server, which the `instruments`
  way reads before it asks for anything) and `picture_request` (the picture's request; for
  `instruments`, that of its screenshot channel and then of the picture). No deadline passes
  while the file is written. The ways, by `--via` (default `screen_capture`):
  - `screen_capture`: CoreDevice's screen capture service
    (`com.apple.coredevice.screencaptureservice`), asked for a PNG of the main display in one
    request.
  - `instruments`: the instruments server (`com.apple.instruments.dtservicehub`) and its
    screenshot channel; the picture is in the format the device gives.

  **`--out -`, the picture on the standard output.** Nothing is written to disk. The standard
  output holds the line the command prints for a file (with `"out": "-"`), one line feed
  (`0x0A`), then exactly `bytes` raw bytes of the picture as the service gave them, and nothing
  after them. Bytes follow exactly the line of a screenshot (a line that names `bytes`; one
  whose header could not be read too, with its `picture_header_*` word and status 1). A way the
  device refuses prints its problem line and no byte, and so does every other refusal. A reader
  reads one line, then `bytes` bytes. The standard output is written as bytes: Rust's standard
  library hands them to the system as they are (on Windows to `WriteFile` on the handle, with no
  C runtime text mode in between), so no line end is translated. A console refuses bytes that
  are not UTF-8, which fails the run (status 1): redirect the output to a file or a pipe of
  bytes (a shell that re-encodes a native program's output as text, as Windows PowerShell 5.1
  does, corrupts it). A picture whose bytes cannot be written whole (a closed pipe) ends with
  status 1. `elapsed_ms.command` is taken before the bytes are written; no deadline passes
  while they are.
- `acib orientation --device <n> [--via <reader>]` (by its key also `--usb-only`, "Over USB
  alone", below): the orientation of the interface as the
  phone reports it, read by the library's SpringBoard services client, whose one read
  (`getInterfaceOrientation`) is all that is sent: nothing sets, locks or turns an orientation.
  The device and its pairing record are found once (`not_paired` refuses the whole command);
  then each reader asked answers in `candidates`, in the order asked: `{"via": <reader>,
  "orientation": <word>}`, or `{"via": <reader>, "problem": <word>}` with the library's `error`
  where it gave one. The command is answered (status 0) only when every reader asked answered an
  orientation. A reader that has not answered when the deadline passes answers
  `deadline_passed`, and so does each reader after it, which is then not asked; the readers that
  answered before keep their answers (a deadline that passes before the first reader is asked
  answers `deadline_passed` for the whole command or for each reader). The orientation words,
  one for each value the library names (its `InterfaceOrientation`, the phone's numbers 0 to
  4): `unknown` (0, or a value the library does not name: "unknown or cannot be determined"),
  `portrait` (1, the normal vertical way), `portrait_upside_down` (2), `landscape_right` (3,
  the home button on the right, the notch to the left) and `landscape_left` (4, the home button
  on the left, the notch to the right). The readers, by `--via` (without it, both, in this
  order):
  - `springboard`: the lockdown service `com.apple.springboardservices`, started in a session
    with this host's pairing record, as `images` and `apps` start theirs; no tunnel.
  - `springboard_shim`: the same service's remote shim
    (`com.apple.springboardservices.shim.remote`), inside the tunnel of `services`, as the
    remote service discovery handshake lists it (`service_not_listed` when it does not); its
    check-in failing is `service_handshake_failed`.

  A reader the phone refuses answers its word (`service_refused`, `service_unreachable`,
  `service_not_listed`, `service_handshake_failed`, `orientation_failed` and those of the
  session and the tunnel). The library's other orientation service, CoreDevice's
  `com.apple.coredevice.devicecontrol`, only rotates the device (and answers the orientation
  after the turn), so it is not built; neither is WebDriverAgent's orientation, which would run
  another project's program on the phone.

### One application: `running`, `launch`, `stop`

These three take `--bundle <id>`: one bundle identifier, written in the characters Apple allows
in one (ASCII letters and digits, `-` and `.`; anything else is `command_line_invalid`). Bundle
identifiers are compared without regard to case, as Apple's documentation says they are. Each
line names `bundle` as the command line gave it.

**Which way they take, and why (ACIB-3c).** On a phone with iOS 27.0.1 (2026-11-19, read-only
requests only), CoreDevice's application service (`com.apple.coredevice.appservice`) was offered,
named fifteen features, took a connection and its handshake, and answered none of seven read-only
requests within 8 s each (the library's two forms of its list of applications, its list of
processes, the streamed list, a mere listen, and the two lists in the form of the screenshot's
request: `probe`, below), while in the same minutes the installation proxy answered `apps` and the
instruments server (`com.apple.instruments.dtservicehub`) answered `screenshot --via instruments`
at once. Why the application service answers nothing there was not found. So these three ask it
nothing: each looks the one bundle up in the installation proxy, and then asks the instruments
server, inside the tunnel of `services`:

- `running`: for its list of running processes (its device information channel), read-only;
- `launch`: to launch the application (its process control channel; ACIB-DEFAULT: since 0.12.132
  only with `--via instruments`);
- `stop`: for its list of running processes, to kill each of the application's own processes (its
  process control channel; ACIB-DEFAULT: since 0.12.132 only with `--via <kill>`), and (ACIB-3d)
  for the list again, on a connection of its own.

The application service is asked by `probe` alone (below), for other systems and later versions;
(ACIB-APPSVC) and by `launch` and `stop` when `--via appservice` names it, a way of its own to set
beside the instruments server's on a phone ("The application service's way", below);
(ACIB-DEFAULT) since 0.12.132 also when no `--via` is given, the application service being their
default.
What these three send, and how their answers are read, was derived from the library's own source
(idevice 0.1.68) and Apple's public documentation, and from nothing else.

**The lookup.** In a session with this host's pairing record, the installation proxy
(`com.apple.mobile.installation_proxy`, started as `apps` starts it) is asked for that one bundle,
of every application type: `Lookup` with `ApplicationType` `Any` (the library's default, "for all
applications") and `BundleIDs` the one bundle (idevice 0.1.68, `services/installation_proxy.rs`
62-112). Of its answer only each entry's bundle identifier and its record's `Path` are read (the
member the library's own reader of such a record names the "On-device path" of the application's
bundle: `services/dvt/xctest/mod.rs` 106 and 184); nothing else of a record is read. A bundle the
answer does not hold is not installed: `running` answers `installed` false and `running` false
(status 0); `stop` answers `installed` false and `was_running` false (status 0) and sends nothing;
`launch` answers `installed` false with `not_installed` (status 1) and sends nothing; and none of
the three builds the tunnel. So `installed` false, and the word `not_installed`, have one cause:
the installation proxy's lookup of the bundle, as the command line wrote it, does not hold it
(whether the phone finds a bundle written in another case than its own has not been seen). An
entry of the bundle whose record has no `Path`, or one read as no place, is
`bundle_path_unreadable` for `running` and `stop`; `launch` needs no path and goes on.

**The instruments server.** In the tunnel of `services`, a connection to the port the discovery
handshake names for the instruments server, and its first message read (the capabilities it
publishes, read before anything is asked of it, as a screenshot's `instruments` way reads it).
Then each request on a channel of its own, opened by the library's request
`_requestChannelWithCode:identifier:` with a channel number it counts and the channel's name
(`services/dvt/remote_server.rs` 425-458; an answer to it that holds anything, the library takes
as no channel):

- **The list of running processes** (`running`; `stop`'s looks), read-only: the channel
  `com.apple.instruments.server.services.deviceinfo` and on it the request `runningProcesses`,
  with no argument, its answer asked for and read on the channel. That is what the library's
  `DeviceInfoClient::running_processes` sends (`services/dvt/device_info.rs` 26-46); that client
  is under a feature of the library `acib` does not turn on, so `acib` sends the same through the
  library's public channel of the `dvt` feature it has (`Channel::call_method` and
  `read_message`, `services/dvt/remote_server.rs` 1298-1355): no feature and no crate is added.
  The answer is a list of entries; of each, `acib` reads its `pid` and its `realAppName`, as the
  location of its executable. The library's reader names these two beside `name`, `isApplication`
  and `startPageCount`, which are not read, and documents none of them: that `realAppName` is the
  path of the executable is read from no description. **What was seen** (an observation of one
  phone and one system version, not a rule): on a phone with iOS 27.0.1, on 2026-11-19, with the
  build of `aef1bd17`, `running` answered `running` true with one pid for each of three installed
  applications (asked twice for one of them, the same pid both times), so there `realAppName`
  held the path of the executable directly in the bundle's directory, and the rule below matched
  it. Another phone or system version may name its processes otherwise: that is why an entry at
  the bundle's directory itself, and a list that locates no process, are read as below. An
  answer that is no list, or one entry that is no dictionary or has no pid from 0 to 4294967295,
  is `answer_unreadable` for the whole list (a process whose pid cannot be read could be the
  bundle's); an entry without a `realAppName` text is of no application.
- **The launch** (`launch`): the channel `com.apple.instruments.server.services.processcontrol` and
  on it the library's `launch_app` (`services/dvt/process_control.rs` 120-218, below).
- **The kill** (`stop`): the same process control channel and on it `killPid:`, once per process
  of the application, in the form of the way `--via` names (ACIB-3d; `services/dvt/process_control.rs`
  275-296 is the library's own form, below); the looks after the kills on another connection to
  the instruments server, in the same tunnel.

**Which processes are of a bundle.** The installation proxy's record gives the bundle's path, a
directory; the instruments server's list gives each process its pid and its `realAppName`, and no
bundle identifier. A process is of the bundle when its executable lies inside the bundle's
directory, and the two kinds are told apart (Apple's "Placing content in a bundle": on iOS the
main executable is at the top of the bundle, app extensions in `PlugIns/`). **The application
itself** is a process whose executable lies directly in the directory, or (ACIB-3c, fix round 1)
whose location is the directory itself: only it counts for `running`, and only it is ended by
`stop`. (A list that names bundles in place of executables names the application by its
directory and its extensions deeper, by theirs; a list that names executables names no process
by the directory: neither is misread, and `application_located` says which way the application
was found: `directly_inside`, `at_directory`, or `both` when it has entries of each.) **A known
limit** (ACIB-3c, fix round 2; not an observation): an entry at the bundle's directory is read
rightly as the application itself only while a list keeps to one way of naming. Were a phone to
record an extension at its host's directory while the application itself does not run, `running`
would answer that the application runs (`application_located` `at_directory`) and `stop` would
send that extension a kill request; no phone has shown such a list (the one looked at names
executables). A process whose executable lies deeper (an app extension in `PlugIns/`, a helper
inside a nested bundle) is the bundle's but is not the application running: a widget the system
runs for it does not make the application run. Its pid is named apart, in `extension_pids`. A
process's `name` is never read, so a process of another application with the same name is not
the bundle's. Paths are
compared exactly, case included (iOS's file system is case-sensitive); a location given as a
`file://` URL is read as its percent-decoded path, `/private/var/…` as `/var/…`, and one that is
no absolute path is of no application. A process of another application whose path merely starts
like the bundle's directory (a longer name, a sibling directory) is not of it.

**What cannot be told is not "does not run" (ACIB-3c, fix round 1).** Each look counts the
entries of the whole list whose location is read as a path (`located`). A list with none (an
empty one, or one whose entries carry a bare name there, or no `realAppName`) gives nothing to
match a bundle against: `running` answers `process_paths_unreadable` (status 1) in place of
`running` false; `stop` answers the same word and sends no kill request when its first look
locates nothing, and gives no verdict when a look after its kills locates nothing. `located` is
a number and `application_located` a word: no name, path or pid of another process is in any
answer, error text or log line.

- **A failed match looks like an application that does not run: `installed` true, `running`
  false, `pids` and `extension_pids` empty (and `located` above 0); of an application open on
  the phone it means only that `acib` matched none of the list's entries to it, for a cause it
  does not tell apart, not that the application does not run.** Where no entry of the list has a
  location read as a path, nothing can be matched: `running` then answers
  `process_paths_unreadable` (status 1), never `running` false.

  `acib running --device <n> --bundle <id>`, read-only: whether the lookup holds the bundle
  (`installed`), whether the application itself runs (`running`), the pids of its own processes,
  ascending (`pids`), the pids of its extensions' processes, ascending (`extension_pids`, which
  do not make it run), how many entries of the list have a location read as a path (`located`)
  and, when the application runs, how its entries were located (`application_located`): for
  example `{"command":"running","device":3,"bundle":"com.example.app","installed":true,
  "running":true,"pids":[412],"extension_pids":[530],"located":180,
  "application_located":"directly_inside"}`. Only an extension alive answers `running` false,
  `pids` empty and its pid in `extension_pids`. A bundle the lookup does not hold answers
  `installed` false, `running` false and no pid, status 0 (above). Its words:
  `application_lookup_failed`, `service_handshake_failed` (the instruments server's first
  message) and `process_list_failed` (each with `error_kind`; a line stopped after the lookup
  keeps `installed`), `bundle_path_unreadable` and `process_paths_unreadable`. Nothing on the
  phone changes: the process control channel is not opened. That the record's path and the
  list's `realAppName` meet as described here was seen on one phone (iOS 27.0.1, 2026-11-19, the
  build of `aef1bd17`: above); on another phone or system version it is to be seen again.

  **Reading `running` on a phone**, each outcome and what it means:

  - `running` true with `pids`: a process of the application itself is listed, in front or in
    the background (which application is in front `acib` cannot tell); `application_located`
    says how its entry was found: `directly_inside` (an executable directly in the bundle's
    directory), `at_directory` (the directory itself) or `both`.
  - An installed application that is open answered `installed` true, `running` false, `pids`
    and `extension_pids` empty (`located` above 0): it was not matched, and why is not told
    apart (its entry's location lies outside the bundle's directory, its entry carries a bare
    name where others carry paths, or the list does not hold it); it is not "does not run".
  - `running` false with `extension_pids`: processes deeper in the bundle's directory are listed
    and none of the application itself: only an extension runs, or the application's own entry
    was not matched (as above).
  - `installed` false: the installation proxy's lookup of the bundle, as written, does not hold
    it (an identifier written wrong; whether one written in another case than the phone's is
    found has not been seen); `stage_ms` names only `usbmuxd` and `application_lookup`: no
    tunnel was built.
  - `process_paths_unreadable`: the list was read, but no entry of it has a location read as a
    path (an empty list, bare names, no `realAppName`): nothing could be matched, and whether
    the application runs is not told.
  - `process_list_failed` with `answer_unreadable`: the device information channel's request was
    answered with a payload, or the list is of another shape; the two are not told apart. With
    `connection_failed`: the connection failed, or the library could not read a message the
    phone sent. With `other`: another error of the library, for example a channel the phone
    cancelled before `acib` read it (`services/dvt/remote_server.rs` 938-960).
  - `deadline_passed` at `server_first_message`: the phone sent on the root channel no message
    the library hands on (none, or capabilities it could not decode); at `process_list`: the
    channel's request or the list was not answered in time.
  - `service_handshake_failed`: the connection to the instruments server failed before or while
    its first message was read.

  **Reading `both`** (ACIB-3c, fix round 2): the application's entries were located both at the
  bundle's directory and directly in it. Neither way of naming explains such a list (one that
  names bundles has no entry one level inside the directory, one that names executables none at
  the directory itself); the likeliest cause is an extension recorded at its host's directory.
  The application runs either way, so `running` answers `running` true, its `pids` those of the
  entries of both kinds, and the word shows the oddity: which entry is the application itself
  the list does not tell, and `stop` then sends nothing (`application_entry_ambiguous`, below).
- `acib launch --device <n> --bundle <id> [--relaunch] [--via appservice|instruments]` (`--via`
  ACIB-APPSVC; ACIB-DEFAULT: `appservice`, the default since 0.12.132, named or not, is in "The
  application service's way", below; `instruments`, the default up to 0.12.131 and taken since
  only when named, is what follows, its line naming no way): first the lookup, as `running` and `stop`
  ask it: a bundle it does not hold answers `installed` false, as they do, with `not_installed`
  (status 1), and no launch is sent. Then the instruments server's process control launches the
  application and the line answers `relaunch`, `installed` true and the pid it answered (`pid`).
  Without `--relaunch` an application that already runs is not ended first (`KillExisting`
  false): what the phone then does (bring it to the front, start a second one, refuse) the
  library does not say, and the line answers what the server answered; it is to be observed on
  the phone. With `--relaunch` it is ended and started anew. It changes what the phone runs and
  shows (above).

  **What `launch` sends.** The channel's request (above), then the library's `launch_app`
  (idevice 0.1.68, `services/dvt/process_control.rs` 156-218): the method
  `launchSuspendedProcessWithDevicePath:bundleIdentifier:environment:arguments:options:` (the
  library fixes it), its answer asked for, with these five arguments, each an archived value, and
  nothing else:
  - the device path: an empty text (the library fixes it);
  - the bundle identifier: the bundle, as `--bundle` gives it (`acib` chooses);
  - the environment: an empty dictionary (`acib` passes none);
  - the arguments: an empty list (`acib` passes none);
  - the options: `StartSuspendedKey` `false` (`acib` chooses: the application is not started
    suspended) and `KillExisting` `true` with `--relaunch`, else `false` (`acib` chooses).

  The answer the library reads is an integer, the pid. What the library's source does not show,
  and the first run on a phone observes: whether the application comes to the front; what
  `KillExisting` false does to an application that runs; whether the application stays once
  `acib` has exited and the connection is closed (the application still running some seconds
  after `launch` has answered and `acib` has ended); whether the server then sends anything of
  the application on the channel (`acib` reads nothing more from it, and nothing of the
  application's standard input, output or error is connected to `acib`: the request names
  none).

  **What a problem means.** `launch_failed` comes with `answer_unreadable` (the server answered
  with something other than a pid: the library tells a refusal of the launch from no other such
  answer), `connection_failed` or `other`. None of them says that nothing was started: the
  request may have reached the phone. After any `launch` problem, and after a `launch` whose
  deadline passed, `acib running` tells what is true.
- `acib stop --device <n> --bundle <id> --via <kill> [--wait-ms <ms>]`: the application's own
  processes the first look lists are each sent a kill request, one after the other, on the
  instruments server's process control channel: the method `killPid:`, in the form of the way
  `--via` names (`archived`, ACIB-TOUCH: the default from 0.12.111 to 0.12.131, `primitive` or
  `library`; ACIB-DEFAULT: since 0.12.132 each only when named; ACIB-3d, below,
  where each way's library calls are listed); the library does not name the signal the server
  sends. (ACIB-APPSVC) `acib stop --device <n> --bundle <id> [--via appservice] [--signal kill|term]
  [--wait-ms <ms>]` (ACIB-DEFAULT: the default since 0.12.132, `--via appservice` named or not)
  sends each of them, in place of a kill request, the application service's
  signal, and is described in "The application service's way", below; `--signal` is taken beside
  it alone. A way that asks for answers then waits for them, at most `--wait-ms`
  (1 to 120000, default 5000) in all, (fix round 1) each answer paired with its request by the
  number the library gave the request, never by its place among the answers (below).
  Its extensions' processes are sent nothing: `stop` ends the application, not its extensions,
  as a person who swipes the application away does, and names the extensions' pids it left,
  which is no failure. Then (ACIB-3d) another connection to the instruments server is made, in
  the same tunnel, and its first message read, and on it the list is read again at once, on a
  device information channel of its own, and again every 200 ms while it still lists a process
  the command signalled and the next look starts before the command's deadline (a look the
  deadline cuts leaves the one before it as the last); the connection the kills went out on is
  held, unused, until the command ends. The line answers `via`, the way (on every line of
  `stop`, a refusal's too), `installed`, whether the application
  ran at the first look (`was_running`), the pids a kill request was made for (`signalled`), the
  pids of the application the last look lists (`remaining`), whether any runs (`running`), the
  pids of its extensions the last look lists (`extension_pids`) and, of that look, `located` and,
  while the application is still listed, `application_located`, as `running` names them; (ACIB-3d)
  of a way that asks for answers, what each kill request was answered (`replies`: per pid,
  `reply` `without_payload`, `with_payload` or `not_in_time`, and of an answer that came its
  `message_type`, the first byte of its payload header; a payload is never read), and (fix round
  2) how many answers this program saw that were given to no kill request (`unpaired_replies`,
  only when there are any, below); and, of each
  stage after the first look, whether the command reached it (`reached`: `kill_requests`,
  `kill_replies` of a way that asks for answers, `look_connection`, `looks_after_kills`):
  `{"command":"stop","device":3,"bundle":"com.example.app","via":"primitive","installed":true,
  "was_running":true,"signalled":[412],"replies":[{"pid":412,"reply":"without_payload",
  "message_type":0}],"remaining":[],"running":false,"extension_pids":[530],"located":181,
  "reached":{"kill_requests":true,"kill_replies":true,"look_connection":true,
  "looks_after_kills":true}}`. An
  application that does not run (or that the lookup does not hold, above) is a success that says
  so: `was_running` false, nothing signalled, nothing remaining, its extensions' pids and the
  first look's `located` named (none when the lookup does not hold it: nothing was looked at).
  (ACIB-3c, fix round 1) A first look that locates no process answers `process_paths_unreadable`
  (status 1) and sends no kill request: what cannot be told is not "does not run". A look after
  the kills that locates none answers the same word, keeping `signalled`, with no verdict: a
  `signalled` that is not empty means kill requests were sent to those pids, and only whether
  the processes ended could not be seen. (Fix round 2) A first look that locates the
  application's entries both at the bundle's directory and directly in it (`both`, as `running`
  reads it, above) answers `application_entry_ambiguous` (status 1) and sends no kill request:
  the list does not tell which entry is the application itself, and `stop` ends only that. A
  look after the kills that meets `both` sends nothing more, as no look after the kills does: the
  kills went to the pids of a first look that told the application apart, and that look is read
  as any other, its `application_located` `both`. **The verdict comes from the looks, never from
  the requests**: when the last look inside the deadline still lists a process the command
  signalled, the line answers `still_running` (status 1); when it lists none of them, the
  application is stopped (status 0). A kill request that failed (the process control channel not
  opened, or the request not written) is a fact beside the verdict: its pid and the error's kind
  are in `signal_errors` (only when there are any), whether its process is gone (stopped) or
  still listed (`still_running`); (ACIB-3d) of a way that asks for answers, a request whose
  answer could not be waited for to its end is such a failed request too, and (fix round 1)
  names why in `reply_failure`, as far as the library's error tells it (below). A process of
  the application the last look lists that the command did not signal (one started after the
  first look) is named in `remaining` and `running`, and is not `still_running`. A look after the
  kills failing answers `process_list_failed` and keeps `signalled`; (ACIB-3d) the looks'
  connection not made answers `service_unreachable`, its first message not read
  `service_handshake_failed`, each with `error_kind`, keeping `signalled`, and none of the three
  says anything of whether the application runs (no `running`, no `remaining`: `reached` names
  the stage it stopped at). A deadline that passes before the first look after the kills has
  answered is `deadline_passed`, with the `stage` (`kill_requests`, `kill_replies`,
  `look_connection` or `looks_after_kills`). An application that caught the server's signal and
  stayed would be seen so, in the looks. It changes what the phone runs (above).

  **`stop` on a phone, and its ways (ACIB-3d).** What ran on a phone (observations of one phone,
  iOS 27.0.1, on 2026-11-19, the system's calculator alone; not a rule):

  - **13:28 to 13:29 JST, the build of ACIB-3c.** `launch` and `launch --relaunch` worked (the
    relaunch answered another pid: the server ended the running one and started it anew), while
    `stop`, twice, sent the library's `kill_app` for the one pid the first look listed and then
    answered `process_list_failed` with `connection_failed`, its `stage_ms` `kill_requests` 1 and
    `looks_after_kills` 1: the look made right after the kill, on the same connection, failed
    within about a millisecond; the application kept its pid and the screen did not change,
    while a `running` right after connected and answered as always.
  - **15:17 JST, the build of ACIB-3d (`087efba2`).** `stop --via primitive`, once, for the
    process the 13:28 round had left running: `signalled` named it; `signal_errors` held it with
    `error_kind` `connection_failed`; `reached` named `kill_requests`, `kill_replies`,
    `look_connection` and `looks_after_kills` all reached; `stage_ms` `kill_requests` 2,
    `kill_replies` 2, `look_connection` 398, `looks_after_kills` 29076; `remaining` the same
    process, `running` true, `still_running`, status 1; a `running` afterwards listed the same
    process. So the looks on a connection of their own work there, and the kill in the library's
    own form, its answer asked for, ends nothing: the wait for its answer failed within about two
    milliseconds, the library's reader of the connection having stopped (the reason the build of
    fix round 1 names `reader_stopped`, below). `library` was not sent again (the same bytes as at
    13:28), and `archived` was not sent. (Fix round 3) That build, as every build up to fix round
    2, read nothing more after the first failed read, and the library can hand a read that is
    already waiting the end of the connection before an answer it has just read (below): **so
    the run does not show that the phone sent no answer to the kill before the connection ended**,
    only that `acib` saw none.

  **What the library's source says of the run at 13:28**, and what it does not:

  - The look after the kill was the library's request for a new device information channel
    (`_requestChannelWithCode:identifier:` on the root channel, its answer waited for:
    `services/dvt/remote_server.rs` 425-458, 798-812) on the connection the first look and the
    kill had used (the first look's channel and the process control channel stay open: the
    library's channel closes nothing when it is dropped, 118-127, and the one thing that does,
    the client's own drop, 1265-1271, was not reached). It failed with the library's socket error,
    which it gives once its reader of the connection has stopped (`closed_error`, 1245-1250; the
    reader stops on any error of a message it reads: the connection ended or reset, or a message
    it cannot read, 853-896, `services/dvt/message.rs` 585-665), or when the write itself fails
    (its TCP stack's connection already gone: `jktcp` 0.1.8, `handle.rs` 92-130, 456-497,
    `adapter.rs` 330-345). A reader stopped before the request was written would have left it
    waiting until the deadline (`remote_server.rs` 729-739, 1241-1243): the connection ended while
    the request was under way, or before it, from the phone's side or from the library's reading
    of something the phone sent. Which of these, the library cannot tell (one error for all).
  - The library's `kill_app` waits for its request to be written and flushed alone
    (`process_control.rs` 286-296: `killPid:` with the pid as a 32-bit number, `expect_reply`
    false; `remote_server.rs` 784-795, 712-748, 1273-1279); the flush waits for the TCP stack to
    take the bytes, which it sends at once unless the phone's window is full (`jktcp`
    `handle.rs` 178-189, 456-497, `adapter.rs` 474-525). Nothing `acib` did after it dropped the
    connection before the failed look. Whether the phone's server read the request, refused its
    form or ended the connection on it, its source does not show.
  - `launch --relaunch`, which ended the application, differs in each of these: its request
    (`launchSuspendedProcessWithDevicePath:…`) waits for its answer, correlated by its number
    (`process_control.rs` 182-199, `remote_server.rs` 1346-1354, 798-812), all five of its
    arguments are archived values, and it was the only request on a fresh connection. The
    library's own device information client sends a pid as an archived number with its answer
    asked for (`execnameForPid:` and `isRunningPid:`, `services/dvt/device_info.rs` 95-122), where
    `killPid:` sends it as a 32-bit number and asks for none.
  - The library's repository (compared on 2026-11-19, for comparison only) has these three files
    of 0.1.68 (`process_control.rs`, `remote_server.rs`, `message.rs`) line for line on its main
    branch: no later commit changed the kill or the reading of the connection. What else the
    library's public interface offers to end a process is listed below (fix round 1).

  After the run at 13:28 the likeliest cause was the form of the request (the server failing the
  connection on a pid given as a 32-bit number, where it acts on an archived one); then that the
  request was not acted on before the connection ended (the library waits for no answer); then
  that the second device information channel on the same connection ended it. The run at 15:17
  leaves out the last two: `primitive` waited for its answer and asked nothing more on that
  connection, and the library's reader of that connection stopped all the same, within two
  milliseconds of the kill. Left: the form of the request; or (a cause the review of #1849
  added) a server that does not end a process its own connection did not start (`--relaunch`
  ends one by another mechanism). Either way the server ended the connection or sent a message
  the library could not read, and the library's error does not tell which (below); whether it
  answered the kill before that, the run at 15:17 does not tell (above). The ways, by `--via`:

  - `primitive` (fix round 1 to 0.12.110 the default; ACIB-TOUCH: sent only when `--via
    primitive` names it):
    `RemoteServerClient::make_channel` of `com.apple.instruments.server.services.processcontrol`
    (its answer waited for), then per pid `Channel::call_method` with `killPid:`, the argument the
    library's own, `AuxValue::U32` of the pid, its answer asked for, then `Channel::read_message`
    for the answers, at most `--wait-ms` in all, each paired with its request by its number
    (below). The same bytes as the library's `kill_app` but for the one flag that asks for an
    answer. On the phone at 15:17: nothing ended, and no answer was seen, the wait for it
    failing at once (above: whether one came is not known).
  - `archived` (ACIB-TOUCH: the default from 0.12.111 to 0.12.131; ACIB-DEFAULT: since sent only
    when `--via archived` names it): the same calls, the argument
    `AuxValue::archived_value` of the pid as a signed number (as `device_info.rs` 99-101 makes
    one). Not known: what this server's `killPid:` answers, which signal it sends. **Its worst
    reading** (the review of #1849): the library never sends `killPid:` in this form, and its
    source does not show how the server reads the archived object, so that the server reads it as
    another number cannot be excluded: a kill may reach another process. On the phone (iOS
    27.0.1, 2026-12-01, the system's settings application, three rounds of `launch`, `running`,
    `stop` as then by default, `running`, `stop --via primitive`, `running`, `stop --via
    archived`, `running`): `archived` ended the application each time (`remaining` empty, then
    `running` false); `primitive`, six times, `still_running`.
  - `library`: the library's `ProcessControlClient::new` and `kill_app`, unchanged (what ended
    nothing at 13:28); only the looks after it differ, on a connection of their own. Not sent
    again since: the same bytes as at 13:28.

  Every way then makes the looks' connection (`AdapterHandle::connect_to_service_port` to the
  instruments server's port, `RsdService::from_stream`, its first message read: `tcp/mod.rs`
  10-17, `services/dvt/mod.rs` 37-46) and looks on it as above. To read a run: `via` names the
  way; `reached` how far it went; `replies` (or a pid in `signal_errors`, with its
  `reply_failure`) what became of each request, and `unpaired_replies` how many answers it saw
  that were of none; `running`, `remaining` and the problem
  (`still_running` or none) whether the application was ended; `stage_ms` how long each step
  took.

  **A first run on a phone**, one way at a time, each round from its first step, on an
  application whose state nothing depends on (a system application, as the calculator was):

  1. `acib launch --device <n> --bundle <id> --via instruments` (ACIB-DEFAULT: named since
     0.12.132, so that the round launches as it did then): it answers the application's `pid`.
  2. `acib running --device <n> --bundle <id>`: `running` true, that pid in `pids`.
  3. `acib stop --device <n> --bundle <id> --via <way>`: read `via`, `reached`, `replies` or
     `signal_errors` (and their `reply_failure`), `remaining`, `running`, `problem` and
     `stage_ms`.
  4. `acib running --device <n> --bundle <id>`: whether the pid is gone (another pid is the
     application started anew, by the system or by a person: no stop).

  (ACIB-TOUCH) `archived` is the one way of the three that ended an application on the phone (the
  default of `stop` from 0.12.111 to 0.12.131; ACIB-DEFAULT: since, the application service's
  signal is); its worst reading (above) is not excluded by those runs; `primitive` and `library`
  add nothing to the runs before.

  **Pairing the answers (fix round 1).** The library numbers the messages it sends on a
  connection 1, 2, 3, … in their order (`services/dvt/remote_server.rs` 249, 791, 804; its
  reader's own replies to the phone take the number of what they answer, 1020-1032, 1281-1295;
  making the client sends nothing, `services/dvt/mod.rs` 43-45), and the server answers a request
  with the request's number (the library pairs every answer it waits for by it:
  `remote_server.rs` 1138-1161). Before the kills `stop` sends three requests on that connection
  (the first look's channel request and its `runningProcesses`, then the process control
  channel's request), so its kill requests are numbered 4, 5, … in the order sent, and an answer
  is given to the request whose number it carries (bytes 16 to 19 of its header,
  `services/dvt/message.rs` 531-545, 597) and to no other: an answer that is missing, late or out
  of order is never given to another pid, and one whose number is of no request still waited for
  is given to none and (fix round 2) counted, in `unpaired_replies` (only when there are any; no
  byte of such an answer is read or kept). A request whose answer did not come in time is
  `not_in_time`. (Fix round 3) `unpaired_replies` counts the answers this program saw before
  its reading ended (every request answered, the wait passed, a read failed, or after the
  connection's end the reading of what the library held done, below): one that came later, or
  that the library had not read whole when the connection ended, is not counted.

  **Reading the answers to their end (fix round 3).** The library's reader of the connection puts
  each message it reads in its channel's queue before it reads the next, and marks the connection
  closed only at the read that fails (`services/dvt/remote_server.rs` 861-885, 1062-1086). A read
  of the channel begun after a message was queued takes it: it looks at the queue first
  (836-839) and at the closed mark only then (842-844), and once the mark is set it answers at
  once, never waiting. But a read already waiting when an answer and the end come together
  returns whichever of the two its `tokio::select!` checks first (846-849), and that macro picks
  its first branch at random: the error may come first, the answer left in the queue. Up to fix
  round 2 `stop` ended its reading at the first failed read, so an answer that had reached this
  computer just before the end could be named `reader_stopped` (two tests did so on CI, and the
  run at 15:17 may have, above). Since fix round 3 a failed read whose error is the connection's
  end (`reader_stopped`, the one error the library gives only once its closed mark is set, a
  mark it never takes back) does not end the reading: each read after it takes the next answer
  the library still holds, at once, until a read fails again, and only then is a request still
  without its answer a failed one. **It reads on only after the connection's end.** After
  `channel_cancelled` (the library dropped the channel's queue with it, `remote_server.rs`
  1234-1239: nothing is left to take) or `other` (the connection's state is not known) the
  reading ends at that first failure, as before. These reads send nothing and wait for nothing:
  what `stop` sends, and when, is as before.

  **When the wait for an answer fails (fix round 1).** The reason is named in `reply_failure`,
  beside the failed request's pid and `error_kind`, from the library's error value alone (its
  variant and, of a socket error, its kind; never its text, never a byte of a message, nothing of
  the device or of another application), one of:

  - `reader_stopped`: the library's error once its reader of the connection has stopped, a socket
    error of the kind `BrokenPipe`, "remote server connection closed"
    (`services/dvt/remote_server.rs` 842-849, 1245-1250). The reader stops at the first error of a
    message it reads (853-896): the stream's end (the phone ended the connection), a reset or
    another failed read, or a message it cannot read (`services/dvt/message.rs` 585-665). It
    traces that error at warning level (878) and keeps nothing of it, and every wait after it
    answers the one fixed error. (Fix round 2) The same error comes, too, when the library fails
    to write its acknowledgement of a channel the phone asked to open (1020-1032): it then marks
    the connection closed (1029-1031), its reader still running. **The library gives a caller one
    undivided error for all of these**, and `acib` does not tell them apart. (Fix round 3) **What
    it says, and what not:** beside a request, `reader_stopped` says that the connection ended
    before this program saw an answer to it (every answer the library had read is taken first,
    above), **not that the phone sent none**: an answer still under way, cut by the end, or one
    the library could not read as a message (which itself stops the reader) is never seen.
  - `channel_cancelled`: the library's `UnknownChannel` (`remote_server.rs` 828-833): the channel
    is no longer the library's, which it makes so only when the phone cancels it
    (`_channelCanceled:`, 938-960, 1234-1239); (fix round 3) what the library held of the channel
    goes with it, so an answer read before the cancel and not yet taken is not seen either.
  - `other`: any other error of the library.

  A message whose stated lengths do not fit its bytes ends the library's reader by a panic
  (`message.rs` 623, 634, 640-643: the slices are not checked), which leaves its closed flag unset:
  the wait then runs to its end and answers `not_in_time`, and the panic's text (a place in the
  library's source) goes to the standard error. So `not_in_time` does not prove that nothing
  came. What the library's public interface would allow beyond this, none of it built:

  - **A lower call, a reader of `acib`'s own.** `Message::from_reader` is public
    (`message.rs` 585), and so are the parts of a request (`Message::new`, `MessageHeader::new`,
    `PayloadHeader::method_invocation`, `Aux::from_values`, `Message::serialize`: 674-687,
    495-514, 565-570, 330, 692-720): `acib` could hold the kill's connection itself in place of the
    library's client and read each message with it, getting the parsed message (its payload's
    bytes too, `raw_data`, 170-171, which `acib` would not read) or the reader's own error. That
    error divides more, not all: the stream's end and an argument list shorter than it says are one
    kind, `UnexpectedEof` (590 and 616; 230-252); a reset is the kind the TCP stack gives; a message
    it cannot read otherwise is `NotEnoughBytes`, `UnknownAuxValueType` or `NsKeyedArchiveError`
    (184, 211, 299, 308; 272; 653-654). It reads a whole message, every fragment by its length,
    before it decodes it (588-621), so such a loop could read on after a message it could not
    decode: a reader that survives an unreadable message. It would give each answer's number and
    message type as well. Cost here: `acib`'s own conversation on that connection, in place of the
    library's (the first message, the channel's request and its answer, the numbering, the
    answers to what the phone itself asks on the connection, which the library gives,
    `remote_server.rs` 961-1035, and the reader in a task of its own against its panics): some 150
    to 250 lines and their tests, no crate added.
  - **The bytes beneath the library.** The library takes any stream (`RemoteServerClient::new`,
    `remote_server.rs` 1253-1257; `RsdService::from_stream`, `services/dvt/mod.rs` 43-45), so
    the kill's connection could pass through a wrapper of `acib`'s own, as `probe`'s tap passes
    the application service's: it would see each read's result, the stream's end, a failed read
    and its kind, or bytes, and a reader stopped with neither under it would be a message the
    library could not read. Cost: some 40 lines and a test, no crate, no byte kept; but its words
    would come from the transport, not from the library's error value.
  - **The library's own trace** (878: the error's text and its debug form): only a log
    subscriber reads it, which `acib` installs none of (above) and which needs a crate the
    dependency list does not have.

  **What else the library offers to end or signal a process (fix round 1; none built).** Of
  idevice 0.1.68's public interface, beside the `killPid:` above:

  - The instruments server's process control (`services/dvt/process_control.rs`, the feature
    `dvt`, on): `kill_app` (286-296: `killPid:` with the pid as `AuxValue::U32`, no answer asked
    for: the way `library`); `launch_app` with `kill_existing` (156-218: the method
    `launchSuspendedProcessWithDevicePath:bundleIdentifier:environment:arguments:options:`, its
    options `KillExisting` true, 168-171): it ends a running application only to start it anew,
    a relaunch and no stop, so `stop` never sends it; `disable_memory_limit` (311-335:
    `requestDisableMemoryLimitsForPid:` with the pid as `AuxValue::U32`, its answer, a boolean,
    waited for), which ends nothing (it is the library's one other request of that channel on a
    pid, and asks for its answer with the pid in the form of `primitive`); `launch_with_options`
    (234-273) is the crate's own, not public. Any other method of that channel the library does
    not name: `Channel::call_method` sends whatever it is given (`remote_server.rs` 1334-1343).
  - CoreDevice's application service (`services/core_device/app_service.rs`, the feature
    `core_device`, on), which answered none of seven read-only requests on the phone (`probe`,
    below): `send_signal` (343-372: the feature `com.apple.coredevice.feature.sendsignaltoprocess`
    with the input `process` `{processIdentifier: <pid>}` and `signal` `<number>`, its answer read
    as the process, a time on the device and the signal: 78-84); `launch_application` with
    `kill_existing` (232-300: `terminateExisting` true, 255), a relaunch; `uninstall_app`
    (325-341: the feature `com.apple.coredevice.feature.uninstallapp`), which removes the
    application and is no stop, and which `acib` never calls (fix round 2: "Calls this program
    never makes", below). (ACIB-APPSVC) `send_signal` and `launch_application` are built since,
    as `stop --via appservice` and `launch --via appservice` ("The application service's way",
    below).
  - The debug server through its proxy (`services/debug_proxy.rs`, the service
    `com.apple.internal.dt.remote.debugproxy`, 14-24, the feature `debug_proxy`, off):
    `DebugProxyClient::send_command` (92-123) sends any packet of the GDB remote serial protocol;
    the library names no packet that ends a process, so what to send would come from that
    protocol's own documentation, not read here.
  - WebDriverAgent (`services/wda.rs`, the feature `wda`, off): `terminate_app` (626-641, its
    `terminateApp` with the bundle) and `delete_session` (696-704): they need WebDriverAgent
    running on the phone, another project's program.
  - The diagnostics relay (`services/diagnostics_relay.rs`, the feature `diagnostics_relay`,
    off): `restart`, `shutdown` and `sleep` (187, 207, 227), the whole phone, no one process,
    which `acib` never calls (fix round 2: below, with every other call of the library that
    restarts, shuts down or changes a phone, or installs or removes an application).

  Which next: the debug server, because it is the one way that goes through neither the
  instruments server's process control (whose `killPid:`, in the form that is known, ended
  nothing on that phone) nor the application service (which answers nothing there). It needs the
  feature `debug_proxy` turned on (a change of the dependency's entry), the protocol's
  documentation, and first a read-only look whether the phone lists the service and what
  entitlement the handshake names for it (`acib services --device <n> --service
  com.apple.internal.dt.remote.debugproxy`). `send_signal` costs the least (its feature is on),
  but its service has answered nothing on that phone. (ACIB-APPSVC) It is built now, beside the
  other ways, so that a phone shows which ends a process.

**Errors.** The steps before the lookup and between it and the instruments server (the device,
the pairing record, the lockdown sessions, the tunnel, the instruments server listed in the
handshake and its port) fail with their own words, as every command's. From the lookup on, an
error is shown by `error_kind` alone, one of: `answer_unreadable` (what the phone answered is not
in the shape read: the lookup's answer without its result; of the instruments server, an answer to
a channel's request that holds anything, an answer to the launch that holds no pid, or a list of
processes not of the shape above), `connection_failed` (the library reported the connection under
the exchange as failed; of the instruments server's connection that is also what it reports once
its reader of the connection has stopped, whatever stopped it: the phone ending the connection, a
read failing, or a message the phone sent that it could not read, which it tells none apart:
`services/dvt/remote_server.rs` 862-884, 1245-1250; of a kill request's answer, fix round 1,
`reply_failure` says what the library's error tells of it, above) and `other` (any other error of
the library).
`device_refused` and `xpc_failed` are kinds of the application service's requests, which only
`probe` asks (ACIB-APPSVC: and `launch` and `stop` given `--via appservice`, ACIB-DEFAULT: or no
`--via`, below). A locked
phone has no word of its own: the library maps no refusal to one, and none is guessed here; what
a locked phone answers is to be observed on the phone.

**Where a command waits (ACIB-3b; ACIB-3c: the lookup and the instruments server).** Each of the
three goes through stages, in the order its code takes the steps, and a line names them by these
words:

- `usbmuxd`: usbmuxd's device list and the pairing record usbmuxd holds for the device.
- `application_lookup`: a lockdown session with that record, the installation proxy started in
  it, and its lookup of the one bundle.
- `proxy_tunnel`: the lockdown session that starts the tunnel's service, CoreDeviceProxy, then
  CoreDeviceProxy's own exchange on that connection (the tunnel's parameters), the TCP stack
  inside this process over it, and the connection inside the tunnel to the remote service
  discovery port.
- `discovery_handshake`: the remote service discovery handshake, which answers the services and
  their ports.
- `service_connection`: the connection inside the tunnel to the port the handshake names for the
  instruments server, `com.apple.instruments.dtservicehub`.
- `server_first_message`: the instruments server's first message (the same step, and the same
  word, as a screenshot's `instruments` way).
- `process_list`: the device information channel's request and the list of running processes
  (for `stop`, the first look, before any kill).
- `launch_request`: the process control channel's request, the launch request and its answer.
- `kill_requests`: the process control channel's request, whose answer is waited for (as every
  channel's request: `services/dvt/remote_server.rs` 446-455), and one kill request per process
  of the application, in the form of the way (ACIB-3d), each written and flushed; of the way
  `library` no answer is asked for (`services/dvt/process_control.rs` 286-296).
- `kill_replies` (ACIB-3d; the ways `primitive` and `archived`): the server's answer to each kill
  request, read on the process control channel, at most `--wait-ms` in all (fix round 1: each
  paired with its request by its number).
- `look_connection` (ACIB-3d): another connection inside the tunnel to the instruments server's
  port, and its first message.
- `looks_after_kills`: a device information channel's request of its own (ACIB-3d: on the
  connection of `look_connection`), the looks at the list after the kills, and the waits of
  200 ms between them.

`running` goes through `usbmuxd`, `application_lookup`, `proxy_tunnel`, `discovery_handshake`,
`service_connection`, `server_first_message`, `process_list`. `launch` goes through `usbmuxd`,
`application_lookup`, `proxy_tunnel`, `discovery_handshake`, `service_connection`,
`server_first_message`, `launch_request`. `stop` goes through `usbmuxd`, `application_lookup`,
`proxy_tunnel`, `discovery_handshake`, `service_connection`, `server_first_message`,
`process_list`, `kill_requests`, `kill_replies`, `look_connection`, `looks_after_kills`. A command
that stops early (a bundle the lookup does not hold, an application that does not run, a problem)
goes through the first of them only, and `stop` the way `library` through all but
`kill_replies`. (ACIB-DEFAULT) These are the stages of `launch --via instruments` and `stop --via
<kill>`; those of the application service's way, the default of both since 0.12.132, are listed
with it, below. A screenshot's `session` covers what `usbmuxd` and the start of `proxy_tunnel` split, its
`tunnel` the rest of `proxy_tunnel` and `discovery_handshake`, and its `service_handshake` what
`service_connection` names: the screenshot keeps its words and these commands use theirs, so that
one word has one meaning; `server_first_message` is one step, the same in both.

A stage says where a command waited, not why.

Every line of the three (one that answers and one stopped by a problem from the lookup on alike)
names in `stage_ms` how long each stage it went through took, in whole milliseconds, by the
stage's word, in the order taken: for example `"stage_ms":{"usbmuxd":12,"application_lookup":230,
"proxy_tunnel":812,"discovery_handshake":40,"service_connection":3,"server_first_message":20,
"process_list":120}`. (It is a member of its own: a screenshot's `elapsed_ms` is of another
shape.) A deadline that passes answers `deadline_passed` with the `stage` the command was waiting
in and, in `stage_ms`, the stages that finished before it (not the one it was waiting in):
`{"command":"running","device":3,"problem":"deadline_passed","stage":"server_first_message",
"stage_ms":{"usbmuxd":12,"application_lookup":230,"proxy_tunnel":812,"discovery_handshake":40,
"service_connection":3}}`. A step the library gives no way to interrupt is named as its stage all
the same: the deadline cuts the command there. Nothing but a stage's word and a number is in
either: no identifier of the phone or of any application. A refusal of a step before the lookup or
between it and the instruments server (`not_paired`, `session_refused`, `tunnel_failed`,
`service_not_listed` and the like) is answered as before, with no `stage_ms`.

**The application service's way: `launch --via appservice`, `stop --via appservice`
(ACIB-APPSVC; ACIB-DEFAULT: the default of both since 0.12.132).** On a phone, the same
application launched twice in a row through the
instruments server's process control had its second process's main thread hang some minutes
later, where one a person had opened by its icon did not. To compare, `launch` and `stop` take a
way that does not go through the instruments server's process control: CoreDevice's application
service (`com.apple.coredevice.appservice`), through the library's own client of it
(`AppServiceClient`, idevice 0.1.68, `services/core_device/app_service.rs`). What each sends was
read from the library's source (0.1.68) alone.

**Why it is the default (ACIB-DEFAULT, the coordinator's ruling).** On a phone, an application
launched through the instruments server's process control froze some minutes later, while one
launched through the application service did not, in three runs in a row, and the application
service's `stop` ended the application each time. So `launch` and `stop` without `--via` take the
application service, as `--via appservice` does, and their lines name `via` `appservice`; `stop`
without `--signal` sends `kill`. `launch --via instruments` and `stop --via <kill>`, the defaults
of before, are taken only when named: each sends what it sent before and answers the same line.
The Runtime names `--via appservice` (and, of a stop, `--signal kill`) on every launch and stop it
sends since 0.12.131, so the default changes nothing it sends; it changes what a person's own
command line without `--via` asks.

- `acib launch --device <n> --bundle <id> [--relaunch] [--via appservice]`: the lookup first, as
  `launch` asks it (`not_installed`, and nothing more, when it does not hold the bundle); then, in
  the tunnel, the application service (as the discovery handshake lists it: `service_not_listed`
  when it does not, nothing sent) connected and its RemoteXPC handshake made (the library's
  `from_stream`: `services/core_device/mod.rs` 52-56), and the library's `launch_application`
  (232-300), unchanged. The instruments server is not asked. The line answers as `launch`'s,
  `via` `appservice` after the bundle and `pid` the pid the answer names: for example
  `{"command":"launch","device":3,"bundle":"com.example.app","via":"appservice","relaunch":false,
  "installed":true,"pid":412}`.

  **What it sends.** One request, the feature `com.apple.coredevice.feature.launchapplication`,
  through the library's CoreDevice `invoke` (`mod.rs` 101-107, 161-230: protocol version 0, the
  CoreDevice version 629.3, a device identifier and an invocation identifier that are random UUIDs
  made for the request, the answer read on the reply channel), its input these members and nothing
  else:
  - `applicationSpecifier.bundleIdentifier._0`: the bundle, as `--bundle` gives it (`acib`
    chooses);
  - `options.arguments`: an empty list (`acib` passes none);
  - `options.environmentVariables`: an empty dictionary (`acib` passes none);
  - `options.startStopped`: `false` (`acib` chooses: the application is not started stopped, and
    waits for no debugger);
  - `options.terminateExisting`: `true` with `--relaunch`, else `false` (`acib` chooses: without it
    an application that runs is not ended first);
  - `options.platformSpecificOptions`: the XML property list of an empty dictionary, as data
    (`acib` passes none);
  - `options.standardIOUsesPseudoterminals`: `true`. **The library fixes it** (253): `acib` does
    not choose it and cannot leave it out of the library's one launch request; the coordinator's
    ruling (2026-12-03) takes that request as the library sends it, and no request of `acib`'s own
    is made in its place;
  - `options.user`: `{active: true}` (the library fixes it, 256-258);
  - `standardIOIdentifiers`, beside `options`: an empty dictionary (265-278). `acib` passes no
    identifier of a standard input, output or error (the library names one, the same for all
    three, only when it is given one) and opens no socket of the phone's standard input and
    output: nothing of the application's standard input, output or error is connected to `acib`.

  The answer the library reads is the output's `processToken`: the pid, the version of that pid,
  the executable's location and an audit token (its `LaunchResponse`, 53-63); of it only the pid is
  shown.
- `acib stop --device <n> --bundle <id> [--via appservice] [--signal kill|term] [--wait-ms <ms>]`:
  the lookup and the first look at the instruments server's list, as `stop` takes them (the
  handshake must list the application service too: `service_not_listed` before the first look);
  then, when the application runs, at `kill_requests`, the application service connected
  and its handshake made in the same tunnel, and each of the application's own processes the first
  look lists sent the library's `send_signal` (343-372), unchanged, one after the other, each
  answer waited for before the next is sent, all of them within `--wait-ms` (1 to 120000, default
  5000) from the first. Its extensions' processes are sent nothing. Then the looks after the
  signals, on another connection to the instruments server, and the verdict from them, as of every
  way (above): `still_running` when the last look inside the deadline still lists a process it
  signalled.

  **What it sends.** Per process, the feature `com.apple.coredevice.feature.sendsignaltoprocess`
  through `invoke`, its input `process` `{processIdentifier: <pid>}` and `signal` `<number>` (each
  a 64-bit integer, as the library writes them) and nothing else. `acib` chooses the pid (each of
  the application's own processes the first look lists) and the signal: `--signal kill` (9, the
  default: the process is ended at once and cannot catch it; what was not saved in it is lost) or
  `term` (15: the process is asked to end, and may catch it). The library names no signal of its
  own. The answer it reads is the output, as the process, a time on the device and the signal
  (its `SignalResponse`, 78-84); nothing of it is shown.

  **The line.** `via` `appservice` and `signal` (`kill` or `term`) after the bundle, on every line
  but a refusal (which names `via` after the device); then as every `stop`'s: `installed`,
  `was_running`, `signalled` (the pids of the application's own processes the first look listed),
  `signal_errors` (a pid whose signal failed, with `error_kind`: the service not connected, or its
  handshake failed, every pid with that error's kind; `device_refused`, the service answered its
  error in place of an output; `answer_unreadable`, an output the library does not read as a
  signal's answer; `connection_failed`, `xpc_failed`, `other`; never a `reply_failure`), `replies`
  (per pid: `answered`, the library read its answer; `not_in_time`, the wait passed before it did;
  `not_sent`, no signal was sent to it, the wait having passed on an earlier one's answer, since on
  that connection a late answer would be read as the next one's; no `message_type`), `remaining`,
  `running`, `extension_pids`, `located`, `application_located` and `reached` (`kill_requests`,
  `look_connection`, `looks_after_kills`; no `kill_replies`: the answers are waited for in
  `kill_requests`). For example `{"command":"stop","device":3,"bundle":"com.example.app",
  "via":"appservice","signal":"kill","installed":true,"was_running":true,"signalled":[412],
  "replies":[{"pid":412,"reply":"answered"}],"remaining":[],"running":false,
  "extension_pids":[530],"located":180,"reached":{"kill_requests":true,"look_connection":true,
  "looks_after_kills":true}}`.

**Their stages** (ACIB-DEFAULT: of `launch` and `stop` without `--via` too), by the words above.
`launch --via appservice` goes through `usbmuxd`,
`application_lookup`, `proxy_tunnel`, `discovery_handshake`, `service_connection` (here the
connection to the application service's port and its RemoteXPC handshake, as
`display_connection` is the display service's), `launch_request` (the application service's
launch request and its answer). `stop --via appservice` goes through `usbmuxd`,
`application_lookup`, `proxy_tunnel`, `discovery_handshake`, `service_connection`,
`server_first_message`, `process_list`, `kill_requests` (the connection to the application service,
its handshake, and the signal requests and their answers), `look_connection`,
`looks_after_kills`.

**Their words.** No word is added. `service_not_listed` (the handshake lists no application
service), `service_unreachable` (of `launch`, the connection to its port), `service_handshake_failed`
with `error_kind` (of `launch`, its RemoteXPC handshake), and `launch_failed` with `error_kind`:
`device_refused` (the service answered its error in place of an output, the phone's refusal,
whose text is never shown), `answer_unreadable` (an output without a `processToken` the library
reads), `connection_failed`, `xpc_failed` or `other`. None of them says that nothing was started:
`acib running` tells what runs, as after any `launch` problem.

**To be seen on a phone** (the library's source does not show them), each on an application whose
state nothing depends on, as `stop`'s first run above, and `acib running` after each step:

1. P1: `acib launch … --via appservice`: whether the application service answers at all on that
   phone (on 2026-11-19 it answered none of seven read-only requests: `probe`, below), whether the
   application comes to the front, and where its standard output goes, the library having sent
   `standardIOUsesPseudoterminals` true and no identifier of a standard input, output or error:
   whether the phone makes a pseudoterminal for it, and whether the application then behaves
   otherwise than one a person opened by its icon.
2. P2: two launches in a row, `acib launch … --via appservice`, `acib stop … --via appservice`,
   `acib launch … --via appservice` again (and the same with `--relaunch` in place of the stop):
   whether the second process's main thread hangs some minutes later, as after two launches
   through the instruments server's process control.
3. P3: `acib launch … --via appservice --relaunch` on an application that runs: how the process
   before it is ended (`terminateExisting`): whether `running` then names another pid, and whether
   what was not saved in it is lost, as by `kill`.
4. P4: `acib launch … --via appservice` without `--relaunch` on an application that runs: what the
   phone does (brings it to the front, starts another, refuses).
5. P5: `acib stop … --via appservice` with `--signal kill`, then, on the application started anew,
   with `--signal term`: whether each process ends (`remaining`, `running`), what each reply is,
   and how long a `term` takes.

### Is it in front: `front` and `app-state-probe` (ACIB-FRONT)

No request of the library asks which application is in front: its lists of applications and of
processes carry no mark of it. These two commands read what can be read, each in one run, and
neither changes the phone. Both take `--bundle <id>` as `running` does, and take its steps first
(the lookup, the tunnel, the instruments server's list: above).

- `acib front --device <n> --bundle <id> --expect <shape>`, read-only. `<shape>` is the shape of
  the frame the question is about, `portrait` or `landscape` (`--expect` is required, and taken by
  `front` alone). After the steps of `running`, (ACIB-FRONT2) when the list locates the
  application's own process, on the same connection to the instruments server, the application
  state notifications, turned on as `app-state-probe` turns them on (below, the same code): `front`
  reads them as they come until the application's own notification (told as `app-state-probe`
  tells it, `by`), for at most 500 ms from the request that turned them on and no later than the
  command's deadline less 500 ms, then turns them off. Then the interface orientation as the
  reader `springboard` of `orientation` reads it (a lockdown service, no tunnel), within the
  command's deadline (one the deadline cuts is that reader's `deadline_passed`, the look kept). The
  line names `expect`; `process`, what `running` names of the bundle (`installed`, `running`,
  `pids`, `extension_pids`, `located`, `application_located`, or its `problem` with `error_kind`);
  (ACIB-FRONT2) `app_state`, what the notifications told of the application (none when the list
  did not locate its own process: the bundle not installed, not running, or the look telling
  nothing): `via` (`notifications`, the one way), then of its own notification the state's text as
  the phone wrote it (`state`, cut as a service's name is: `withheld` when it could carry an
  identifier, none when empty), its `pid`, when it came (`ms`, from the request that turned them on)
  and `by`; or the `problem` of what was not read (below), with `error_kind` where the library gave
  an error; and, once they were turned on, `received` (how many notifications came, of every
  application: a count alone) and `turned_off`. Of another application nothing else is printed:
  no name, path, state or pid. `interface`, as a reader of `orientation` answers
  (`{"via":"springboard","orientation":<word>}`, or
  `{"via":"springboard","problem":<word>,"error":<text>}`; none when the bundle is not installed);
  and `front`, one of:
  - `in_front` (status 0): the application's own process is listed, (ACIB-FRONT2) its own
    notification says `Running`, and the orientation is of the shape (`portrait` and
    `portrait_upside_down` are `portrait`; `landscape_right` and `landscape_left` are
    `landscape`). **Not a proof**: it is what agrees with the application in front. `Running` is
    what the phone said of the application in front, and a view of the same shape over it (a
    system sheet or alert) is not known to change it: whether the phone then still says `Running`
    of the application under it has not been seen, nor whether it ever says `Running` of an
    application behind another; so such a view still reads `in_front`, as far as is known. And the
    frame the question is about was taken before the reads. Seen on a
    phone on 2026-12-01, before ACIB-FRONT2: with one application in front and another left in the
    background, both of the shape asked about, `front` answered `in_front` of each; the list still
    holds the process of an application the phone has suspended. Since ACIB-FRONT2 the one left
    in the background answers `not_in_front` with `suspended` when its notification says so. Run
    on a phone on 2026-12-01: of two applications, the one in front answered `in_front` and the
    one behind `not_in_front` with `suspended`, each way round; one that was ended answered
    `not_running`. **But for about a second after another application is brought forward, the
    one just left still says `Running` and answers `in_front`**: asked at once after the switch
    it answered `in_front`, and a second later `suspended`. So `in_front` does not rule out that
    the application left the front within the last second.
  - `not_in_front` (status 0), with `mismatch`, the first read that disagrees: `not_installed` (the
    lookup does not hold the bundle; no tunnel is built, nothing listened to and no orientation
    read), `not_running` (the list locates processes and none of the application itself; nothing
    listened to), (ACIB-FRONT2) `suspended` (its own notification says `Suspended`),
    `orientation_differs` (the phone reports an orientation of the other shape; a list or a state
    that could not be read does not stop this deciding).
  - `unknown` (status 1), with `problem`, when nothing read disagrees and something was not read:
    the look's word (`application_lookup_failed`, `bundle_path_unreadable`,
    `service_handshake_failed`, `process_list_failed`, `process_paths_unreadable`), or, the
    application running, (ACIB-FRONT2) the word of its state not read (`state_not_heard`: the 500
    ms passed with no notification of its own; `deadline_passed`: the command's deadline ended
    the wait first; `state_unrecognized`: its own notification named another state than `Running`
    and `Suspended`, its text in `state`; `channel_refused` and `notifications_enable_failed`: the
    notifications were not turned on; `notifications_read_failed`: a read failed before its own
    came), or, its state `Running`, the orientation's read's word (`orientation_failed`,
    `service_refused`, `deadline_passed` and the words of the lockdown session), or
    `orientation_unknown` (the phone reported the orientation unknown).

  A refusal of the whole command (`not_paired`, a word of the tunnel, a `deadline_passed` before
  the orientation's read) names no `front`: it tells nothing either. For example
  `{"command":"front","device":3,"bundle":"com.example.app","expect":"landscape","process":
  {"installed":true,"running":true,"pids":[412],"extension_pids":[],"located":180,
  "application_located":"directly_inside"},"app_state":{"via":"notifications","state":"Running",
  "pid":412,"ms":3,"by":["pid","path"],"received":181,"turned_off":true},"interface":
  {"via":"springboard","orientation":"landscape_right"},"front":"in_front","stage_ms":{…}}`.
  `front` goes through `usbmuxd`, `application_lookup`, `proxy_tunnel`, `discovery_handshake`,
  `service_connection`, `server_first_message`, `process_list`, (ACIB-FRONT2, when the list
  locates the application's own process) `notifications_on`, `notifications_wait`,
  `notifications_off`, and `interface_orientation`.
- `acib app-state-probe --device <n> --bundle <id> [--wait-ms <ms>]`, read-only: what the
  instruments server's application state notifications say, to tell whether they could answer
  which application is in front. After the steps of `running` (a bundle the lookup does not hold
  answers `not_installed`, status 1, and a look that told nothing its word, nothing listened to),
  on the same connection to the instruments server, its channel of application notifications
  (`com.apple.instruments.server.services.mobilenotifications`, as the library's
  `NotificationsClient::new` opens it: idevice 0.1.68, `services/dvt/notifications.rs` 40-48;
  `channel_refused` with `error_kind` when it is not opened) and on it the request
  `setApplicationStateNotificationsEnabled:` with the archived `true`, no answer asked for, as the
  library's `start_notifications` sends it (51-59; the memory notifications it turns on beside are
  not asked for; `notifications_enable_failed` with `error_kind` when it cannot be written). Then,
  for `--wait-ms` (1 to 120000, default 4000) and no later than the command's deadline less
  500 ms, each notification is read as it comes, by the library's own reader (`get_notification`,
  72-143); a message it reads whole but not as a notification is counted (`unreadable`) and the
  reading goes on; a read that fails ends the wait (`notifications_read_failed` with `error_kind`,
  status 1, what came before kept). Then the same request with `false` turns them off
  (`turned_off`, and `off_error_kind` of its error). The line names `installed`, `running` and
  `pids` (the look's, before the notifications) and `notifications`: `waited_ms`; `received`,
  `processes` (distinct pids) and `unreadable`, counts alone; `first_ms`, when the first came;
  `window_ms` (the first 1000 ms, or the whole wait when shorter), `in_window`, how many came in
  it, and `on_open`, of how many processes: `nothing`, `one_process` or `several_processes`;
  `target_count` and `target`, the bundle's own application's notifications (the first 64), each
  with `ms` (from the request that turned them on), `pid`, `state` (the phone's description of
  the state, as it gave it), `notification` (the notification's own word), each text cut as a
  service's name is (`withheld` when it could carry an identifier), and `by`, how it was told to
  be the application's: `pid` (one of the look's `pids`), `path` (its `execName`, read as a place,
  is the application itself by `running`'s rule; an extension's is not) and `name` (its `appName`
  is the bundle identifier, without regard to case). Of every other application, nothing but the
  counts. `app-state-probe` goes through `usbmuxd`, `application_lookup`, `proxy_tunnel`,
  `discovery_handshake`, `service_connection`, `server_first_message`, `process_list`,
  `notifications_on`, `notifications_wait`, `notifications_off`.

  **Reading it on a phone**: with nothing launched or switched while it listens,
  `on_open` `several_processes`, the application among `target` within `window_ms`, means turning
  the notifications on brings an account of the present, so one run can tell what is in front;
  `nothing` means they tell only what changes after they are turned on (a mode that stays up would
  then be needed, which this version does not have). Bringing another application to the front and
  back while it listens shows which `state` words mark the application coming to the front and
  leaving it, and which of `by` the phone's notifications allow.

  **Read on a phone** (2026-12-01): turning the notifications on brought one notification of
  every process within the first milliseconds (`on_open` `several_processes`, the application
  among `target`, told `by` `pid` and `path`). The `state` of the application in front was
  `Running`, and of one left in the background `Suspended`. While the command listened, the
  application brought forward gave `Running`, and another brought forward in its place gave
  `Suspended` of it within a second. So one run can tell an application that is not in front
  (`Suspended`); whether `Running` is ever said of an application behind another was not seen.
  (ACIB-FRONT2) `front` reads these notifications since (above).

### Touching the screen: `hid-probe`, `stream`, `tap`, `long-tap`, `swipe`, `drag` (ACIB-TOUCH)

Through the library's feature `display_stream` (idevice 0.1.68, `services/core_device/display_stream/`
and `services/core_device/hid.rs`), step by step as its own examples take them
(`tools/src/coredevice_stream.rs` 37-135, `tools/src/hid.rs` 421-459). **The phone drops every
synthetic touch while no media stream of its display service is on** (`hid.rs` 1-11): each gesture
therefore starts the screen's media stream, touches, and stops the stream again. **None of these
has run on a phone yet.** Whether the phone answers the display service and the HID service at all
(a phone with iOS 27.0.1 lists both in its handshake, and answered none of seven requests of
another CoreDevice service), what it shows while the stream is on, where the touchscreen's
normalized space has its origin and how it turns with the interface, and whether a press left by
an `acib` that was killed lifts by itself are to be seen on the phone, in the steps at the end of
this section.

- `acib hid-probe --device <n> [--wait-ms <ms>]`, read-only: in the tunnel, the display service
  (`com.apple.coredevice.displayservice`) and its two read-only requests, its media support
  information (`media_support`) and its media stream server's status (`stream_status`), then the
  HID service (`com.apple.coredevice.hid.universalhidservice`) and its list of surfaces
  (`hid_surfaces`). Each step is waited for at most `--wait-ms` (1 to 120000, default 4000), none
  after the command's deadline. Each of the three is a part, its `outcome` one of `answered`,
  `service_not_listed`, `service_unreachable`, `handshake_failed`, `failed` (each of the last
  three with `error_kind`), `no_answer` (the wait passed) and `not_asked` (the deadline left no
  time). An answer of the display service is shown by its `shape`, never its content: its `kind`
  (`dictionary`, `list`, `text`, `number`, `boolean` or `null`, as the answer reads turned into
  JSON: a property list's data reads as a list of its bytes, its date as a text), the `count` of a
  dictionary's members or a list's items, a boolean's `value`, and of a dictionary, two levels
  down, its `members` (at most 64, in the order the answer holds them, each by its `name`, cut as a
  service's name is, with its own shape) and how many more it holds (`unnamed`). The list of
  surfaces names each surface's `service_id` (the main touchscreen is 257), `usage_page` and
  `usage`, of its product's name only `"product":"withheld"`, and `touchscreen`, whether 257 is
  among them. Status 0 when all three were answered.
- `acib stream --device <n> [--hold-ms <ms>] [--streams <s>] [--leave-on]` (the last two
  ACIB-WAYS, "The ways", below): the screen's media stream started (two sockets
  inside the tunnel, then the audio stream and the video stream on one session, each offer
  describing this program with the values of the library's example: a model and versions of
  Apple's software, not this computer's), held `--hold-ms` (0 to 60000, default 3000; `held_ms`
  how long it was), the server's status read while it is on (`status`), the stream stopped (the
  library's `stop_media_stream`, a `stopAll` with no session selector) and the status read again
  (`stopped_status`), each read a part as above. `stream` names `start_sent`, `audio_started`,
  `video_started`, `stopped` (named once a start was sent), `stop_error_kind`, and
  `audio_datagrams` and `video_datagrams`: how many datagrams the phone sent to the two sockets,
  counted as they are taken off them, their bytes dropped unread by default. The ordinary command
  stops after a sent start, except for a successful `--leave-on`; `--usb-only` has the stricter
  conditions below. What the phone shows while the stream is on is to be seen
  (T2).
- `acib tap --device <n> --frame <W>x<H> --orientation <o> --at <x>,<y>`: one tap, the press held
  50 ms (the library's own tap, `hid.rs` 1161-1167). (ACIB-WAYS) This gesture and the three below
  each take `[--streams <s>] [--clearing on|off] [--stream own|kept]` ("The ways", below).
  (ACIB-WAYS) `tap` alone takes `--repeat <n>` (1 to 20, default 1) and, only beside a `--repeat`
  above 1, `--every-ms <ms>` (50 to 60000, default 700): `n` presses at the one point in one run,
  in one tunnel, one stream (none of `--stream kept`) and one HID connection. The clearing is sent
  once, as `--clearing` says; then the tap's press and its lift, each press held 50 ms, `n` times,
  one press `--every-ms` after the one before, all inside the stage `gesture`; the stream is
  stopped only after the last lift. The whole, from the first press to the last lift
  (`(n − 1) × every-ms + 50`), is the gesture's length: `planned_ms`, its bound of 60000 ms, the
  reserve against `--timeout-ms` and the rule that sends nothing but the clearing when it no longer
  fits are those of every gesture. A press, or a lift between two, not sent ends the touches as a
  touch not sent does (`touch_send_failed`, `gesture_deadline_reached`), and the last lift follows.
  The line names `repeat`, the presses asked for, and the gesture's `reports` is the presses sent;
  `--repeat 1`, or none, is the tap of before, its line naming no `repeat`. Whether the
  application takes each of the presses is to be seen (W5). A count or an interval out of its
  bounds, `--every-ms` without a `--repeat` above 1, and either on another command are
  `command_line_invalid`.
- `acib long-tap … --at <x>,<y> [--hold-ms <ms>]`: the press held `--hold-ms` (1 to 60000,
  default 1000).
- `acib swipe … --from <x>,<y> --to <x>,<y> [--duration-ms <ms>]`: a straight move over
  `--duration-ms` (1 to 60000, default 300), lifted on arrival.
- `acib drag … --points <x>,<y>;<x>,<y>;… --segment-ms <ms>,… [--pauses-ms <ms>,…]`: one press
  through 2 to 32 points; segment `i` takes the `i`-th of `--segment-ms` (1 to 60000 each), and the
  touch then pauses where it arrived for the `i`-th of `--pauses-ms` (0 to 60000 each; all 0 when
  not given). The Runtime's two segmented drags are of this form: its path drag is its points with
  its corner hold as the pause at every inner point and 0 at the last; its drag with a pause and a
  brake is three points, the drag's and the brake's durations as the two segments and the pause at
  the second point (without a brake, two points and the pause at the second). (Workflow #479
  IOS-RUN fix round 2) 32 is the most points the Runtime's path drag sends; nothing of a drag's
  schedule is sized by its points (each segment reports by its own time, the whole gesture within
  60000 ms).
- `acib release --device <n> [--streams <s>]` (ACIB-FRONT; `--streams` ACIB-WAYS, "The ways",
  below): no gesture, only what a gesture sends before its press
  and after its lift. An `acib` killed in a gesture leaves its stream and its press on the phone
  (seen on a phone on 2026-12-01: the stream still had its sessions and the pressed tab stayed
  lit), so whoever killed it sends this to stop the stream. **It does not end the press.** Seen on
  the same phone: after `release`, sent twice, the tab stayed pressed, as it did after ten seconds
  left alone, after `launch` of the application already in front and after `stream`. What ended
  it was the next whole tap of a new run (at the pressed tab or at another) and, as well, another
  application brought forward; either way the press was cancelled and not completed (a pressed
  tab that was not the selected one did not become selected). So whoever killed a gesture also
  ends the press by one of those two, and until then the application holds a finger down. As a
  gesture takes them: the stream started (the phone drops a synthetic touch
  while no stream is on, so the clearing reaches it whether or not a stream was left on), held
  300 ms, the HID service connected and its list read (it must hold 257); then **the clearing
  alone**, one report lifting every identity, 0 to 4, at the centre of the screen, and nothing
  else; then the stop of every stream (the library's `stop_media_stream` asks the display service
  to stop all of them, `stopAll`: its own and one left; sent whenever the display service is
  connected, whether or not its own start was sent) and the server's status read again
  (`stopped_status`, a part as above). The line names `cleared` (whether the clearing was sent;
  `clear_error_kind`), `stream` (as above; `stopped`, whether the stop was answered) and
  `stopped_status`; status 0 when the clearing was sent and the stop answered. Nothing pressed and
  no stream left on is the same run, answered alike. Its words are those of a gesture before its
  press, `release_all_failed`, `no_time_left` (the clearing not sent by the lift's deadline, below)
  and the stop's. `--timeout-ms` must be longer than the 3000 ms the touch commands keep, else
  `command_line_invalid`. It goes through `usbmuxd`, `proxy_tunnel`, `discovery_handshake`,
  `display_connection`, `stream_start`, `stream_settle`, `hid_connection`, `hid_surfaces`,
  `release_all`, `stream_stop`, `stopped_status`.

**Over USB alone.** `hid-probe` and `stream`, and since 0.12.205 `orientation` and the four
gestures, take `--usb-only`, once, with
`--device-key <key> --key-salt-env <NAME>`, never with `--device` or `--leave-on`. The caller
supplies the installation's binding key and the variable holding its salt. The bridge reads no
installation settings. It requires exactly one USB row matching that key on the listing used
for the connection. Zero matches (`usb_device_missing`) or more than one (`usb_device_ambiguous`)
refuse before pairing lookup. Network and unknown rows never qualify. `orientation` and a gesture
do and answer what they do and answer without it; only a refusal of the whole command then names
neither the mux number nor the library's text. The rest of this section is of `hid-probe` and
`stream`.

**USB-only observations.** What `hid-probe` and `stream` answer under `--usb-only`.

USB observation lines name `usb_only: true` and omit the mux number, service response shapes, surface list
and library text. A display status gives `occupancy` and, for a list, the count `sessions`. Only
a boolean `running` false with an empty session list and no `streamConfig` (or an empty list or
dictionary there) means `idle`. True and a nonempty session list means `occupied`. An unread
or inconsistent status, a nonempty or unrecognized `streamConfig`, or another top-level
field besides these and `runDurationSeconds` means `unknown`. An occupied or unknown initial status
answers `stream_occupied` or `stream_status_unknown`, status 1. The read-only `hid-probe` uses
its usual `stream_status` read and still reports the other two parts.

**Exclusive media window required.** Before invoking the active USB diagnostic, the caller
must have independently established this installation's exclusive use of this phone's screen
stream for the entire operation. This includes excluding concurrent media use by another
tool, a Runtime task, a gesture or a reset. It does not reserve unrelated phone functions.
If exclusivity cannot be guaranteed, do not start. No argument or status read grants it.

`stream --usb-only` reads `preflight` on the same display connection before any start. Only
explicit idle allows the short run. The library offers only `stopAll`. The command can send
it once, on the original connection, only when **all** of the following hold:

- Every requested leg answered its start using the same local client session; the session
  has not changed (`stream_ownership_unconfirmed` otherwise). For audio this establishes
  only that the start answered. An audio datagram count is not evidence of ownership.
- The start's negotiation and the video received on its socket agree, with complete format
  evidence as below and a complete prefix when verification was requested. A source change
  seen after the prefix or a socket read failure also prevents stopping.
- The last control read `status` positively reports activity, with exactly the number of
  sessions expected for the started legs and no contradictory evidence. This check is
  `stream_activity_unconfirmed` on failure, including a display already idle. No reconnection,
  retry or other request intervenes before the stop.

The command preserves the first `problem` separately from `cleanup.state`. `stream.stopped`
is absent if no stop was attempted, and true only for an answered stop. Only after such an
answer is `stopped_status` read on that connection; an idle answer is required for success.

| `cleanup.state` | Meaning | `cleanup.block_media` |
|---|---|---|
| `not_started` | No start sent, including refusal at preflight | false |
| `already_idle` | The service already reported idle; no stop sent | false |
| `confirmed_idle` | The stop answered and idle was confirmed | false |
| `withheld` | A start may have taken effect; no stop sent | true |
| `stop_unconfirmed` | Stop did not answer successfully | true |
| `idle_unconfirmed` | Stop answered, but idle was not confirmed (`stream_idle_unconfirmed`) | true |
| `interrupted` | Interrupted after a start became possible | true |

**On `block_media: true` or a missing receipt, isolate this device across aliases.** The
caller must not submit another active media operation, including a cleanup `release`, until
manual resolution. The one-shot bridge cannot enforce that across processes. A false flag
settles only this call; it is not permission to start anything. The server's session entries
are opaque: no echoed client ID or per-session stop has been established. The checks above
apply only to the exclusive diagnostic. Simultaneous use, real device negotiation and
ownership under concurrent changes remain unverified.

The `video_evidence` of that same run is a format observation:

- `negotiation.state` is `missing`, `too_large` (over 64 KiB), `unreadable`, `inconclusive`,
  or `screen` with one `payload_type`. Only the video start's `negotiatorAnswer` data goes
  through idevice's answer reader. A single screen group with a single clear payload and
  stream in the library's supported form is required. An empty or ambiguous parse does not
  confirm a format. The offer includes PT 123 and PT 100; it is never used as an answer.
- The sample examines at most 4,096 datagrams and 4 MiB from the video socket. It counts
  `rtcp_packets` separately from `rtp_packets`, gives the observed RTP `payload_type` and
  `source_matches` when comparable, never the source. `sample: hevc_headers` requires contiguous
  PT 100 RTP from one source, the three HEVC parameter sets (`parameter_sets`), a first
  random-access slice and a marker at that timestamp. Format-only sampling ends there or on a refusal
  (`unsupported_payload`, `unverified_source`, `invalid_packet`, `discontinuity`, `limit`, `read_failed`); a short
  or empty sample is `incomplete`. PT 123 is not evidence of supported AVC video.
- Missing or conflicting evidence, including a different source or payload, answers
  `video_evidence_incomplete`, status 1. Without `--verify-decode`, status 0 establishes only
  the observed framing and status checks. After the sample ends, the existing hold checks
  the headers of packets it still drains for source conflicts without extending the sample.
- Every record of a compound RTCP datagram on the video socket is checked, including after
  the prefix. The diagnostic accepts only the negotiated source for reports, report blocks,
  SDES chunks, APP sender and supported feedback (Generic NACK and PLI). A BYE anywhere,
  another source, invalid length or padding, or an unrecognized layout prevents a stop.
  An independently confirmed idle status is still reported as `already_idle`.

**Verifying a short sample.** Only `stream --usb-only` takes `--verify-decode`, once, with
`--timeout-ms` no greater than its default of 30000. It uses the same start and stop and
the same video socket. It does not start a second stream or use `--leave-on`.

- The sample requires an unambiguous screen answer and a matching RTP source before
  reassembly (`unverified_source` otherwise). Within the same packet and byte limits, take
  at most four complete, separately marked pictures, beginning with an IRAP after the
  parameter sets. Keep at most 512 NAL units and 4 MiB of NAL data in memory. Reject a
  sequence gap, incomplete fragment, malformed aggregation, reused picture timestamp,
  missing first slice or unfinished last picture. Freeze the sample before cleanup.
- The first failure stands; the stop result and the status after it are reported separately.
  Decode only after successful sampling, activity checks, stop and idle readback. The
  ordinary USB command has no `decode` field; when requested, `decode.state` remains
  `not_run` if any prerequisite fails. A failure in verification is `video_decode_failed`,
  status 1. No original service data, packet, decoded picture or image hash is returned.
- One short-lived worker runs `rust_h265` single-threaded in display order. Its limit is
  two seconds or the remaining command budget less the final 100 ms, whichever is shorter.
  The worker owns only the sample. On timeout this one-shot command fails and exits. The
  decoder limits each coded picture to 2,359,296 luma samples and an estimated 24 MiB of
  picture state. These are per-picture limits, not a measured process footprint.
- `decode.measurement`, when available, gives `output_frames` from normal display output,
  `flush_frames` from draining at the end, and `elapsed_us` spent on this decode. Only an
  observed frame supplies `layout`: cropped width and height, luma bit depth and chroma
  format id. Count only frames with matching plane lengths and a stable layout. The sum
  must match the completed pictures and there must be normal output. Only `decoded` passes;
  `flush_only`, `incomplete`, `unexpected_output`, `invalid_bitstream`, `unsupported`,
  `resource_limit`, `timed_out` and `worker_failed` do not.

This checks whether the sample produces frames. The library can conceal damaged blocks.
The result proves neither pixel accuracy nor sustained frame rate, orientation, ownership
of another session, input eligibility or availability of a live window.

**The ways (ACIB-WAYS).** Three options change how these commands go about the stream and the
clearing, so that each step can be swapped in turn on the phone. None is the default: a command line
that names none of them sends what it sent before, in the same order, and answers the same line.
An option given a value other than its default is named on the line (`streams`, `clearing`,
`stream_way`, and `leave_on` true); a default is never named. A word that is not one of an option's
(case included), an option given twice, and an option on a command that does not take it are
`command_line_invalid`.

- `--streams <s>`, `audio_video` (the default) or `video`, on `stream`, the four gestures and
  `release`: `video` makes one socket inside the tunnel and sends one start, the video stream's, on
  the command's own session; no audio socket and no audio start, so the line's `stream` names
  `audio_started` false. (The library's builder of the video stream's start,
  `build_start_video_parameters`, takes a session of its own and nothing of the audio stream's.)
  Whether the phone takes the video stream alone, and synthetic touches with it, is to be seen (W1).
- `--clearing <on|off>`, `on` the default, on the four gestures: `off` sends no clearing before
  the press. The press is the first report; the gesture's `cleared` is false and no problem of its
  own; there is no `release_all` stage. The gesture's own lift is sent as ever. Whether a press an
  earlier run left is then still held is to be seen (W4).
- `--leave-on`, a flag without a value, on `stream` alone: the stream is started, held `--hold-ms`
  and its status read (`status`), and then no stop is sent: `stopped` false, no `stopped_status`,
  status 0. A start that failed or was cut is stopped as ever. The stream is left for gestures given
  `--stream kept`; `release` stops it (it stops every stream). How long the phone keeps it on once
  `acib` has ended is to be seen (W2).
- `--stream <own|kept>`, `own` the default, on the four gestures: `kept` starts no stream and stops
  none, and does not wait the 300 ms. In place of the start it reads the display service's status
  (the read `hid-probe` makes; stage `stream_status`, by the gesture's deadline; the line's
  `stream_status`, a part as above). When the status says a stream is on, which this version reads
  as an answer that is a dictionary whose `streamConfig` is a dictionary or a list that is not empty
  (the library describes the status as holding the whole negotiated `streamConfig` while a session
  is on), the HID service is connected and its list read as ever and the gesture sent, the clearing
  as `--clearing` says. When it does not, `stream_not_on` (status 1): the HID service is not
  connected and not one report is sent. A status that could not be read is answered by its part
  alone (`failed` with its `error_kind`, `no_answer` or `not_asked`), with no `problem`, status 1,
  nothing sent. `--streams` beside `--stream kept`, whatever its word, is `command_line_invalid`. A
  kept gesture goes through `usbmuxd`, `proxy_tunnel`, `discovery_handshake`, `display_connection`,
  `stream_status`, `hid_connection`, `hid_surfaces`, `release_all` (not with `--clearing off`),
  `gesture`, `release`. Whether a touch arrives under a kept stream, and whether this reading of
  the status tells a kept stream, is to be seen (W3).

**The frame and the turn.** `--frame <W>x<H>` (each 1 to 16384) is the frame the pixels are of,
and `--orientation` how it is read: `portrait`, `landscape_right` or `landscape_left` (the words
of `acib orientation`), the interface orientation in which the frame's top-left corner is the
screen's top-left corner as a person sees it. A frame the way the panel holds it, as a picture of
the screen may be whatever the interface shows, is `portrait`. A portrait frame wider than it is
high, a landscape one higher than it is wide, a point outside the frame (never moved into it), a
gesture longer than 60000 ms in all, or one that with the reserve below does not fit
`--timeout-ms`, is `command_line_invalid`. A pixel `(x, y)` is first turned onto the panel, its
natural portrait way up: of `portrait` as it is; of a landscape frame `W` wide and `H` high, whose
panel is `H` wide and `W` high, `landscape_right` `(H − 1 − y, x)` and `landscape_left`
`(y, W − 1 − x)`. Each coordinate `p` of an axis `L` pixels long is then sent at the centre of its
share of the touchscreen's normalized space, `⌊(p + ½) · 65536 / L⌋` (0 to 65535, 0 at the left
or the top, as the library's example reads it: `tools/src/hid.rs` 37-39). **The two turns, and
that the normalized space is the panel's own portrait one, are not yet seen on a phone** (T6). The
line names the `frame`, the `orientation` and the `points` as sent (`{"x":…,"y":…}`, the press
first, then where each move ends).

**What is sent, and the lift.** Every report goes to the main touchscreen (surface 257) through
the library's `send_multitouch` (`hid.rs` 1133-1141) with contacts of its own: the gesture's is
identity 2, whose one-contact report is byte for byte the library's single-touch report (`hid.rs`
124-127, 416-420, 450-454). In this order: the stream started; held 300 ms (`stream_settle`, the
example's wait for the phone to match its surfaces against the stream); the HID service connected
and its list of surfaces read, which must hold 257 (else `touchscreen_not_listed`); **the
clearing**, one report that lifts every identity, 0 to 4, at the centre of the screen, so that a
press an `acib` killed in a gesture left is lifted (that press is moved to the centre first; what
such a report does when nothing is pressed is to be seen, T4); then the press and each touch of the
gesture at its time (a move reports its place every 16 ms or more often, on the straight line, the
last at its end); then **the lift of identity 2, where the last touch was tried, however the
touches ended**: each touch sent, one failing (`touch_send_failed`), or the gesture's deadline
coming first (`gesture_deadline_reached`); then the stream stopped. When the schedule no longer
ends by the gesture's deadline, nothing but the clearing is sent (`no_time_left`). The line's
`gesture` names `cleared`, `pressed`, `reports` (the touches sent, the press among them), `ended`
(`completed`, `send_failed` or `deadline_reached`), `released`, and the kinds of the errors
(`clear_error_kind`, `send_error_kind`, `release_error_kind`); `planned_ms` is the gesture's
length. **`released` false (`release_failed`) means the phone may still hold the press**: that
word comes before every other.

**Deadlines.** The touch commands keep 3000 ms of `--timeout-ms` to end what they start: the
stream's start, the steps before the press and the gesture end by the deadline less 3000 ms (of
`stream`, its start and its hold), the lift by the deadline less 2000, the stop by the deadline less
250. A start not answered by then is `stream_start_unanswered`; the steps before the press not
done by then, or less time left than the gesture takes, `no_time_left`; a stop not answered by then
`stream_stop_unanswered` (the stream may still be on). A `deadline_passed` of the whole command can
then come only from the steps before the stream (the device, the tunnel, the display service's
connection), when nothing was started. No mode stays up between runs: each command makes its own
connections, and its own stream but where (ACIB-WAYS) `--stream kept` touches under one that
`stream --leave-on` left on.

**Lines and problems.** For example `{"command":"tap","device":4,"frame":{"width":750,
"height":1334},"orientation":"portrait","points":[{"x":32811,"y":32792}],"planned_ms":50,
"gesture":{"cleared":true,"pressed":true,"reports":1,"ended":"completed","released":true},
"stream":{"start_sent":true,"audio_started":true,"video_started":true,"stopped":true,
"audio_datagrams":12,"video_datagrams":40},"stage_ms":{…}}`. The display service's connection
failing answers `service_not_listed`, `service_unreachable` or `service_handshake_failed` on the
line (with `error_kind`), nothing started; the HID service's the same words, the stream stopped;
then `stream_start_failed` (with `error_kind`; `audio_started` tells which start),
`hid_surfaces_failed`, `release_all_failed`, the gesture's words, and the stop's
(`stream_stop_failed`, `stream_stop_unanswered`) only when nothing before it failed. (ACIB-WAYS)
Of `--stream kept`, `stream_not_on` when the status does not say a stream is on, nothing sent
("The ways", above). The stages:
`hid_probe` goes through `usbmuxd`, `proxy_tunnel`, `discovery_handshake`, `display_connection`,
`media_support`, `stream_status`, `hid_connection`, `hid_surfaces`; `stream` through `usbmuxd`,
`proxy_tunnel`, `discovery_handshake`, `display_connection`, `stream_start`, `stream_hold`,
`stream_status`, `stream_stop`, `stopped_status`; a gesture through `usbmuxd`, `proxy_tunnel`,
`discovery_handshake`, `display_connection`, `stream_start`, `stream_settle`, `hid_connection`,
`hid_surfaces`, `release_all`, `gesture`, `release`, `stream_stop`; each line names how long each
took in `stage_ms`.

**Never.** The library's hardware buttons (the power and lock buttons lock the phone, which the
owner forbids at all times), its keyboard, its scrolling, its system edge gestures, its whole
Indigo client (`com.apple.coredevice.hid.indigo`, never opened) and its raw reports to any surface
are never called ("Calls this program never makes", below); there is no command for a key or for
text.

**On the phone, one step at a time**, each only once the one before it passed (from T2 on the
phone's state changes):

1. T1: `acib hid-probe --device <n>`: passes when all three parts answer and `touchscreen` is
   true; keep the two shapes and `stage_ms`.
2. T2: `acib stream --device <n> --hold-ms 3000`: passes when `audio_started`, `video_started` and
   `stopped` are true and `stopped_status` shows no session where `status` showed one; note what
   the phone showed, the two counts and `stage_ms`.
3. T3: `acib launch --device <n> --bundle com.apple.mobiletimer` (the system's clock), a
   `screenshot`; `acib tap --device <n> --frame 750x1334 --orientation portrait --at <x>,<y>` on
   another tab of its tab bar (never its content), a `screenshot`; a tap on the first tab again,
   a `screenshot`: passes when the second picture differs from the first below the status bar and
   the third does not, `acib running` names the same pid throughout, and `released` is true.
4. T4: `acib long-tap … --hold-ms 5000`, and the process killed during the hold; then a tap as in
   T3: passes when the screen answers it as in T3 (the tap's own press ends what was left; the
   clearing alone does not, `release` above). A gesture
   whose hold does not fit what is left of the deadline is refused before any press
   (`no_time_left`, the stream stopped); a deadline that comes during a gesture whose sends are
   slower than planned (`gesture_deadline_reached`, the lift sent after it) is held by the tests,
   not made on the phone. (ACIB-FRONT) Then a long tap killed the same way and, in place of the
   tap, `acib release --device <n>`: passes when `cleared` and `stopped` are true and
   `stopped_status` shows no session where the killed run's stream had its sessions (the tab
   stays pressed until a whole tap or another application in front: made on a phone on
   2026-12-01, `release` above); and `release` once more with nothing held and no stream on:
   passes when it answers the same, status 0.
5. T5: `acib swipe … --from <x>,<y> --to <x>,<y>` on the clock's list of world clocks, and
   `acib long-tap …` on a tab: passes when the list scrolled and nothing else was hit.
6. T6: once a landscape frame's size is known, a tap on a harmless place of a landscape
   application, its frame read as it is given: passes when the place answers.
7. T7: from T3 on, `stage_ms` of each run: how long a touch takes.

(ACIB-WAYS) Five more to be seen, each on a harmless place as in T3, each only once T3 passed:

8. W1: `acib tap … --streams video`: whether the phone takes the video stream alone
   (`video_started` true) and a synthetic touch with it on (the screen answers as in T3); note
   `video_datagrams`.
9. W2: `acib stream --device <n> --leave-on --hold-ms 0`, then `acib hid-probe --device <n>` now
   and again: how long `stream_status` still shows the stream after `acib` ended, and what the
   phone shows meanwhile; then `acib release --device <n>`: passes when `stopped` is true and
   `stopped_status` shows no session.
10. W3: within the time W2 found, `acib tap … --stream kept`: whether the touch arrives under the
    kept stream (the screen answers as in T3), and whether its `stream_status` shows the
    `streamConfig` this version reads as a stream on; once the stream is gone, whether it answers
    `stream_not_on`, nothing sent.
11. W4: `acib long-tap … --hold-ms 5000` killed during its hold, as in T4, then `acib tap …
    --clearing off` at another place: whether the press the killed run left is still held without
    the clearing (the tap's own press and lift land, and the pressed place stays lit or not).
12. W5: `acib tap … --repeat 5 --every-ms 700` on a place that counts its presses (or shows each
    one): whether the application takes each of the five presses of one run, as it takes five
    taps of five runs; then the same with a shorter `--every-ms`, down to where presses are lost.

### Calls this program never makes

(ACIB-3d, fix round 2.) Of the public interface of idevice 0.1.68, these calls restart, shut down,
put to sleep or into recovery a phone, unpair it or change its settings, install, upgrade or
remove an application or change its data, or change what the phone has mounted, holds on its
pasteboard or shows. **`acib` makes none of them**, in no command and under no flag. Each is named
by its type and its name, with its file under the library's `src/` and the line its function
starts at, and what it would do to the phone. Read for this list was the public interface of every
module the features `acib` turns on compile in (`core_device`, `core_device_proxy`, `dvt`,
`installation_proxy`, `mobile_image_mounter`, `rsd`, `springboardservices`, `tunnel_tcp_stack`,
`usbmuxd`, and what they bring in: the lockdown client, always built, the XPC client, the TCP
stack, the pairing record, the providers, the library's root; ACIB-TOUCH: `display_stream`, its
display service and its HID clients); of the modules under features it does not turn on, the
diagnostics relay and the restore service, which the reviews of #1849 named. No call of these
modules erases a phone.

**The whole phone.**

- `DiagnosticsRelayClient::restart` (`services/diagnostics_relay.rs` 187; the feature
  `diagnostics_relay`, off): it asks the diagnostics relay to restart the phone (`Restart`).
- `DiagnosticsRelayClient::shutdown` (207): it asks the diagnostics relay to shut the phone down
  (`Shutdown`).
- `DiagnosticsRelayClient::sleep` (227): it asks the diagnostics relay to put the phone to sleep
  (`Sleep`).
- `LockdownClient::enter_recovery` (`services/lockdown.rs` 568): it asks lockdown to put the phone
  into recovery mode (`EnterRecovery`).
- `RestoreServiceClient::enter_recovery` (`services/restore_service.rs` 39; the feature
  `restore_service`, off): it asks the restore service to put the phone into recovery mode
  (`recovery`).
- `RestoreServiceClient::reboot` (78): it asks the restore service to restart the phone (`reboot`).

**The pairing.**

- `LockdownClient::unpair` (`services/lockdown.rs` 207): it removes this computer's pairing from
  the phone (`Unpair`), so that the phone trusts this computer no more.
- `UsbmuxdConnection::delete_pair_record` (`usbmuxd/mod.rs` 344): it deletes the pairing record
  usbmuxd holds for the phone on this computer (`DeletePairRecord`).
- `UsbmuxdConnection::save_pair_record` (320): it replaces the pairing record usbmuxd holds for
  the phone on this computer with the one given (`SavePairRecord`).

**The phone's settings.**

- `LockdownClient::set_value` (`services/lockdown.rs` 135): it sets a value of the phone's
  lockdown domains (`SetValue`; the library's own example turns on debugging over Wi-Fi).
- `LockdownClient::remove_value` (168): it removes a value of the phone's lockdown domains
  (`RemoveValue`).
- `ConfigurationServiceClient::set_user_interface_style`
  (`services/core_device/configuration_service.rs` 88): it switches the phone between its light
  and dark appearance.
- `ConfigurationServiceClient::set_liquid_glass_opacity` (101): it sets the opacity of the
  system's glass material.
- `ConfigurationServiceClient::set_color_filter` (145): it turns the accessibility colour filter on
  or off.
- `ConfigurationServiceClient::set_device_text_size` (191): it sets the size of the phone's
  dynamic type.
- `ConfigurationServiceClient::set_reduce_motion` (210): it turns Reduce Motion on or off.
- `ConfigurationServiceClient::set_increase_contrast` (220): it turns Increase Contrast on or off.
- `ConfigurationServiceClient::set_show_borders` (239): it turns the overlay of layout borders on
  or off.
- `ConfigurationServiceClient::set_reduce_transparency` (258): it turns Reduce Transparency on or
  off.
- `SpringBoardServicesClient::set_icon_state` (`services/springboardservices.rs` 181): it replaces
  the layout of the phone's home screen (`setIconState`).
- `SpringBoardServicesClient::set_icon_state_with_version` (207): it replaces the layout of the
  home screen as `set_icon_state` does, in a format version given.
- `RestoreServiceClient::restore_lang` (`services/restore_service.rs` 212): it asks the restore
  service to set the phone's language to the one given (`restorelang`).

**Applications and their data.**

- `InstallationProxyClient::install` (`services/installation_proxy.rs` 131): it installs an
  application on the phone from a package put there before.
- `InstallationProxyClient::install_with_callback` (159): it installs an application as
  `install` does, reporting its progress.
- `InstallationProxyClient::upgrade` (198): it replaces an installed application by the one in a
  package put on the phone before.
- `InstallationProxyClient::upgrade_with_callback` (223): it replaces an application as `upgrade`
  does, reporting its progress.
- `InstallationProxyClient::uninstall` (262): it removes an application and its data from the
  phone.
- `InstallationProxyClient::uninstall_with_callback` (287): it removes an application and its
  data as `uninstall` does, reporting its progress.
- `AppServiceClient::uninstall_app` (`services/core_device/app_service.rs` 326): it removes an
  application and its data from the phone through CoreDevice
  (`com.apple.coredevice.feature.uninstallapp`).
- `FileServiceClient::propose_empty_file` (`services/core_device/file_service.rs` 188): it
  creates an empty file in the domain of its session, an application's data container among them.

**What the phone has mounted, holds or shows.**

- `ImageMounter::upload_image` (`services/mobile_image_mounter.rs` 116): it sends a disk image to
  the phone's image mounter.
- `ImageMounter::upload_image_with_progress` (141): it sends a disk image as `upload_image` does,
  reporting its progress.
- `ImageMounter::mount_image` (224): it mounts on the phone an image sent before (`MountImage`).
- `ImageMounter::unmount_image` (272): it unmounts an image from the phone (`UnmountImage`), the
  developer image among them.
- `ImageMounter::mount_developer` (442): it sends a developer disk image to the phone and mounts
  it.
- `ImageMounter::roll_personalization_nonce` (412): it makes the phone roll the nonce of its
  personalized images (`RollPersonalizationNonce`).
- `ImageMounter::roll_cryptex_nonce` (425): it makes the phone roll its cryptex nonce
  (`RollCryptexNonce`).
- `PasteboardServiceClient::set_text` (`services/core_device/pasteboard_service.rs` 318): it
  replaces what the phone's pasteboard holds with a text.
- `PasteboardServiceClient::set_image` (346): it replaces what the phone's pasteboard holds with
  an image.
- `OrientationServiceClient::rotate` (`services/core_device/orientation_service.rs` 90): it turns
  the phone's interface by 90 degrees.

**Hardware buttons, keys, scrolling, system gestures and raw reports (ACIB-TOUCH).** The HID
clients of the feature `display_stream`, in `services/core_device/hid.rs`; the whole Indigo client
(`com.apple.coredevice.hid.indigo`) is never opened, and a test fails on a source line that names
it.

- `IndigoHidClient::send_button` (549): it presses or lifts a hardware button by its usage: the
  power and lock buttons lock the phone; home, volume, mute and Siri among the others.
- `IndigoHidClient::send_keyboard` (578): it presses or lifts a key of a keyboard.
- `IndigoHidClient::send_digitizer` (601): the higher-level touch path; with an edge, one of the
  system's edge gestures.
- `IndigoHidClient::send_scroll` (640): it scrolls a digital crown or a dial.
- `IndigoHidClient::send_vendor_defined` (671): it sends a raw vendor-defined report.
- `UniversalHidServiceClient::send_report` (1091): it sends any raw report to any surface the phone
  lists, its buttons' among them.
- `UniversalHidServiceClient::send_digitizer` (1104): it sends the 19-byte gesture and pointer
  report.
- `UniversalHidServiceClient::create_main_keyboard` (1028): it registers a keyboard surface on the
  phone.
- `UniversalHidServiceClient::set_main_keyboard_usages` (1033): it sets the keys that keyboard
  holds pressed.
- `UniversalHidServiceClient::main_keyboard_key_down` (1043): it presses one key of it.
- `UniversalHidServiceClient::main_keyboard_key_up` (1058): it lifts one key of it.
- `UniversalHidServiceClient::reset_main_keyboard` (1074): it resets its keys.
- `UniversalHidServiceClient::remove_main_keyboard` (1083): it removes it from the phone.

The image mounter's four `mount_personalized` calls (467 to 621) are built only under the
library's feature `tss`, which `acib` does not turn on.

**Not in this list, and why.** `launch`, with or without `--relaunch` (the instruments server's
`launch_app`, its `KillExisting` false or true), and the kill requests of `stop` (`killPid:` in
each of its three ways, the way `library` the library's `kill_app`) are this program's commands,
each described in its own section above; (ACIB-APPSVC) so are the application service's
`launch_application` (with `terminateExisting` under `--relaunch`) and `send_signal`, of `launch`
and `stop` given `--via appservice` or (ACIB-DEFAULT) no `--via` ("The application service's way",
above). The library's other
calls that launch, end or signal one process (the process control's `disable_memory_limit`, the
debug server's packets, WebDriverAgent's `terminate_app`: listed under `stop`, above) are of the
kind of those two commands: whether one of them is ever built is decided with them, not here. Nor are the
library's general requests in it, which send whatever they are given (`Channel::call_method` and
`RemoteServerClient::call_method`, CoreDevice's `invoke` calls, lockdown's `start_service`, the XPC
client's `send_object`): `acib` uses some of them, and what it sends with each is written in its
command's section. (ACIB-TOUCH) Nor are the calls of the touch commands: the display service's
`start_media_stream` and `stop_media_stream` and the HID service's `send_multitouch`, each described
in "Touching the screen" above; the library's other touches (`tap`, `drag`, `multi_tap`,
`send_touchscreen`) and its `start_video_output` are of their kind and not called. A feature of
the library turned on later is read the same way, and its calls of these kinds are added here and
to the test.

**What holds it.** A test (`main.rs`,
`the_source_names_none_of_the_calls_this_program_never_makes`) reads every source file of `acib`
and fails when one names a call of this list: a method call (`.name(` or `.name::<`) or a path to
it whose segment before the name is a type's (`Type::name`, through an alias of the type or `Self`
too, or after generic arguments, `>::name`); lines that open with `//` are comments and are not
read, and a function of a module (`time::sleep`) is no such path. It fails, too, when this list
and the test's own do not name the same calls in the same order. The files it reads are listed in
it by their paths under `src/`, each with `include_str!`: a file added under `src/` fails the test,
named by its path, until it is added to that list, and a file of the list that is gone fails its
build. It is a tripwire for how a call is written, not a proof: what a general request carries no
name holds.

### What the application service does with a request: `probe` (ACIB-3b, second and third rounds)

`acib probe --device <n> [--wait-ms <ms>]`, read-only: in the tunnel of `services`, each of
seven ways in turn, each on a connection of its own to its service's port, each waited for
`--wait-ms` (1 to 120000, default 4000) and no later than the command's deadline (a way the
deadline leaves no time for answers `not_asked`, and the last one asked may be cut short by it:
seven ways of 4000 ms take at most 28000 ms, within the default 30000 ms when the steps before
them take less than 2000 ms; with a longer `--wait-ms`, give `--timeout-ms` seven times it and
some seconds more). Nothing on the phone changes: two ways ask nothing, the others ask for a
list of applications or of processes. (ACIB-3c) Only `probe` asks the application service:
`running`, `launch` and `stop` ask it nothing (above); (ACIB-APPSVC) but `launch` and `stop` given
`--via appservice` or (ACIB-DEFAULT) no `--via`, which ask it to launch and to signal ("The
application service's way", above).

**The list of applications it asks for.** The service's list of applications is asked for by
five flags, one per category of application. The library (idevice 0.1.68, `list_apps`) names
them by the request's keys, `includeAppClips`, `includeRemovableApps`, `includeHiddenApps`,
`includeInternalApps` and `includeDefaultApps`, and documents none of them: what each category
holds is read from the key's name alone. Three are asked for: the removable applications (by the
name, those a person can remove), the default ones (those the phone comes with) and the hidden
ones; App Clips and internal applications are not, to ask the phone for less. Beside the five,
the library puts three keys of its own into the request, each `false`:
`includeAppGroupIdentifiers`, `includeContainerPaths` and `requireContainerAccess` (idevice
0.1.68, `app_list_options` in `services/core_device/app_service.rs`, whose comment says the
phone's decoder refuses a request without them). The library offers two ways to ask for the list:
its `list_apps` (the feature `listapps`, protocol version 0, its answer read on the reply
channel) and its `stream_apps` (`services/core_device/mod.rs` 109-159: the feature
`streamapplist`, protocol version 2, the CoreDevice version 629.3, a device identifier and an
invocation identifier that are random UUIDs made for the request, and as input the flags above
beside a stream proxy naming a side channel, a random UUID too; its answers read on the root
channel, a batch of entries at a time until the stream's end). The library's `stream_apps` hands
the entries as a `futures` stream, which `acib` cannot read without a crate of its own, so
`acib` makes that request itself, member for member, and sends it through the library's
RemoteXPC client; a message that names the stream's error, or the service's error in place of a
status, is `device_refused`, and an entry without a bundle identifier or a path is
`answer_unreadable` for the whole list. Of each entry nothing is kept: the way answers their
count. `acib services --service com.apple.coredevice.appservice` tells which features the phone
names.

The ways, in this order:

- `listen_screen_capture`: CoreDevice's screen capture service, which answers on the phone, the
  library's RemoteXPC handshake on it, and nothing asked: what a service that answers sends
  unasked.
- `listen`: the application service, the same handshake, nothing asked: what it sends unasked,
  its answers to the handshake among it. The five ways after it count the messages beyond it.
- `list_apps`: the library's `list_apps` with the flags above: the feature `listapps`, protocol
  version 0, the answer read on the reply channel (stream 3).
- `stream_apps`: the streamed list, as above: the feature `streamapplist`, protocol version 2, a
  side channel, the answer read on the root channel (stream 1) to the stream's end, on a
  connection of its own (the connections of the ways before it are dropped when their waits end;
  whether the library's TCP stack then closes them toward the phone has not been read).
- `list_processes`: the library's `list_processes`: the feature `listprocesses`, protocol
  version 0, the reply channel.
- `list_apps_action` (third round): the list of applications in the form of the request the
  phone answers for a screenshot. The library sends the screenshot's request through its
  CoreDevice client's `invoke_with_plist_action` (idevice 0.1.68,
  `services/core_device/screencaptureservices.rs` 59-66), which puts beside the feature an
  action identifier (`CoreDevice.actionIdentifier`) and sends protocol version 2 in place of 0
  (`services/core_device/mod.rs` 68-82, 161-205: one envelope, these two members apart). That
  client is public, so `acib` opens it on the application service's port (its RemoteXPC
  handshake, as every CoreDevice client of the library does) and sends through it the feature
  `com.apple.coredevice.feature.listapps`, the flags of `list_apps` (above) as input, and the
  action the screenshot's pair gives by its rule: its feature
  `com.apple.coredevice.feature.capturescreenshot` and its action
  `com.apple.coredevice.action.capturescreenshot` share the name after the prefix, so the action
  for `…feature.listapps` is `com.apple.coredevice.action.listapps`. The library documents no
  such rule: it is the screenshot's one pair, and the library's one other pair of a feature and
  an action, the location service's (`services/core_device/location_service.rs` 46-53: feature
  `…feature.simulatelocation`, action `…action.availablelocationscenarios`), does not follow
  it; whether the phone knows this action is what the way tells. The answer is read on the
  reply channel; `answered` when the service's output is a list, as the library's `list_apps`
  reads its output (`entries`, its count), and `failed` with `answer_unreadable` when it is of
  another shape.
- `list_processes_action` (third round): the list of processes the same way: the feature
  `com.apple.coredevice.feature.listprocesses`, an empty input (as `list_processes` sends), the
  action `com.apple.coredevice.action.listprocesses`; `answered` when the output's
  `processTokens` is a list, as `list_processes` reads it (`entries`, its count).

The line names `wait_ms` and, in `ways`, per way: `way`, `outcome`, `error_kind` (where the
library gave an error, one of: `device_refused`, the service answered with its error in place of
an output; `answer_unreadable`, what the phone sent is in a shape the library does not read, the
service's answer or an HTTP/2 frame of it; `connection_failed`, the connection under the exchange
failed; `xpc_failed`, the XPC layer over the connection failed otherwise; `other`, any other
error of the library; its text is never shown: the library hands the service's refusal as the
text of its error dictionary, which can name other applications), `entries` (the count of the
list's entries, when one was answered; nothing of an entry), `ms` (from the way's connection on)
and `phone_sent`: what the phone sent on that connection, as far as the library read it, counted
by `acib`'s own reading of the bytes as they pass (no byte is changed): `bytes`, `closed` (a
read found the connection ended), `read_failed`, `frames` (the HTTP/2 frames by type:
`settings`, `window_update`, `headers`, `data`, `rst_stream`, `goaway` and `other`, a type the
library fails on), for the root channel (`root`) and the reply channel (`reply`) the XPC
messages by what the library does with them (`content`, a body it returns; `empty`, an empty
dictionary, and `bodyless`, no body at all, both of which it skips; `unreadable`;
`replies_without_body`, the skipped ones flagged as a reply; `pending_bytes`, a message not
whole yet), `other_stream_bytes` and `pending_frame_bytes` (a frame not whole yet). The library
reads only while it waits for an answer, so everything the phone sent on the connection until
the way ended is counted. Only counts and words: no identifier of the phone, nothing of any
application, no content of a message. The words of `outcome`, one cause each:

- `answered`: the library returned what the way asks for (for a `listen`: a message with a body
  the phone sent unasked; for an action way, an output of the shape above).
- `refused`: the service answered with its error in place of an output.
- `failed`: the library returned another error, or (an action way) the output is of another
  shape, with its `error_kind`; the phone did not end the connection.
- `connection_closed`: the phone ended the connection or reset a stream (a read found its end,
  a GOAWAY or a RST_STREAM frame), with the `error_kind` the library made of it (the library's
  own kind: `answer_unreadable` for a read that found the end, as it reports the end as an
  unexpected response, `xpc/http2/mod.rs` 70-73; `xpc_failed` for a GOAWAY or a reset;
  `phone_sent` tells which).
- When the wait passed before the library returned, from what the phone sent, in this order:
  `answer_on_other_channel` (beyond `listen`, a message with a body came on the channel the way
  does not read), `answer_incomplete` (a frame or a message was started and is not whole, or
  messages with a body came on the channel read without the library returning, as a streamed
  list without its end), `answer_without_body` (beyond `listen`, a message flagged as a reply
  came on the channel read with an empty dictionary or no body, which the library skips),
  `silent` (not one byte, not even HTTP/2 settings) and `no_answer` (bytes, but none of these).
  **Of a `listen` way**, which asks nothing and has nothing to count beyond,
  `answer_without_body` names the phone's reply to the handshake (the library's handshake
  sends messages without a body or with an empty dictionary on both channels, `xpc/mod.rs`
  50-85, and a message flagged as a reply and without a body that the phone sends after it is
  its answer to them), not an answer to a request; the ways after `listen` count only what came
  beyond it.
- `service_not_listed` (only the screen capture service can be missing: without the
  application service the probe answers `service_not_listed` itself), `service_unreachable` and
  `handshake_failed` (the connection, or the library's handshake on it, failed, with its
  `error_kind`), and `not_asked`.

The problem words: `command_line_invalid`, `async_runtime_failed`, `deadline_passed`,
`usbmuxd_unreachable`, `usbmuxd_list_failed`, `device_not_listed`, `lockdown_unreachable`,
`lockdown_read_failed`, `lockdown_value_unexpected`, `pair_record_unreadable`, `not_paired`,
`session_refused`, `service_refused`, `service_unreachable`, `tunnel_failed`,
`rsd_unreachable`, `rsd_handshake_failed`, `apps_lookup_failed`, `too_many_matching`,
`out_exists`, `out_unwritable`, `out_write_failed`, `service_not_listed`,
`service_handshake_failed`, `channel_refused`, `screenshot_failed`, `picture_header_truncated`,
`picture_header_unknown`, `key_salt_unusable`, `binding_salt_unusable`, `device_key_unknown`,
`orientation_failed`, `application_lookup_failed`, `process_list_failed`,
`bundle_path_unreadable`, `process_paths_unreadable`, `application_entry_ambiguous`,
`launch_failed`, `still_running`, `not_installed`, `stream_start_failed`,
`stream_start_unanswered`, `no_time_left`, `hid_surfaces_failed`, `touchscreen_not_listed`,
`release_all_failed`, `touch_send_failed`, `gesture_deadline_reached`, `release_failed`,
`stream_stop_failed`, `stream_stop_unanswered`, `orientation_unknown`,
`notifications_enable_failed`, `notifications_read_failed`, `state_not_heard`,
`state_unrecognized`, `stream_not_on`, `usb_device_missing`, `usb_device_ambiguous`,
`stream_occupied`, `stream_status_unknown`, `stream_activity_unconfirmed`, `stream_ownership_unconfirmed`,
`stream_idle_unconfirmed`, `video_evidence_incomplete`, `video_decode_failed`. The error kinds:
`device_refused`, `answer_unreadable`, `connection_failed`, `xpc_failed`, `other` (each named,
with its cause, where `probe`'s ways and `running`, `launch` and `stop` are described above; of
the touch commands, `device_refused` is the display service's or the HID service's own refusal,
and a socket of the stream that could not be made is `connection_failed`).
(Fix round 1) The words of `reply_failure`, beside a kill request of `stop` whose answer could not
be waited for to its end: `reader_stopped`, `channel_cancelled`, `other` (above). (ACIB-APPSVC)
The way of `launch` and `stop`: `appservice` (ACIB-DEFAULT: the default of both since 0.12.132;
and `launch`'s `instruments`, its default up to 0.12.131); the words of
`--signal`: `kill`, `term`; the replies to the application service's signal: `answered`,
`not_in_time`, `not_sent` (above). No problem word or error kind is added.

**A locked phone.** Nothing read-only that `acib` can ask tells whether the phone is locked:
the library maps a lockdown refusal `DeviceLocked` to an error of its own (idevice 0.1.68,
`lib.rs` 935-944) but names no request a locked phone refuses; none of its clients `acib` builds
with (the lockdown values, the image mounter, the installation proxy, SpringBoard services, the
instruments server's device information and notifications, the CoreDevice services) reads a
lock state, and its lockdown client speaks of a locked phone only for the escrow bag a
service's session may present to open data protection (`services/lockdown.rs` 348-356), which
starts a service and asks nothing of the lock. Apple's public developer documentation read for
this names no such query either. So `probe` does not tell a locked phone from an unlocked one:
running it once with the phone locked and once unlocked is what tells whether the lock matters.

Not in this version: a sure answer to which application is in front (the library offers no
request that asks it: its lists of applications and processes carry no mark of the application in
front; ACIB-FRONT: `front` reads what agrees with it, and `app-state-probe` what the application
state notifications give, whose source does not show whether turning them on brings an account
of the present; ACIB-FRONT2: `front` reads the application's own notification too, which tells
`Suspended` apart, and a view over the application is not known to: "Is it in front", above),
keys and text (ACIB-TOUCH: touches are in it), pairing, mounting an image, output of pictures
from the screen's media stream, and a mode that
stays up between requests.

## Clean room

`acib` is built on the MIT-licensed Rust library `idevice` (pinned to one exact version in
`Cargo.toml`), which the owner allowed as a dependency (board #479), and on public
documentation. The optional in-memory decode uses the unmodified `rust_h265` 0.5.0 crate
under MIT ([notices](../../distribution/windows/acib-third-party-notices.md)). No other
project's executable is used. (ACIB-3c) Which way `running`, `launch` and `stop` take, what they send and how
they read the answers were derived from nothing but the library's own source and Apple's public
documentation. (ACIB-3d) The ways of `stop`, and the reading of what the phone showed, were
derived from the library's own source (0.1.68, and its repository's main branch for comparison),
the source of its own MIT-licensed TCP stack (`jktcp` 0.1.8, which the library uses for the
tunnel) and nothing else. (Fix round 1) The reading of the library's errors, the pairing of the
answers by their numbers and the list of the library's other ways to end or signal a process were
derived from the library's own source (0.1.68) and nothing else. (ACIB-TOUCH) The touch commands,
the stream and the probe of the display and HID services were derived from the library's own
source (0.1.68, `services/core_device/hid.rs` and `services/core_device/display_stream/`), its own
MIT-licensed examples (`tools/src/hid.rs`, `tools/src/coredevice_stream.rs`, at its tag `v0.1.68`),
the UDP sockets of `jktcp` 0.1.8 (`handle.rs`) and nothing else; no copyleft project's code was
read. (ACIB-FRONT) `front`, `release` and `app-state-probe` were derived from the library's own
source (0.1.68: `services/dvt/notifications.rs`, `services/dvt/remote_server.rs`,
`services/core_device/display_stream/client.rs`), its own MIT-licensed example
(`tools/src/notifications.rs`, at its tag `v0.1.68`) and this program's own commands, and nothing
else. (ACIB-FRONT2) `front`'s reading of the notifications is `app-state-probe`'s own code and what
it showed on a phone, and nothing else. (ACIB-APPSVC) `launch --via appservice` and `stop --via
appservice`, and the members of what they send, were derived from the library's own source (0.1.68:
`services/core_device/app_service.rs` and `services/core_device/mod.rs`), the coordinator's ruling
on the member the library fixes, and nothing else. (ACIB-DEFAULT) Their being the default of
`launch` and `stop` adds no request: a command line without `--via` sends what `--via appservice`
sends. USB-only observations use this bridge's commands and status shapes and idevice 0.1.68's
`usbmuxd` and `services/core_device/display_stream` clients, negotiation, RTP and HEVC framing.
