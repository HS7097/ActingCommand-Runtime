# Third-party notices of acib

The table below is written by the Windows build from `Cargo.lock` with `cargo tree -p actingcommand-ios-bridge --target x86_64-pc-windows-msvc -e normal,build --locked`: every crates.io package `acib.exe` is built from on that target, once each, with its version and the license its manifest declares.

`idevice`: its module `idevice/src/services/core_device/mod.rs` begins with these two lines, as read in its upstream repository https://github.com/jkcoxson/idevice at the tag `v0.1.68`:

```
// Jackson Coxson
// Ported from pymobiledevice3
```

`idevice` is published under the MIT license. pymobiledevice3 (https://github.com/doronz88/pymobiledevice3) is published under the GNU General Public License v3.0. Both are as each project's repository states its license, read on 2026-12-01.

| Package | Version | License |
|---|---|---|
