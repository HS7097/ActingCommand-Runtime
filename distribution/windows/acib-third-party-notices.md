# Third-party notices of acib

The table below is written by the Windows build from `Cargo.lock` with `cargo tree -p actingcommand-ios-bridge --target x86_64-pc-windows-msvc -e normal,build --locked`: every crates.io package `acib.exe` is built from on that target, once each, with its version and the license its manifest declares.

`idevice`: its module `idevice/src/services/core_device/mod.rs` begins with these two lines, as read in its upstream repository https://github.com/jkcoxson/idevice at the tag `v0.1.68`:

```
// Jackson Coxson
// Ported from pymobiledevice3
```

The module is built into `acib.exe`. Comments in two more modules built into it, `idevice/src/services/dvt/message.rs` and `idevice/src/services/dvt/remote_server.rs`, say that parts of them match or mirror pymobiledevice3.

`idevice` declares `license = "MIT"` in its `Cargo.toml`; its `LICENSE.txt` at that tag is the MIT text with the line `Copyright 2026 Jackson Coxson`, and names no other project. pymobiledevice3 (https://github.com/doronz88/pymobiledevice3) declares `license = "GPL-3.0-or-later"` in its `pyproject.toml`; its `LICENSE` is the text of the GNU General Public License, version 3, 29 June 2007. Both were read in each project's repository on 2027-01-02. This file quotes what the projects state and draws no conclusion from it.

### rust_h265 0.5.0

USB short-stream verification uses [rust_h265 0.5.0](https://crates.io/crates/rust_h265/0.5.0)
compiled from [source](https://github.com/roticv/rust_h265/tree/81ac0ad248ce9e7edd74a7410db0daa147d68d25).
Upstream declares `MIT OR Apache-2.0`; ActingCommand selects MIT.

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

### Packages and declared licenses

| Package | Version | License |
|---|---|---|
