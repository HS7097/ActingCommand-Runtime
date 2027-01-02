# NOTICE.md

ActingCommand Runtime is licensed under `AGPL-3.0-only` (see [LICENSE](./LICENSE)). State as of 2027-01-02.

This repository holds the resident Runtime, its command line and tools, and its local MCP server.

No source code of another automation project is in this repository. Where the Runtime follows a format or a protocol another project published (the task format of MaaAssistantArknights, the minitouch protocol), the implementation is its own. The source files adapted from another project, the third-party binary in the repository and the components the release artifacts carry are listed below. The upstream license matrix of the whole family is in the umbrella repository's [LICENSE_POLICY.md](https://github.com/HS7097/ActingCommand/blob/main/LICENSE_POLICY.md).

## License files in the release packages

Since 0.12.205 the Runtime artifact and the Tools artifact each carry, listed in their `BUILD-MANIFEST.json`:

- `LICENSE`: this repository's, unchanged.
- `THIRD-PARTY-NOTICES.txt`, which the Windows build writes for that artifact (`scripts/windows-tools/Write-ThirdPartyNotices.ps1`): for each of its programs every crates.io package the program is built from, with its version and declared license (from `cargo tree`, with the package selection of the build itself); the other third-party parts the programs carry (the Rust standard library, the scrcpy server, OpenH264 and the adapted source below); and the text of each license, read from the package's own source. It also says where the source of this project is.

`distribution/windows/third-party-notices.json` declares the programs, those other parts, and the packages that publish no license text in their crates.io package: `idevice`, `ns-keyed-archive`, `openh264`, `openh264-sys2`, `plist-macro`, `profiling`, `profiling-procmacros`, `realfft`, `simd_helpers` and `zune-inflate`. For these the file gives the standard text of the license they declare, the copyright line their upstream states, copied word for word with where it was read, or that upstream states none (`ns-keyed-archive`, `openh264`, `openh264-sys2` and `plist-macro`), and their authors and repository from their manifests. Nothing is downloaded for these files. A build, a pull request's too, fails when a package holds no license text and is not declared there at its version, when its copyright line is not declared, when a declared part has no text or comes with no program, when either artifact lacks one of the two files, or when a program is not named in them.

The standard texts are `distribution/windows/license-texts/Apache-2.0.txt`, `BSD-2-Clause.txt` and `MIT.txt`, from https://github.com/spdx/license-list-data at the tag `v3.29.0` (`text/`), read on 2027-01-02. `Apache-2.0.txt` is unchanged; the other two leave out the one line their templates hold for a copyright (`Copyright (c) <year> ...`), and a build fails when a text there holds such a line.

## Source code adapted from other projects

### codex-goal-lifecycle

- Source project: `HS7097/codex-goal-lifecycle`, commit `c9538cc5`, `scripts/runtime/src/bridge/claude.rs` and `scripts/runtime/src/bridge/security.rs` (AGT-T1); `scripts/runtime/src/desktop.rs` and `scripts/runtime/src/relay.rs` (AGT-T2); `scripts/runtime/src/dsh_notify.rs`, `scripts/runtime/src/dsh_notify.mjs` and `scripts/runtime/src/bridge/dsh.rs` (AGT-T3); `scripts/runtime/src/bridge/claude.rs`, `scripts/runtime/src/bridge/user_input/claude_desktop.rs` and `scripts/runtime/src/bridge/user_input/ClaudeDesktopInput.cs` (AGT-T1b).
- License: MIT, `Copyright (c) 2026 HS7097`.
- License text: `crates/agent-forward/LICENSE-codex-goal-lifecycle.txt`; each adapted file says so at its top. `actinglab agent notice` prints it, and `THIRD-PARTY-NOTICES.txt` of both release artifacts carries it.
- Local destination: `crates/agent-forward/src/claude.rs`, `dpapi.rs`, `ancestor.rs` (AGT-T1); `crates/agent-forward/src/codex/client.rs`, `codex/state.rs`, `codex/request.rs` (AGT-T2); `crates/agent-forward/src/dsh.rs` and `dsh_notify.mjs` (AGT-T3); `crates/agent-forward/src/claude/restore.rs` and `claude/ClaudeDesktopWake.cs` (AGT-T1b).
- Purpose: the method of writing a short message to a Claude Code session's local inbox, the DPAPI protection of that session's token and the process ancestry and user checks (Workflow #432 AGT-T1); the method of handing a short message to a Codex task through the Codex desktop's local IPC, as a turn's start or a steer, with its one fallback after an ended turn (AGT-T2); the method of submitting one prompt to a DSH session and reading it back from its durable log (AGT-T3); the method of bringing a stopped Claude Code session's conversation up in Claude Desktop before a message, with no input typed (AGT-T1b; all in `contracts/agent-forward.md`). The sentence above about the split stays true: this was copied later, under this notice.
- Modification summary (AGT-T2): the asynchronous code is rewritten as synchronous code on the crate's own overlapped pipe client; the rollout files, the opening of a task and the source's own locks and logs are left out; errors become the crate's neutral delivery outcomes.
- Modification summary (AGT-T3): the Rust is rewritten without async; `dsh_notify.mjs` is copied without its `observe` mode and is embedded in the binaries as the DSH helper they run with Node.
- Modification summary (AGT-T1b): the Rust is rewritten without async; `ClaudeDesktopInput.cs` keeps only its wake path, as `ClaudeDesktopWake.cs`, and everything that writes into the prompt or invokes its button is removed; no window and several windows answer `queued` with a word instead of failing; the source's own UI lock and private-folder ACL are left out; a message restores at most once, and a session whose restore got no registration is not restored again until it registers; errors become the crate's neutral delivery outcomes.

## Included external tool binaries

### MaaTouch

- Source project: `MaaAssistantArknights/MaaTouch`
- Source URL: https://github.com/MaaAssistantArknights/MaaTouch
- Source path reviewed locally through BAAH release `DATA/touch.zip` and the upstream `MaaTouch` repository.
- Identity of the committed file (checked 2026-11-12): 13775 bytes, git blob `e164cdb89963d21fb08defb35f9759760eeb1944`, the same blob as `bin/MaaTouch/maatouch` in LmeSzinc/AzurLaneAutoScript and in wess09/AzurPilot, which carry the same MaaTouch build.
- Local destination: `external-tools/maatouch/maatouch`
- License: Apache-2.0
- License text: `external-tools/maatouch/LICENSE`
- Attribution: MaaTouch is maintained by the `MaaAssistantArknights/MaaTouch` upstream project and contributors. The upstream repository and the reviewed `touch.zip/LICENSE.txt` do not provide a separate filled copyright notice beyond the Apache-2.0 license text.
- Purpose: MaaTouch/minitouch-compatible input backend binary used by `MaaTouchBackend`.
- Notes: included after license review by project owner instruction. Runtime touch input prefers ActingCommand's `MaaTouchBackend`; P6.5-A1 adds a public-protocol `adb shell input` fallback implemented in clean-room Rust without adding another external binary.

### minitouch

- Source project: `openstf/minitouch`
- Source URL: https://github.com/openstf/minitouch
- License URL reviewed: https://github.com/openstf/minitouch/blob/master/LICENSE
- License: Apache-2.0
- Copyright notice in upstream license: `Copyright © CyberAgent, Inc. All Rights Reserved.`
- Local destination: none in this repository.
- Purpose: optional local-only minitouch binary path for `MinitouchBackend`.
- Notes: P6.5-A1.1 implements the public minitouch text protocol in clean-room Rust and does not vendor or commit a minitouch binary. Operators must provide a local binary path when using this backend.

## Redistributed in release artifacts, not committed

### Android SDK Platform-Tools 37.0.1

- Upstream: Android SDK Platform-Tools by Google, version 37.0.1 (`adb version` reports `Version 37.0.1-15733141`).
- Source URL: https://dl.google.com/android/repository/platform-tools_r37.0.1-win.zip (the official versioned URL; no other source, no self-hosting).
- Verification: every Windows exact-SHA build downloads the archive and fails unless it has the size (8044989 bytes) and SHA-1 (`e03e78b1d80b396f1c3358e31251cb31740e1110`) that Google publishes in its repository XML, the pinned SHA-256 (`45f4d63113e895ebde0c90f194099a4676b6ac653bd28d54314a9e022bbc1a99`), and each shipped file its pinned size and SHA-256. The pin and its provenance are `components."platform-tools-37.0.1"` in `scripts/windows-tools/windows-tool-sources.v1.json`.
- Distributed files: `platform-tools/adb.exe`, `platform-tools/AdbWinApi.dll`, `platform-tools/AdbWinUsbApi.dll`, `platform-tools/NOTICE.txt` and `platform-tools/source.properties`, in the Tools release artifact (`actingcommand-tools-<sha>`) only; acsetup installs them under `<install root>\tools\platform-tools\`. Nothing of it is committed to this repository. The archive's other files are not distributed.
- License and notices: `NOTICE.txt` (it begins with the Apache License) and `source.properties` ship unchanged in the same `platform-tools` directory as the binaries.
- Redistribution: redistributed by the owner's decision (Workflow #337, 2026-10-03). Android SDK License section 3.4 forbids copying or redistributing the SDK except where a third-party license requires otherwise; section 3.5 places components released under an open-source license only under that license. This records the owner's decision; it is not a legal opinion.
- Purpose: the adb `actingd` uses by default from an install root (see `external-tools/NOTICE.md`, "ADB version boundary").

## Embedded in the executables, not committed

Both parts below come in through the device library `crates/device`. `actingcommand-actingd.exe` in the Runtime artifact is built from it, and so are programs of the Tools artifact, `actinglab.exe` and `actingcommand-adb-guard.exe` among them; each artifact's `THIRD-PARTY-NOTICES.txt` names every such program.

### scrcpy server 5.0.1

- Upstream: the scrcpy server by Genymobile and Romain Vimont, release v5.0.1 (`Copyright (C) 2018 Genymobile`, `Copyright (C) 2018-2026 Romain Vimont`).
- Source URL: https://github.com/Genymobile/scrcpy/releases/download/v5.0.1/scrcpy-server-v5.0.1 (the official versioned release asset; no other source).
- Verification: the Windows exact-SHA build downloads the asset and fails unless it has the pinned size (733930 bytes) and the official SHA-256 (`764eb6f79811d5211fe9df341120882ba9994c7a61b897d7bf3fb662e53bc536`, published as `PREBUILT_SERVER_SHA256` in the release's `install_release.sh` and reported by GitHub for the asset). `crates/device/build.rs` checks the same pin again and embeds the file; the device crate checks the embedded bytes against the pin before every push to a device. The pin is `components."scrcpy-server-5.0.1"` in `scripts/windows-tools/windows-tool-sources.v1.json`. Nothing of it is committed to this repository.
- License: Apache-2.0 (https://github.com/Genymobile/scrcpy/blob/v5.0.1/LICENSE). `THIRD-PARTY-NOTICES.txt` of both artifacts carries the notice and the license text; the Runtime artifact's `RELEASE-NOTES.md` carries the notice too.
- Redistribution: bundled with the Runtime by the owner's decision (#402 ruling, 2026-10-13). This records the owner's decision; it is not a legal opinion.
- Purpose: the `scrcpy` capture backend, selected explicitly on a handset or an emulator (#402 RD-3). The Runtime pushes it to the device's `/data/local/tmp` and starts it with its audio channel off, its control channel open for one message only (the video reset sent when capture meets a still screen; it sends no input), and no option that changes a device setting; the server deletes the pushed file itself; it never runs on this machine.

### OpenH264 (compiled from source)

- Upstream: Cisco's OpenH264 (`Copyright (c) 2013, Cisco Systems`), at commit `4a2615fac570c6ca1ed4f157b9fdab9466edfd80` of https://github.com/cisco/openh264 as bundled by the `openh264-sys2` 0.9.8 crate, with the Rust wrapper `openh264` 0.9.8 (https://github.com/ralfbiedert/openh264-rs, Ralf Biedert and contributors).
- Crate checksums (crates.io SHA-256, also in `Cargo.lock`): `openh264` 0.9.8 `fcc9071a0b5f9c501ddd01066c2600d922cc799dc450a52975222bcda7755a08`; `openh264-sys2` 0.9.8 `6ada29a4cadc13d4d326737af87c13e224210d7d99fe47594e9f3f9b0102fd70`.
- License: BSD-2-Clause (OpenH264, `openh264` and `openh264-sys2`). `THIRD-PARTY-NOTICES.txt` of both artifacts carries OpenH264's own license file (`upstream/LICENSE` of `openh264-sys2`); the Runtime artifact's `RELEASE-NOTES.md` reproduces the notice and conditions too.
- Build: the crates' default `source` feature compiles the bundled C++ source with the MSVC toolchain into the programs built from `crates/device`; no prebuilt OpenH264 binary is downloaded or loaded. Built from source, it does not carry the patent licence Cisco attaches to its own binaries.
- Purpose: decoding the scrcpy server's H.264 stream (only H.264 is used).

## Reviewed but not bundled OCR/NN dependencies

### FastDeploy / PPOCR

- Intended role: R1 OCR backend behind `crates/vision-ffi`.
- Local destination: none in this repository.
- Current status (Workflow #360): `actingcommand-actingd.exe` links the ActingCommand-owned `providers/ppocr-onnx-json` engine in-process. It loads ONNX Runtime from the vision root's `ort\` folder and PP-OCR models from model folders (`contracts/vision-model-folders.md`) on first use. No provider DLL is built or shipped, and no FastDeploy or upstream source is bundled or redistributed. No PPOCR model or dictionary is committed to this repository or carried by the Runtime and Tools artifacts; the PP-OCRv6 medium detector, recognizer and dictionary that the Windows installation package carries by the owner's decision (Workflow #441) are listed under ONNXRuntime, "Release boundary".
- Model folder boundary: `apps/vision-provider-check --models-root <dir> [--hash]` lists model folders and computes content identities as metadata only; it loads no model and does not add redistribution rights.
- Provider startup boundary: `apps/vision-provider-check --state-root <runtime-state>` reads the Runtime ledger through B; actual startup facts do not grant redistribution rights.
- License check: FastDeploy repository `LICENSE` was verified through GitHub API on 2026-07-02 as Apache-2.0. PaddleOCR repository `LICENSE` was verified through GitHub API on 2026-07-02 as Apache-2.0.
- MAA release audit: `benchmarks/reports/2026-07-02-r1-maa-ocr-artifact-audit.md` records a local-only inspection of `MaaAssistantArknights/MaaAssistantArknights` release `v6.13.0` asset `MAA-v6.13.0-win-x64.zip`. The inspected artifact set includes `fastdeploy_ppocr_maa.dll`, `MaaCore.dll`, PaddleOCR/PaddleCharOCR ONNX model files, and dictionaries. These files remain ignored under `target/` and are not bundled here.
- Provider export audit: `benchmarks/reports/2026-07-02-r1-maa-provider-export-audit.md` records that the audited `fastdeploy_ppocr_maa.dll` does not export the ActingCommand OCR provider ABI and that `MaaCore.dll` exposes MAA assistant/task-level APIs instead of direct frame-to-OCR provider symbols. These findings do not add redistribution rights or copy any DLL into this repository.
- PPOCR ONNX ROI provider smoke: `benchmarks/reports/2026-07-02-r1-ppocr-onnx-roi-smoke.md` records a local-only real ROI OCR smoke using the Runtime-owned source-only `providers/ppocr-onnx-json` provider, ignored ONNXRuntime runtime DLL, and ignored MAA release PaddleCharOCR ONNX/dictionary artifacts.
- PPOCR ONNX full-frame provider smoke: `benchmarks/reports/2026-07-02-r1-ppocr-onnx-full-frame-smoke.md` records a local-only real full-frame OCR smoke using the Runtime-owned source-only `providers/ppocr-onnx-json` provider, ignored ONNXRuntime runtime DLL, ignored MAA release PaddleCharOCR detector/recognizer ONNX models, and ignored dictionary. The provider source is committed, but the provider DLL, runtime DLL, OCR models, and dictionary are not bundled here.
- Artifact contract status: the contract exists. No FastDeploy, PPOCR, OCR model, OCR data or upstream OCR source file is copied into this repository or carried by the Runtime and Tools artifacts; the OCR model and dictionary files the Windows installation package redistributes by the owner's decision (Workflow #441) are listed under ONNXRuntime, "Release boundary".
- Release boundary: before any release bundles these artifacts, update this NOTICE with the exact upstream project URLs, license texts, model/data terms, dictionary terms, copied artifact paths, third-party notices, binary provenance, and redistribution obligations.

### ONNXRuntime

- Intended role: the runtime of the in-process OCR and NN engine behind `crates/vision-ffi`.
- Local destination: `providers/ppocr-onnx-json` contains the ActingCommand-owned Rust engine source for OCR and NN (Workflow #360; the former `providers/onnxruntime-json` crate is removed). No ONNXRuntime runtime binary or model is bundled.
- Current status: NN classification models run in the same in-process engine and ONNX Runtime environment as OCR, with CPU or CUDA as the configuration's `vision` section selects; under `directml` a classifier runs on the CPU.
- Engine implementation: the Rust `ort` wrapper with default features disabled and dynamic runtime loading (features `api-24`, `load-dynamic` and `std`). It does not enable `download-binaries` or `copy-dylibs`. For a `directml` section the engine registers ONNX Runtime's DirectML execution provider in its DirectML OCR sessions (`contracts/vision-model-folders.md`, "DirectML runtime").
- Rust dependency license check: `ort` 2.0.0-rc.12 and `ort-sys` 2.0.0-rc.12 were checked through `cargo info` on 2026-07-02 and report `MIT OR Apache-2.0`.
- Model folder boundary: `apps/vision-provider-check --models-root <dir> [--hash]` lists model folders and computes content identities as metadata only; it loads no model and does not add redistribution rights.
- Provider startup boundary: `apps/vision-provider-check --state-root <runtime-state>` reads the Runtime ledger through B; actual startup facts do not grant redistribution rights.
- License check: ONNX Runtime repository `LICENSE` was verified through GitHub API on 2026-07-02 as MIT.
- Artifact contract status: the contract exists, and the source-only provider crate exists. A local-only R3 NN smoke was run on 2026-07-02 using ignored local artifacts: ONNXRuntime release `v1.24.4` CPU x64 asset `onnxruntime-win-x64-1.24.4.zip`, ONNX Models SqueezeNet `Opset16` model `Computer_Vision/squeezenet1_0_Opset16_torch_hub/squeezenet1_0_Opset16.onnx`, and local smoke labels. The smoke produced real ONNXRuntime JSON output through `ac_onnxruntime_classify_json`; these binaries/models/labels are not copied or redistributed in this repository.
- Release boundary: the configuration's `vision` section selects the execution provider `cpu`, `cuda` or, since Runtime 0.12.44 (`actingd-config` revision 27, Workflow #407 GPU-1), `directml` (`contracts/vision-model-folders.md`, "DirectML runtime"). The Runtime artifact (`actingcommand-runtime-<sha>`) and the Tools artifact (`actingcommand-tools-<sha>`) carry neither ONNX Runtime, DirectML nor models. The Windows installation package (the complete, offline package the graphical installer installs from), assembled and published outside this repository, in the umbrella repository, carries the files below by the owner's decision (Workflow #441, 2026-11-13), each with its license files; its own notices are kept where it is published. The pins, their sources and the decision are the components `onnxruntime-directml-1.24.4`, `directml-1.15.4` and `ppocrv6-medium-onnx` of `scripts/windows-tools/windows-tool-sources.v1.json` (each `license.redistribution_note`). This records the owner's decision; it is not a legal opinion.
  - `onnxruntime.dll` (17,328,152 bytes, SHA-256 `e7eedec6a6f26dc39dc948276a75ef6d2bee3fff944d874ceed0bbd3b97bff40`) and `onnxruntime_providers_shared.dll` (22,040 bytes, SHA-256 `265c8daf29637cb259cac8be9f08f2cd45f3883f0f0e4949cbfddd5b4cbec3b6`): `runtimes/win-x64/native/` of the NuGet package `Microsoft.ML.OnnxRuntime.DirectML` 1.24.4, ONNX Runtime's DirectML build. License: MIT (https://github.com/microsoft/onnxruntime/blob/v1.24.4/LICENSE), with the package's `LICENSE` and `ThirdPartyNotices.txt`.
  - `DirectML.dll` (18,527,776 bytes, SHA-256 `9c9e6d822561c6c41b90e6994b3e8857cf1d66dbfb1e0c4c799c7c89b4e92da1`): `bin/x64-win/` of the NuGet package `Microsoft.AI.DirectML` 1.15.4. License: Microsoft's DirectML license terms (https://www.nuget.org/packages/Microsoft.AI.DirectML/1.15.4/License), not the project's own licenses, with the package's `LICENSE.txt`, `LICENSE-CODE.txt` and `ThirdPartyNotices.txt`. As that NuGet license page summarises the terms, this redistribution must be within the application, for use on Windows, and never stand-alone.
  - the PP-OCRv6 medium detector (62,032,837 bytes, SHA-256 `eb13b44b25bb36f89528b68720af8a61d9cf381176107f465db1757b65d086e1`) and recognizer (76,554,979 bytes, SHA-256 `9c09abf0957f7968c7586464b7397b84ad2387a0497a351af40e9acc71b673ba`), each `inference.onnx` of the Hugging Face repositories `PaddlePaddle/PP-OCRv6_medium_det_onnx` and `PaddlePaddle/PP-OCRv6_medium_rec_onnx` at their pinned revisions, and the dictionary `ppocrv6_dict.txt` (74,947 bytes, SHA-256 `b5f2bfe2bdd9448429e3e82b51c789775d9b42f2403d082b00662eb77e401c5d`) of PaddleOCR v3.7.0. License: Apache-2.0, with PaddleOCR's `LICENSE` (https://github.com/PaddlePaddle/PaddleOCR/blob/v3.7.0/LICENSE). `contracts/vision-model-folders.md` pins the sizes and SHA-256 of the three runtime files above and of none of these three; theirs are the registry's.

## Images and fonts of the documentation

The repository holds no font file. The diagrams in `docs/assets/readme/*.svg` only name fonts the reader's system may have (Segoe UI, Microsoft YaHei, PingFang SC, Noto Sans CJK SC).

The 15 images are used by the README and reference pages only; no release artifact carries them:

- the program icon `docs/assets/readme/actingcommand-icon.png`;
- `architecture-overview`, `evidence-plane` and `request-lifecycle` in `docs/assets/readme/`, each in English and Chinese, as SVG and PNG (12 files);
- `docs/assets/runtime-architecture.png` and `docs/assets/self-maintaining-loop.png`.

Origin: to be added (来源待补). Where the icon and the diagrams come from is for the owner to state, in this line. Until then the Windows build of a release candidate (`vX.Y.Z-rc.N`) and of any release from v1.0.0 on fails before it compiles, a dry run too; every other build gives a warning, a v0.Y.Z release published as a pre-release among them (`scripts/windows-tools/Assert-ImageOrigin.ps1`).

## Rust crate dependencies

`THIRD-PARTY-NOTICES.txt` in each release artifact is the complete list with the license texts ("License files in the release packages" above). The sections below record the reviews of the crates that were added for one purpose.

### FFT for the exact template score map

- Role (Workflow #396 REC-2, model D18): `crates/recognition` computes the template products `sum(T * I)` of the exact score map by an FFT cross-correlation (`contracts/resource-declarations.md`, section Task schema `0.9` unique matches). No other crate uses these crates.
- Source: crates.io, compiled from source into the binaries that link `crates/recognition`; `Cargo.lock` pins each version with its crates.io SHA-256 checksum. No source file is copied into this repository.
- Rust dependency license check: `realfft` 3.5.0 reports `MIT`; `rustfft` 6.4.1 and its dependencies `primal-check` 0.3.4, `strength_reduce` 0.2.4 and `transpose` 0.2.3 report `MIT OR Apache-2.0`. These are the licences stated in each crate's crates.io metadata, checked on 2026-10-13.
- Notes: all five are pure Rust. `num-complex`, `num-integer` and `num-traits`, which they also use, were already dependencies.

### SIMD conversion and build helpers of the OpenH264 crates

- Role (#402 RD-3): `openh264` 0.9.8 converts decoded YUV frames with `wide` 1.7.1, which builds on `safe_arch` 1.2.0; both are compiled into the programs built from `crates/device`. The build script of `openh264-sys2` 0.9.8 uses `nasm-rs` 0.3.2, with `walkdir` 2.5.0 and `same-file` 1.0.6, at build time only; these three are linked into no binary. The OpenH264 section above covers `openh264` and `openh264-sys2` themselves.
- Source: crates.io, compiled from source; `Cargo.lock` pins each version with its crates.io SHA-256 checksum. No source file is copied into this repository.
- Rust dependency license check: `wide` 1.7.1 and `safe_arch` 1.2.0 report `Zlib OR Apache-2.0 OR MIT`; `nasm-rs` 0.3.2 reports `MIT OR Apache-2.0`; `walkdir` 2.5.0 and `same-file` 1.0.6 report `Unlicense/MIT`. These are the licences stated in each crate's crates.io metadata, checked on 2026-10-13.
- Notes: `wide` 0.7.33 and `safe_arch` 0.7.4 were already dependencies of other crates; `Cargo.lock` names both versions of each. `cc`, `log`, `winapi-util`, `bytemuck` and `sha2`, which these crates also use, were already dependencies.

### The iOS device library of `acib`

- Role (Workflow #479 ACIB-0): `apps/acib`, the iOS device bridge, reads iOS devices through the `idevice` library (usbmuxd, lockdown, the CoreDeviceProxy tunnel with the `jktcp` TCP stack, the remote service discovery handshake, the image mounter's read-only queries, the installation proxy's application lookup, for which the library also brings in `async_zip`), with TLS by `rustls` on `ring`, on a `tokio` runtime of its own. ACIB-1 takes one picture of the screen through the same tunnel, by CoreDevice's screen capture service (the library's `core_device` feature) or by the instruments server's screenshot channel (its `dvt` feature); for both the library brings in `ns-keyed-archive`, which builds on `nskeyedarchiver_converter`. ACIB-2 (0.12.74) reads the interface orientation through the library's SpringBoard services client (its `springboardservices` feature, which brings in no crate) and makes a device's key with SHA-256 by `sha2` 0.10, which the library already brings in and the ledger already uses. ACIB-TOUCH (0.12.111) starts and stops the screen's media stream and touches the screen through the library's display service and HID clients (its `display_stream` feature), for which the library also brings in `flate2` (with `crc32fast` and `miniz_oxide`) and `web-time`. No other crate of the workspace uses them.
- Distribution (since 0.12.111): the Tools artifact, and so a release's Tools zip, carries `acib.exe` (installed as `<install root>\tools\acib.exe`, where the Runtime's capture of an iOS handset and the Lab run it) and beside it `acib-third-party-notices.md`, both listed in its `BUILD-MANIFEST.json`. That file is the head kept in `distribution/windows/acib-third-party-notices.md`, which quotes the two header lines of `idevice`'s module `idevice/src/services/core_device/mod.rs` as read in its upstream repository at the tag `v0.1.68` (the second is `// Ported from pymobiledevice3`), states the license each of the two projects' repositories states (`idevice` MIT; pymobiledevice3 `GPL-3.0-or-later` in its `pyproject.toml`, with the text of version 3 in its `LICENSE`; read on 2027-01-02), and a table the Windows build writes from `Cargo.lock` with `cargo tree` (`.github/workflows/windows-remote-build.yml`, "Write acib's third-party notices"): every crates.io package `acib.exe` is built from on its target, with its version and the license its manifest declares; no tool is added and nothing is downloaded for it. Every build, a pull request's too, fails when the Tools artifact lacks either file, when the table has no row of `idevice` or the provenance is not read at the tag of that row's version, or when the file holds a path.
- Source: crates.io, compiled from source into `acib.exe` only; `Cargo.toml` pins `idevice` to exactly 0.1.68 and `Cargo.lock` pins each crate it brings in with its crates.io SHA-256 checksum. No source file is copied into this repository. The iOS communication library remains `idevice` alone (board #479); the separate media decoder is described below.
- License text: `idevice` is MIT-licensed (its crates.io metadata states `MIT`). Its published package carries no licence file; the licence text is `LICENSE.txt` at the root of its repository, https://github.com/jkcoxson/idevice (the repository its crates.io metadata names); at the tag `v0.1.68` its copyright line is `Copyright 2026 Jackson Coxson`.
- Rust dependency license check: `idevice` 0.1.68 and `jktcp` 0.1.8 report `MIT` (their crates.io metadata, checked on 2026-11-17). Checked package by package on 2026-11-18 against each version's crates.io metadata: `acib` brought 63 crates.io packages into `Cargo.lock` (ACIB-0), and none has a licence outside MIT, Apache-2.0, BSD, ISC, Zlib or Unicode, or a dual licence offering one of them; `ring` 0.17.14 reports `Apache-2.0 AND ISC`, both permissive. ACIB-1 brings two more, `ns-keyed-archive` 0.1.5 and `nskeyedarchiver_converter` 0.1.3, both `MIT OR Apache-2.0` (their crates.io metadata, checked on 2026-11-18); no other entry of `Cargo.lock` changes but `idevice`'s list of dependencies. ACIB-2 brings in no package: `Cargo.lock` gains only `sha2` (0.10.9, `MIT OR Apache-2.0`, already locked) in the list of dependencies of `acib`. ACIB-TOUCH brings one more package into `Cargo.lock`, `web-time` 1.1.0, `MIT OR Apache-2.0` (its crates.io metadata, checked on 2026-12-01; its two dependencies, `js-sys` and `wasm-bindgen`, already locked, are built only for WebAssembly), and `idevice`'s list of dependencies gains it and `flate2`; `acib.exe` is now also built from `flate2` 1.1.9 and `crc32fast` 1.5.0 (both `MIT OR Apache-2.0`), `miniz_oxide` 0.8.9 (`MIT OR Zlib OR Apache-2.0`), `adler2` 2.0.1 (`0BSD OR MIT OR Apache-2.0`) and, where the features of the build ask for it, `simd-adler32` 0.3.9 (`MIT`), all locked already for other crates of the workspace (their crates.io metadata, checked on 2026-12-01).
- Build: TLS is `rustls` 0.23.46 with the `ring` 0.17.14 provider (no `aws-lc`, no OpenSSL). Nothing is fetched at build time: every package comes from the crates.io registry with its checksum in `Cargo.lock`, `ring` compiles the C and pregenerated assembly sources it ships, with `cc`, the `windows_*` 0.52.6 packages carry their import libraries in the package, and `ns-keyed-archive` and `nskeyedarchiver_converter` have no build script.
- Notes: `idevice` is to be noted in the umbrella repository's licence matrix (board #479).

### HEVC sample verification in `acib`

The source for USB short-stream verification pins [rust_h265 0.5.0](https://crates.io/crates/rust_h265/0.5.0)
([upstream revision](https://github.com/roticv/rust_h265/tree/81ac0ad248ce9e7edd74a7410db0daa147d68d25),
crate SHA-256 `136c8cbd70fc2e95b3d40a089a06f8af6a5d913aae29954ef26faf78369773f6`).
Only `acib.exe` builds it from source. Its manifest declares `MIT OR Apache-2.0`; this project
selects MIT. The [Windows notices](distribution/windows/acib-third-party-notices.md) include
the same notice for builds containing this decoder.

```text
MIT License

Copyright (c) 2025 roticv

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

Before any upstream code, assets, screenshots, templates, OCR data, or model files are copied, adapted, or merged, update this file with:

- upstream project name
- upstream repository URL
- copied/adapted file path
- original license
- original copyright notice
- local destination path
- modification summary
