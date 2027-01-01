// SPDX-License-Identifier: AGPL-3.0-only

//! The surface itself (`contracts/live-view-surface.md`, "Name and rights" and "Synchronisation"):
//! the section, its views, its security descriptor, the writer and the reader. The crate's only
//! module with `unsafe`; every block says what it relies on.
//!
//! The writer, alone, owns the slots' and the status's seqlocks: it makes a sequence number odd,
//! writes, then makes it even with release ordering, and only then names the slot the latest. A
//! reader reads a sequence number, copies, and reads it again after an acquire fence: an odd number
//! or two that differ mean the writer was there, and the read answers `NotRead` with nothing of
//! what it copied. The writer's view is writable and its members are atomics; the reader's view is
//! read-only, so it reads with volatile loads and fences, never through an atomic that could store.

use crate::error::{
    Inconsistency, LayoutMember, ReadError, SizeError, SurfaceError, SystemCall, WriteError,
};
use crate::frame::{FrameMeta, LiveFrame, SlotWire};
use crate::layout::{
    FRAME_ID_BYTES, HEADER_BYTES, LAYOUT_NAME_BYTES, LAYOUT_NAME_FIELD, MAGIC, NO_SLOT,
    RUN_ID_BYTES, SESSION_ALIAS_BYTES, SLOT_COUNT, SLOT_HEADER_BYTES, SurfaceSize, header_offset,
    slot_offset,
};
use crate::name::SurfaceName;
use crate::words::{EndWord, PixelFormat, StatusWire, ViewState, ViewStatus};
use std::fmt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering, fence};
use windows_sys::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, ERROR_INSUFFICIENT_BUFFER, GetLastError, HANDLE, INVALID_HANDLE_VALUE,
    SetLastError,
};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACL, ACL_REVISION, AddAccessAllowedAceEx, GetLengthSid,
    GetTokenInformation, InitializeAcl, InitializeSecurityDescriptor, NO_INHERITANCE,
    PSECURITY_DESCRIPTOR, PSID, SE_DACL_PROTECTED, SECURITY_ATTRIBUTES, SECURITY_DESCRIPTOR,
    SetSecurityDescriptorControl, SetSecurityDescriptorDacl, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows_sys::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_READ, FILE_MAP_WRITE, MEMORY_BASIC_INFORMATION,
    MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, OpenFileMappingW, PAGE_READWRITE, SECTION_MAP_READ,
    SECTION_QUERY, UnmapViewOfFile, VirtualQuery,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// `SECURITY_DESCRIPTOR_REVISION`, which windows-sys keeps in a module this crate does not turn on.
const SECURITY_DESCRIPTOR_REVISION: u32 = 1;

/// `call`'s failure, with this thread's last error.
fn last_error(call: SystemCall) -> SurfaceError {
    // SAFETY: GetLastError only reads this thread's last error.
    let os_error = unsafe { GetLastError() };
    SurfaceError::System { call, os_error }
}

/// The name as a NUL-terminated UTF-16 string.
fn wide(name: &SurfaceName) -> Vec<u16> {
    name.as_str().encode_utf16().chain([0]).collect()
}

/// One view of a section; unmapped when it goes away.
struct MappedView {
    base: NonNull<u8>,
    /// The bytes the view covers; every access stays inside them.
    bytes: usize,
}

// SAFETY: a view is mapped into the process, not into a thread: its address is valid on every
// thread until `drop` unmaps it, and only the owner of this value unmaps it.
unsafe impl Send for MappedView {}

impl MappedView {
    /// Maps `bytes` of `section` with `access`; 0 bytes maps the whole section, whose size the
    /// caller then reads with [`Self::query_bytes`].
    fn map(section: &OwnedHandle, access: u32, bytes: usize) -> Result<Self, SurfaceError> {
        // SAFETY: `section` is an open section handle for the whole call, which takes nothing else
        // by pointer.
        let address = unsafe { MapViewOfFile(section.as_raw_handle(), access, 0, 0, bytes) };
        match NonNull::new(address.Value.cast::<u8>()) {
            Some(base) => Ok(Self { base, bytes }),
            None => Err(last_error(SystemCall::MapViewOfFile)),
        }
    }

    /// The bytes the system mapped at the view's base: `VirtualQuery`'s region there, which for a
    /// view of a section the paging file backs is the whole view, rounded up to pages.
    fn query_bytes(&self) -> Result<usize, SurfaceError> {
        let mut information = MEMORY_BASIC_INFORMATION::default();
        // SAFETY: the address is this view's base, mapped while `self` lives; `information` is
        // valid for writes of its whole size, which the call is given.
        let written = unsafe {
            VirtualQuery(
                self.base.as_ptr().cast_const().cast(),
                &mut information,
                size_of::<MEMORY_BASIC_INFORMATION>(),
            )
        };
        if written == 0 {
            return Err(last_error(SystemCall::VirtualQuery));
        }
        Ok(information.RegionSize)
    }

    /// The address `offset` bytes into the view, for an access of `width` bytes there. An access
    /// outside the view is a fault of this crate, never of what the view holds: offsets come from
    /// the layout and from sizes checked against the view.
    fn at(&self, offset: usize, width: usize) -> *mut u8 {
        assert!(
            offset
                .checked_add(width)
                .is_some_and(|end| end <= self.bytes),
            "a surface access lies outside its view"
        );
        // SAFETY: `offset + width <= self.bytes` (asserted), so the address lies inside the view.
        unsafe { self.base.as_ptr().add(offset) }
    }

    /// The `u32` member at `offset`.
    fn read_u32(&self, offset: usize) -> u32 {
        // SAFETY: `at` keeps the 4 bytes inside the view, mapped while `self` lives. Every `u32`
        // member lies at a multiple of 4 from the view's base, which the system aligns to its
        // allocation granularity. Another process may be writing them: a volatile read of an
        // aligned `u32` is one load, and the seqlock decides whether its value is kept.
        unsafe { ptr::read_volatile(self.at(offset, 4).cast::<u32>()) }
    }

    /// The `u64` member at `offset`.
    fn read_u64(&self, offset: usize) -> u64 {
        // SAFETY: as in `read_u32`, with 8 bytes at a multiple of 8.
        unsafe { ptr::read_volatile(self.at(offset, 8).cast::<u64>()) }
    }

    /// Copies the bytes at `offset` into `into`.
    fn read_bytes(&self, offset: usize, into: &mut [u8]) {
        let source = self.at(offset, into.len());
        // SAFETY: the bytes lie inside the view (`at`); `into` is memory of this process apart from
        // every view. A copy the writer tore is thrown away by the seqlock.
        unsafe { ptr::copy_nonoverlapping(source.cast_const(), into.as_mut_ptr(), into.len()) };
    }
}

impl Drop for MappedView {
    fn drop(&mut self) {
        let address = MEMORY_MAPPED_VIEW_ADDRESS {
            Value: self.base.as_ptr().cast(),
        };
        // SAFETY: the base is a view this value mapped and nothing has unmapped; no reference into
        // it outlives `self`. A failure leaves nothing to undo: the process keeps a view it no
        // longer uses until it ends.
        unsafe { UnmapViewOfFile(address) };
    }
}

/// A view mapped for reading and writing: the writer's alone.
struct WritableView(MappedView);

impl WritableView {
    /// The `u32` member at `offset`, as an atomic.
    fn atomic_u32(&self, offset: usize) -> &AtomicU32 {
        // SAFETY: the 4 bytes lie inside this view (`at`), mapped for reading and writing while
        // `self` lives, so the reference cannot outlive them; they are aligned as `read_u32` says;
        // in this process only these atomics touch them.
        unsafe { AtomicU32::from_ptr(self.0.at(offset, 4).cast::<u32>()) }
    }

    /// The `u64` member at `offset`, as an atomic.
    fn atomic_u64(&self, offset: usize) -> &AtomicU64 {
        // SAFETY: as in `atomic_u32`, with 8 bytes at a multiple of 8.
        unsafe { AtomicU64::from_ptr(self.0.at(offset, 8).cast::<u64>()) }
    }

    /// Copies `from` to the bytes at `offset`.
    fn write_bytes(&self, offset: usize, from: &[u8]) {
        let target = self.0.at(offset, from.len());
        // SAFETY: the bytes lie inside this writable view (`at`); `from` is memory of this process
        // apart from every view.
        unsafe { ptr::copy_nonoverlapping(from.as_ptr(), target, from.len()) };
    }
}

/// The current user's `TOKEN_USER`, in a buffer aligned for it.
struct TokenUserBuffer(Vec<u64>);

impl TokenUserBuffer {
    fn of_current_process() -> Result<Self, SurfaceError> {
        let mut raw: HANDLE = ptr::null_mut();
        // SAFETY: the process's pseudo-handle needs no closing; `raw` is valid for the write.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw) } == 0 {
            return Err(last_error(SystemCall::OpenProcessToken));
        }
        // SAFETY: the call succeeded, so `raw` is an open token handle that nothing else owns.
        let token = unsafe { OwnedHandle::from_raw_handle(raw) };
        let mut needed = 0_u32;
        // SAFETY: a null buffer of length 0 asks for the size alone, which `needed` receives.
        let sized = unsafe {
            GetTokenInformation(
                token.as_raw_handle(),
                TokenUser,
                ptr::null_mut(),
                0,
                &mut needed,
            )
        };
        // SAFETY: GetLastError only reads this thread's last error.
        if sized != 0 || unsafe { GetLastError() } != ERROR_INSUFFICIENT_BUFFER {
            return Err(last_error(SystemCall::GetTokenInformation));
        }
        let mut buffer = vec![0_u64; needed.div_ceil(8) as usize];
        // SAFETY: the buffer is writable for at least `needed` bytes and aligned to 8, as a
        // TOKEN_USER (a pointer and a u32) needs.
        let filled = unsafe {
            GetTokenInformation(
                token.as_raw_handle(),
                TokenUser,
                buffer.as_mut_ptr().cast(),
                needed,
                &mut needed,
            )
        };
        if filled == 0 {
            return Err(last_error(SystemCall::GetTokenInformation));
        }
        Ok(Self(buffer))
    }

    /// The user's SID, which points into this buffer.
    fn sid(&self) -> PSID {
        // SAFETY: the buffer holds the TOKEN_USER the token wrote, aligned to 8; the copy's SID
        // pointer stays valid while `self` lives.
        let user = unsafe { ptr::read(self.0.as_ptr().cast::<TOKEN_USER>()) };
        user.User.Sid
    }
}

/// A security descriptor whose DACL, protected from inheritance, holds one entry: the current
/// user may map the section for reading and query it (`SECTION_MAP_READ | SECTION_QUERY`), and
/// nothing else. Whoever opens the section by name can therefore not write it.
struct ReadOnlyDescriptor {
    descriptor: Box<SECURITY_DESCRIPTOR>,
    /// The DACL the descriptor points at, kept as long as the descriptor.
    _acl: Vec<u32>,
}

impl ReadOnlyDescriptor {
    fn for_current_user() -> Result<Self, SurfaceError> {
        let user = TokenUserBuffer::of_current_process()?;
        let sid = user.sid();
        // SAFETY: `sid` is the token's SID, valid while `user` lives.
        let sid_bytes = unsafe { GetLengthSid(sid) } as usize;
        // The ACL's header, then one ACCESS_ALLOWED_ACE whose last member is the SID's first word.
        let acl_bytes =
            size_of::<ACL>() + size_of::<ACCESS_ALLOWED_ACE>() - size_of::<u32>() + sid_bytes;
        let mut acl = vec![0_u32; acl_bytes.div_ceil(4)];
        let acl_pointer = acl.as_mut_ptr().cast::<ACL>();
        // A few dozen bytes: the length fits a u32.
        let acl_length = (acl.len() * 4) as u32;
        // SAFETY: `acl` is aligned to 4 and `acl_length` bytes long.
        if unsafe { InitializeAcl(acl_pointer, acl_length, ACL_REVISION) } == 0 {
            return Err(last_error(SystemCall::InitializeAcl));
        }
        // SAFETY: the ACL was initialised with room for exactly this entry; `sid` is valid (above);
        // NO_INHERITANCE gives the entry to no child object.
        let added = unsafe {
            AddAccessAllowedAceEx(
                acl_pointer,
                ACL_REVISION,
                NO_INHERITANCE,
                SECTION_MAP_READ | SECTION_QUERY,
                sid,
            )
        };
        if added == 0 {
            return Err(last_error(SystemCall::AddAccessAllowedAceEx));
        }
        let mut descriptor = Box::new(SECURITY_DESCRIPTOR::default());
        let descriptor_pointer: PSECURITY_DESCRIPTOR = (&raw mut *descriptor).cast();
        // SAFETY: the box holds a SECURITY_DESCRIPTOR, the absolute form the call initialises.
        if unsafe { InitializeSecurityDescriptor(descriptor_pointer, SECURITY_DESCRIPTOR_REVISION) }
            == 0
        {
            return Err(last_error(SystemCall::InitializeSecurityDescriptor));
        }
        // SAFETY: the descriptor is initialised; it keeps a pointer to the DACL in `acl`, which
        // `Self` keeps as long as the descriptor, and whose heap buffer no move of `acl` moves.
        if unsafe { SetSecurityDescriptorDacl(descriptor_pointer, 1, acl_pointer, 0) } == 0 {
            return Err(last_error(SystemCall::SetSecurityDescriptorDacl));
        }
        // SAFETY: the descriptor is initialised.
        let protected = unsafe {
            SetSecurityDescriptorControl(descriptor_pointer, SE_DACL_PROTECTED, SE_DACL_PROTECTED)
        };
        if protected == 0 {
            return Err(last_error(SystemCall::SetSecurityDescriptorControl));
        }
        Ok(Self {
            descriptor,
            _acl: acl,
        })
    }

    /// Attributes that give a new section this descriptor, and a handle no child process inherits.
    fn attributes(&mut self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: (&raw mut *self.descriptor).cast(),
            bInheritHandle: 0,
        }
    }
}

/// What a new surface starts with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SurfaceSpec {
    /// The view's number, as the Runtime names it; the header keeps it.
    pub view_id: u64,
    /// The size, from [`SurfaceSize::for_image`].
    pub size: SurfaceSize,
    /// The first status. Never `ended`: only [`SurfaceWriter::end`] writes that.
    pub status: ViewStatus,
    /// The first heartbeat, Unix milliseconds by the caller's clock.
    pub heartbeat_unix_ms: u64,
}

/// The Runtime's side of one surface: it made the section, holds the only handle with write access
/// to it, and writes the header and the frames. Every time it writes is one its caller gives.
pub struct SurfaceWriter {
    // Fields drop in this order: the view before the section's handle.
    view: WritableView,
    _section: OwnedHandle,
    name: SurfaceName,
    size: SurfaceSize,
    view_id: u64,
    status: ViewStatus,
    next_frame_seq: u64,
    geometry_seq: u64,
    last_frame: Option<SlotWire>,
    ended: bool,
}

impl SurfaceWriter {
    /// Mints a name and makes the surface: a section the paging file backs, under the read-only
    /// descriptor, mapped here for writing, its header written whole (the magic last). A section of
    /// the minted name that exists already is refused, never used.
    pub fn create(spec: SurfaceSpec) -> Result<Self, SurfaceError> {
        if matches!(spec.status.state, ViewState::Ended { .. }) {
            return Err(SurfaceError::InitialStatusEnded);
        }
        let total = spec.size.total_bytes();
        let bytes = usize::try_from(total).map_err(|_| SurfaceError::Size(SizeError::Overflow))?;
        let name = SurfaceName::mint()?;
        let wide_name = wide(&name);
        let mut descriptor = ReadOnlyDescriptor::for_current_user()?;
        let attributes = descriptor.attributes();
        // SAFETY: SetLastError only sets this thread's last error: cleared, a stale
        // ERROR_ALREADY_EXISTS cannot be read below.
        unsafe { SetLastError(0) };
        // SAFETY: INVALID_HANDLE_VALUE asks for a section the paging file backs; `attributes`, the
        // descriptor and the DACL it points at live until the call returns; `wide_name` is
        // NUL-terminated. The two halves of `total` are its high and low 32 bits.
        let raw = unsafe {
            CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                &attributes,
                PAGE_READWRITE,
                (total >> 32) as u32,
                total as u32,
                wide_name.as_ptr(),
            )
        };
        // SAFETY: GetLastError only reads this thread's last error, which the call set.
        let created = unsafe { GetLastError() };
        if raw.is_null() {
            return Err(SurfaceError::System {
                call: SystemCall::CreateFileMapping,
                os_error: created,
            });
        }
        // SAFETY: the call returned an open section handle that nothing else owns.
        let section = unsafe { OwnedHandle::from_raw_handle(raw) };
        if created == ERROR_ALREADY_EXISTS {
            return Err(SurfaceError::NameTaken);
        }
        let view = WritableView(MappedView::map(
            &section,
            FILE_MAP_READ | FILE_MAP_WRITE,
            bytes,
        )?);
        let writer = Self {
            view,
            _section: section,
            name,
            size: spec.size,
            view_id: spec.view_id,
            status: spec.status,
            next_frame_seq: 1,
            geometry_seq: 0,
            last_frame: None,
            ended: false,
        };
        writer.write_header(spec.heartbeat_unix_ms);
        Ok(writer)
    }

    /// The surface's name, which the Runtime's answer hands the console.
    pub fn name(&self) -> &SurfaceName {
        &self.name
    }

    pub fn size(&self) -> SurfaceSize {
        self.size
    }

    pub fn view_id(&self) -> u64 {
        self.view_id
    }

    /// Writes the status under the header's seqlock. `ended` is refused: only [`Self::end`]
    /// writes it, and gives the handles up with it.
    pub fn set_status(&mut self, status: ViewStatus) -> Result<(), WriteError> {
        if matches!(status.state, ViewState::Ended { .. }) {
            return Err(WriteError::StatusEnds);
        }
        self.status = status;
        self.store_status(status);
        Ok(())
    }

    /// Moves the heartbeat to `now_unix_ms`, with or without a new frame: a reader tells a still
    /// picture (the heartbeat moves) from a stopped writer (it does not).
    pub fn heartbeat(&mut self, now_unix_ms: u64) {
        self.view
            .atomic_u64(header_offset::HEARTBEAT_UNIX_MS)
            .store(now_unix_ms, Ordering::Release);
    }

    /// Counts `frames` more frames the caller left out.
    pub fn add_dropped(&mut self, frames: u64) {
        let dropped = self.view.atomic_u64(header_offset::FRAMES_DROPPED);
        dropped.store(
            dropped.load(Ordering::Relaxed).saturating_add(frames),
            Ordering::Release,
        );
    }

    /// Writes one frame, its members and its RGBA8 pixels (top row first, `width × 4` bytes a row),
    /// into the next slot, names it the latest and counts it; the frame's number, from 1. Pixels
    /// that are not `width × height × 4` bytes, or a picture larger than a slot holds, are refused
    /// with nothing written.
    pub fn write_frame(&mut self, meta: &FrameMeta, pixels: &[u8]) -> Result<u64, WriteError> {
        self.write_frame_until(meta, pixels, None)
    }

    /// Writes a frame and returns the two numbers published in its slot. In particular, the
    /// geometry number belongs to this write, not to a later read of the latest slot.
    pub fn write_frame_with_sequences(
        &mut self,
        meta: &FrameMeta,
        pixels: &[u8],
    ) -> Result<(u64, u64), WriteError> {
        let frame_seq = self.write_frame(meta, pixels)?;
        Ok((frame_seq, self.geometry_seq))
    }

    /// Tests only: begins frame `meta` as [`Self::write_frame`] would, but stops after
    /// `written_bytes` of its pixels with the slot's sequence number odd, as a writer interrupted
    /// mid-frame leaves it. The frame is never named the latest.
    #[cfg(test)]
    pub(crate) fn begin_frame_and_stop(
        &mut self,
        meta: &FrameMeta,
        pixels: &[u8],
        written_bytes: usize,
    ) -> Result<u64, WriteError> {
        self.write_frame_until(meta, pixels, Some(written_bytes))
    }

    /// Ends the view: writes the last heartbeat and `ended` with `end`, then gives the view and the
    /// section's handle up. A reader that still maps the surface reads `ended`; the system frees
    /// the memory once the last view and handle are gone.
    pub fn end(mut self, end: EndWord, heartbeat_unix_ms: u64) {
        self.heartbeat(heartbeat_unix_ms);
        self.write_end(end);
    }

    fn write_end(&mut self, end: EndWord) {
        let status = ViewStatus {
            state: ViewState::Ended { end },
            ..self.status
        };
        self.status = status;
        self.store_status(status);
        self.ended = true;
    }

    fn write_header(&self, heartbeat_unix_ms: u64) {
        let view = &self.view;
        view.write_bytes(header_offset::LAYOUT, &LAYOUT_NAME_FIELD);
        view.atomic_u32(header_offset::HEADER_BYTES)
            .store(HEADER_BYTES as u32, Ordering::Relaxed);
        view.atomic_u32(header_offset::SLOT_COUNT)
            .store(SLOT_COUNT, Ordering::Relaxed);
        view.atomic_u32(header_offset::SLOT_HEADER_BYTES)
            .store(SLOT_HEADER_BYTES as u32, Ordering::Relaxed);
        view.atomic_u64(header_offset::SLOT_BYTES)
            .store(self.size.slot_bytes(), Ordering::Relaxed);
        view.atomic_u64(header_offset::PIXEL_CAPACITY)
            .store(self.size.pixel_capacity(), Ordering::Relaxed);
        view.atomic_u64(header_offset::VIEW_ID)
            .store(self.view_id, Ordering::Relaxed);
        view.atomic_u32(header_offset::LATEST_SLOT)
            .store(NO_SLOT, Ordering::Relaxed);
        view.atomic_u64(header_offset::HEARTBEAT_UNIX_MS)
            .store(heartbeat_unix_ms, Ordering::Relaxed);
        self.store_status(self.status);
        // The magic last: a reader that reads it reads the header whole.
        view.atomic_u64(header_offset::MAGIC)
            .store(MAGIC, Ordering::Release);
    }

    /// Writes the status members under the header's seqlock.
    fn store_status(&self, status: ViewStatus) {
        let wire = status.to_wire();
        let view = &self.view;
        let seq = view.atomic_u64(header_offset::STATUS_SEQ);
        let begun = seq.load(Ordering::Relaxed).wrapping_add(1) | 1;
        seq.store(begun, Ordering::Relaxed);
        fence(Ordering::Release);
        let member32 = |offset: usize, value: u32| {
            view.atomic_u32(offset).store(value, Ordering::Relaxed);
        };
        member32(header_offset::STATE, wire.state);
        member32(header_offset::PAUSE, wire.pause);
        member32(header_offset::END, wire.end);
        member32(header_offset::FPS_CAP, wire.fps_cap);
        view.atomic_u64(header_offset::UNTIL_UNIX_MS)
            .store(wire.until_unix_ms, Ordering::Relaxed);
        member32(header_offset::FPS_CAP_REASON, wire.fps_cap_reason);
        member32(header_offset::LEVEL, wire.level);
        seq.store(begun.wrapping_add(1), Ordering::Release);
    }

    /// [`Self::write_frame`]; with `stop_after`, the write stops after that many pixel bytes with
    /// the slot's sequence number odd (tests only).
    fn write_frame_until(
        &mut self,
        meta: &FrameMeta,
        pixels: &[u8],
        stop_after: Option<usize>,
    ) -> Result<u64, WriteError> {
        let wire = SlotWire::encode(meta)?;
        let frame_bytes = wire.pixel_bytes();
        let given_bytes = pixels.len() as u64;
        if given_bytes != frame_bytes {
            return Err(WriteError::PixelCount {
                expected_bytes: frame_bytes,
                given_bytes,
            });
        }
        let capacity_bytes = self.size.pixel_capacity();
        if frame_bytes > capacity_bytes {
            return Err(WriteError::OverCapacity {
                frame_bytes,
                capacity_bytes,
            });
        }
        let frame_seq = self.next_frame_seq;
        let next_frame_seq = frame_seq
            .checked_add(1)
            .ok_or(WriteError::FramesExhausted)?;
        if self
            .last_frame
            .as_ref()
            .is_none_or(|last| !last.same_geometry(&wire))
        {
            self.geometry_seq += 1;
        }
        // Frame n goes into slot (n − 1) mod 3: the writer comes back to a slot every third frame.
        let slot = ((frame_seq - 1) % u64::from(SLOT_COUNT)) as u32;
        self.write_slot(slot, frame_seq, &wire, pixels, stop_after);
        self.next_frame_seq = next_frame_seq;
        self.last_frame = Some(wire);
        Ok(frame_seq)
    }

    /// Writes frame `frame_seq` into `slot` under the slot's seqlock, then names it the latest and
    /// counts it. With `stop_after` it stops after that many pixel bytes, the sequence number odd.
    fn write_slot(
        &self,
        slot: u32,
        frame_seq: u64,
        wire: &SlotWire,
        pixels: &[u8],
        stop_after: Option<usize>,
    ) {
        let view = &self.view;
        let member = |offset: usize| self.size.member(slot, offset);
        let seq = view.atomic_u64(member(slot_offset::SEQ));
        // Odd while the slot is written. `| 1` also moves a slot an interrupted write left odd to
        // the next odd number, so every number a slot takes differs from the ones before.
        let begun = seq.load(Ordering::Relaxed).wrapping_add(1) | 1;
        seq.store(begun, Ordering::Relaxed);
        fence(Ordering::Release);
        self.write_slot_members(slot, frame_seq, wire);
        let written = stop_after.map_or(pixels.len(), |stop| stop.min(pixels.len()));
        view.write_bytes(member(slot_offset::PIXELS), &pixels[..written]);
        if stop_after.is_some() {
            return;
        }
        seq.store(begun.wrapping_add(1), Ordering::Release);
        view.atomic_u32(header_offset::LATEST_SLOT)
            .store(slot, Ordering::Release);
        view.atomic_u64(header_offset::LATEST_SEQ)
            .store(frame_seq, Ordering::Release);
        let delivered = view.atomic_u64(header_offset::FRAMES_DELIVERED);
        delivered.store(
            delivered.load(Ordering::Relaxed).saturating_add(1),
            Ordering::Release,
        );
    }

    fn write_slot_members(&self, slot: u32, frame_seq: u64, wire: &SlotWire) {
        let view = &self.view;
        let member = |offset: usize| self.size.member(slot, offset);
        let member64 = |offset: usize, value: u64| {
            view.atomic_u64(member(offset))
                .store(value, Ordering::Relaxed);
        };
        let member32 = |offset: usize, value: u32| {
            view.atomic_u32(member(offset))
                .store(value, Ordering::Relaxed);
        };
        member64(slot_offset::FRAME_SEQ, frame_seq);
        member64(slot_offset::GEOMETRY_SEQ, self.geometry_seq);
        member64(slot_offset::SOURCE_SEQ, wire.source_seq);
        member64(slot_offset::CAPTURED_AT_UNIX_MS, wire.captured_at_unix_ms);
        member64(slot_offset::WRITTEN_AT_UNIX_MS, wire.written_at_unix_ms);
        member32(slot_offset::SOURCE, wire.source);
        member32(slot_offset::SOURCE_SEQ_PRESENT, wire.source_seq_present);
        member32(slot_offset::DEVICE_WIDTH, wire.device_width);
        member32(slot_offset::DEVICE_HEIGHT, wire.device_height);
        member32(slot_offset::IMAGE_WIDTH, wire.image_width);
        member32(slot_offset::IMAGE_HEIGHT, wire.image_height);
        member32(slot_offset::STRIDE, wire.stride);
        member32(slot_offset::PIXEL_FORMAT, wire.pixel_format);
        member32(slot_offset::SCALE_NUM, wire.scale_num);
        member32(slot_offset::SCALE_DEN, wire.scale_den);
        member32(slot_offset::GEOMETRY_PRESENT, wire.geometry_present);
        member32(
            slot_offset::LOGICAL_DISPLAY_WIDTH,
            wire.logical_display_width,
        );
        member32(
            slot_offset::LOGICAL_DISPLAY_HEIGHT,
            wire.logical_display_height,
        );
        member32(slot_offset::ROTATION, wire.rotation);
        member32(slot_offset::TRANSFORM, wire.transform);
        let [crop_x, crop_y, crop_width, crop_height] = wire.crop;
        member32(slot_offset::CROP_X, crop_x);
        member32(slot_offset::CROP_Y, crop_y);
        member32(slot_offset::CROP_WIDTH, crop_width);
        member32(slot_offset::CROP_HEIGHT, crop_height);
        member32(slot_offset::SAFE_INSETS_PRESENT, wire.safe_insets_present);
        let [left, top, right, bottom] = wire.insets;
        member32(slot_offset::INSET_LEFT, left);
        member32(slot_offset::INSET_TOP, top);
        member32(slot_offset::INSET_RIGHT, right);
        member32(slot_offset::INSET_BOTTOM, bottom);
        member32(slot_offset::SESSION_ALIAS_LEN, wire.session_alias_len);
        view.write_bytes(member(slot_offset::SESSION_ALIAS), &wire.session_alias);
        view.write_bytes(member(slot_offset::RUN_ID), &wire.run_id);
        view.write_bytes(member(slot_offset::FRAME_ID), &wire.frame_id);
    }
}

impl Drop for SurfaceWriter {
    fn drop(&mut self) {
        if !self.ended {
            // Gone without `end` (a panic unwinding, an end forgotten): the header still says
            // `ended`, never that a writer is there.
            self.write_end(EndWord::InternalFailure);
        }
    }
}

impl fmt::Debug for SurfaceWriter {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SurfaceWriter")
            .field("name", &self.name)
            .field("view_id", &self.view_id)
            .field("size", &self.size)
            .field("next_frame_seq", &self.next_frame_seq)
            .field("geometry_seq", &self.geometry_seq)
            .finish_non_exhaustive()
    }
}

/// One read of the header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeaderRead {
    Read(HeaderSnapshot),
    /// The writer was changing the status: nothing was read this beat.
    NotRead,
}

/// The header as one read found it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeaderSnapshot {
    pub view_id: u64,
    pub status: ViewStatus,
    pub heartbeat_unix_ms: u64,
    pub frames_delivered: u64,
    pub frames_dropped: u64,
    /// The newest whole frame's number; `None` before the first.
    pub latest_frame_seq: Option<u64>,
}

/// One read of the latest frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameRead {
    Frame(Box<LiveFrame>),
    /// No frame was written yet.
    NoFrameYet,
    /// The writer was in the slot: nothing was read this beat, never a torn frame.
    NotRead(NotRead),
}

/// One read of the latest frame's members without its picture (since 0.12.183, the Lab's live
/// view probe, which counts frames and never holds a pixel).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MetaRead {
    Frame(Box<LatestMeta>),
    /// No frame was written yet.
    NoFrameYet,
    /// The writer was in the slot: nothing was read this beat, never a torn frame's members.
    NotRead(NotRead),
}

/// The members of the latest whole frame, as [`SurfaceReader::read_latest`] reads them, without a
/// byte of its picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LatestMeta {
    pub frame_seq: u64,
    pub geometry_seq: u64,
    /// The slot it was read from, 0 to 2.
    pub slot: u32,
    /// The bytes of a row of its picture, the picture's width × 4.
    pub stride: u32,
    pub pixel_format: PixelFormat,
    pub meta: FrameMeta,
}

/// How the writer met a read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotRead {
    /// The slot's sequence number was odd when the read began.
    WriteInProgress,
    /// It changed while the read copied.
    Changed,
}

/// The two moments of a read at which a writer can tear it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReadStep {
    /// The slot is chosen; its sequence number is not read yet.
    SlotChosen,
    /// The frame is copied; the sequence number is not read again yet.
    Copied,
}

/// The console's side of one surface: opened by name for reading only, the layout checked.
pub struct SurfaceReader {
    // Fields drop in this order: the view before the section's handle.
    view: MappedView,
    _section: OwnedHandle,
    name: SurfaceName,
    size: SurfaceSize,
    view_id: u64,
}

impl SurfaceReader {
    /// Opens the surface `name` asking for `SECTION_MAP_READ` alone, maps it read-only and checks
    /// that it is one of layout v1 and that the view holds every slot the header declares.
    pub fn open(name: &SurfaceName) -> Result<Self, SurfaceError> {
        let wide_name = wide(name);
        // SAFETY: `wide_name` is NUL-terminated; the call takes nothing else by pointer.
        let raw = unsafe { OpenFileMappingW(FILE_MAP_READ, 0, wide_name.as_ptr()) };
        if raw.is_null() {
            return Err(last_error(SystemCall::OpenFileMapping));
        }
        // SAFETY: the call returned an open section handle that nothing else owns.
        let section = unsafe { OwnedHandle::from_raw_handle(raw) };
        let mut view = MappedView::map(&section, FILE_MAP_READ, 0)?;
        view.bytes = view.query_bytes()?;
        let size = read_layout(&view)?;
        let view_id = view.read_u64(header_offset::VIEW_ID);
        Ok(Self {
            view,
            _section: section,
            name: name.clone(),
            size,
            view_id,
        })
    }

    pub fn name(&self) -> &SurfaceName {
        &self.name
    }

    pub fn size(&self) -> SurfaceSize {
        self.size
    }

    pub fn view_id(&self) -> u64 {
        self.view_id
    }

    /// Reads the header: the status under its seqlock, then the heartbeat, the counters and the
    /// latest frame's number.
    pub fn read_header(&self) -> Result<HeaderRead, ReadError> {
        let view = &self.view;
        let begun = view.read_u64(header_offset::STATUS_SEQ);
        fence(Ordering::Acquire);
        if begun & 1 != 0 {
            return Ok(HeaderRead::NotRead);
        }
        let wire = StatusWire {
            state: view.read_u32(header_offset::STATE),
            pause: view.read_u32(header_offset::PAUSE),
            end: view.read_u32(header_offset::END),
            fps_cap: view.read_u32(header_offset::FPS_CAP),
            until_unix_ms: view.read_u64(header_offset::UNTIL_UNIX_MS),
            fps_cap_reason: view.read_u32(header_offset::FPS_CAP_REASON),
            level: view.read_u32(header_offset::LEVEL),
        };
        fence(Ordering::Acquire);
        if view.read_u64(header_offset::STATUS_SEQ) != begun {
            return Ok(HeaderRead::NotRead);
        }
        let status = ViewStatus::from_wire(wire)?;
        let latest_seq = view.read_u64(header_offset::LATEST_SEQ);
        Ok(HeaderRead::Read(HeaderSnapshot {
            view_id: self.view_id,
            status,
            heartbeat_unix_ms: view.read_u64(header_offset::HEARTBEAT_UNIX_MS),
            frames_delivered: view.read_u64(header_offset::FRAMES_DELIVERED),
            frames_dropped: view.read_u64(header_offset::FRAMES_DROPPED),
            latest_frame_seq: (latest_seq != 0).then_some(latest_seq),
        }))
    }

    /// Copies the latest whole frame out of its slot: a frame, none yet, or not read this beat
    /// because the writer was in the slot. The copy's own `frame_seq` names the frame read.
    pub fn read_latest(&self) -> Result<FrameRead, ReadError> {
        self.read_latest_observed(&mut |_| {})
    }

    /// [`Self::read_latest`], calling `between` at the two moments a writer can tear the read.
    pub(crate) fn read_latest_observed(
        &self,
        between: &mut dyn FnMut(ReadStep),
    ) -> Result<FrameRead, ReadError> {
        let view = &self.view;
        let latest_seq = view.read_u64(header_offset::LATEST_SEQ);
        fence(Ordering::Acquire);
        if latest_seq == 0 {
            return Ok(FrameRead::NoFrameYet);
        }
        let slot = view.read_u32(header_offset::LATEST_SLOT);
        if slot >= SLOT_COUNT {
            return Err(ReadError::Inconsistent(Inconsistency::LatestSlot));
        }
        let member = |offset: usize| self.size.member(slot, offset);
        between(ReadStep::SlotChosen);
        let begun = view.read_u64(member(slot_offset::SEQ));
        fence(Ordering::Acquire);
        if begun & 1 != 0 {
            return Ok(FrameRead::NotRead(NotRead::WriteInProgress));
        }
        let frame_seq = view.read_u64(member(slot_offset::FRAME_SEQ));
        let geometry_seq = view.read_u64(member(slot_offset::GEOMETRY_SEQ));
        let wire = self.read_slot_members(slot);
        let pixel_bytes = wire.pixel_bytes();
        let pixels = (pixel_bytes <= self.size.pixel_capacity()).then(|| {
            // Within a slot's picture, so within the view and `usize`.
            let mut pixels = vec![0_u8; pixel_bytes as usize];
            view.read_bytes(member(slot_offset::PIXELS), &mut pixels);
            pixels
        });
        between(ReadStep::Copied);
        fence(Ordering::Acquire);
        if view.read_u64(member(slot_offset::SEQ)) != begun {
            return Ok(FrameRead::NotRead(NotRead::Changed));
        }
        let pixels = pixels.ok_or(ReadError::Inconsistent(Inconsistency::Capacity))?;
        let (meta, pixel_format) = wire.decode()?;
        Ok(FrameRead::Frame(Box::new(LiveFrame {
            frame_seq,
            geometry_seq,
            slot,
            stride: wire.stride,
            pixel_format,
            meta,
            pixels,
        })))
    }

    /// The members of the latest whole frame, read under the slot's seqlock as
    /// [`Self::read_latest`] reads them, but without copying a byte of its picture (since
    /// 0.12.183, the Lab's live view probe): a frame's members, none yet, or not read this beat
    /// because the writer was in the slot, the same two ways.
    pub fn read_latest_meta(&self) -> Result<MetaRead, ReadError> {
        self.read_latest_meta_observed(&mut |_| {})
    }

    /// [`Self::read_latest_meta`], calling `between` at the two moments a writer can tear the
    /// read: the slot chosen, and its members copied.
    pub(crate) fn read_latest_meta_observed(
        &self,
        between: &mut dyn FnMut(ReadStep),
    ) -> Result<MetaRead, ReadError> {
        let view = &self.view;
        let latest_seq = view.read_u64(header_offset::LATEST_SEQ);
        fence(Ordering::Acquire);
        if latest_seq == 0 {
            return Ok(MetaRead::NoFrameYet);
        }
        let slot = view.read_u32(header_offset::LATEST_SLOT);
        if slot >= SLOT_COUNT {
            return Err(ReadError::Inconsistent(Inconsistency::LatestSlot));
        }
        let member = |offset: usize| self.size.member(slot, offset);
        between(ReadStep::SlotChosen);
        let begun = view.read_u64(member(slot_offset::SEQ));
        fence(Ordering::Acquire);
        if begun & 1 != 0 {
            return Ok(MetaRead::NotRead(NotRead::WriteInProgress));
        }
        let frame_seq = view.read_u64(member(slot_offset::FRAME_SEQ));
        let geometry_seq = view.read_u64(member(slot_offset::GEOMETRY_SEQ));
        let wire = self.read_slot_members(slot);
        between(ReadStep::Copied);
        fence(Ordering::Acquire);
        if view.read_u64(member(slot_offset::SEQ)) != begun {
            return Ok(MetaRead::NotRead(NotRead::Changed));
        }
        if wire.pixel_bytes() > self.size.pixel_capacity() {
            return Err(ReadError::Inconsistent(Inconsistency::Capacity));
        }
        let (meta, pixel_format) = wire.decode()?;
        Ok(MetaRead::Frame(Box::new(LatestMeta {
            frame_seq,
            geometry_seq,
            slot,
            stride: wire.stride,
            pixel_format,
            meta,
        })))
    }

    fn read_slot_members(&self, slot: u32) -> SlotWire {
        let view = &self.view;
        let member = |offset: usize| self.size.member(slot, offset);
        let member64 = |offset: usize| view.read_u64(member(offset));
        let member32 = |offset: usize| view.read_u32(member(offset));
        let mut session_alias = [0_u8; SESSION_ALIAS_BYTES];
        view.read_bytes(member(slot_offset::SESSION_ALIAS), &mut session_alias);
        let mut run_id = [0_u8; RUN_ID_BYTES];
        view.read_bytes(member(slot_offset::RUN_ID), &mut run_id);
        let mut frame_id = [0_u8; FRAME_ID_BYTES];
        view.read_bytes(member(slot_offset::FRAME_ID), &mut frame_id);
        SlotWire {
            source: member32(slot_offset::SOURCE),
            source_seq_present: member32(slot_offset::SOURCE_SEQ_PRESENT),
            source_seq: member64(slot_offset::SOURCE_SEQ),
            captured_at_unix_ms: member64(slot_offset::CAPTURED_AT_UNIX_MS),
            written_at_unix_ms: member64(slot_offset::WRITTEN_AT_UNIX_MS),
            device_width: member32(slot_offset::DEVICE_WIDTH),
            device_height: member32(slot_offset::DEVICE_HEIGHT),
            image_width: member32(slot_offset::IMAGE_WIDTH),
            image_height: member32(slot_offset::IMAGE_HEIGHT),
            stride: member32(slot_offset::STRIDE),
            pixel_format: member32(slot_offset::PIXEL_FORMAT),
            scale_num: member32(slot_offset::SCALE_NUM),
            scale_den: member32(slot_offset::SCALE_DEN),
            geometry_present: member32(slot_offset::GEOMETRY_PRESENT),
            logical_display_width: member32(slot_offset::LOGICAL_DISPLAY_WIDTH),
            logical_display_height: member32(slot_offset::LOGICAL_DISPLAY_HEIGHT),
            rotation: member32(slot_offset::ROTATION),
            transform: member32(slot_offset::TRANSFORM),
            crop: [
                member32(slot_offset::CROP_X),
                member32(slot_offset::CROP_Y),
                member32(slot_offset::CROP_WIDTH),
                member32(slot_offset::CROP_HEIGHT),
            ],
            safe_insets_present: member32(slot_offset::SAFE_INSETS_PRESENT),
            insets: [
                member32(slot_offset::INSET_LEFT),
                member32(slot_offset::INSET_TOP),
                member32(slot_offset::INSET_RIGHT),
                member32(slot_offset::INSET_BOTTOM),
            ],
            session_alias_len: member32(slot_offset::SESSION_ALIAS_LEN),
            session_alias,
            run_id,
            frame_id,
        }
    }
}

impl fmt::Debug for SurfaceReader {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SurfaceReader")
            .field("name", &self.name)
            .field("view_id", &self.view_id)
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

/// The size a mapped section of layout v1 declares, every header member that fixes the layout
/// checked, and the view large enough for the header and all three slots.
fn read_layout(view: &MappedView) -> Result<SurfaceSize, SurfaceError> {
    let mismatch = SurfaceError::NotLiveView;
    if view.bytes < HEADER_BYTES {
        return Err(mismatch(LayoutMember::ViewSize));
    }
    if view.read_u64(header_offset::MAGIC) != MAGIC {
        return Err(mismatch(LayoutMember::Magic));
    }
    // Pairs with the writer's release of the magic, which it writes after the rest of the header.
    fence(Ordering::Acquire);
    let mut layout_name = [0_u8; LAYOUT_NAME_BYTES];
    view.read_bytes(header_offset::LAYOUT, &mut layout_name);
    if layout_name != LAYOUT_NAME_FIELD {
        return Err(mismatch(LayoutMember::LayoutName));
    }
    if view.read_u32(header_offset::HEADER_BYTES) != HEADER_BYTES as u32 {
        return Err(mismatch(LayoutMember::HeaderBytes));
    }
    if view.read_u32(header_offset::SLOT_COUNT) != SLOT_COUNT {
        return Err(mismatch(LayoutMember::SlotCount));
    }
    if view.read_u32(header_offset::SLOT_HEADER_BYTES) != SLOT_HEADER_BYTES as u32 {
        return Err(mismatch(LayoutMember::SlotHeaderBytes));
    }
    let size = SurfaceSize::from_slot_bytes(view.read_u64(header_offset::SLOT_BYTES))
        .ok_or(mismatch(LayoutMember::SlotBytes))?;
    if view.read_u64(header_offset::PIXEL_CAPACITY) != size.pixel_capacity() {
        return Err(mismatch(LayoutMember::PixelCapacity));
    }
    if !usize::try_from(size.total_bytes()).is_ok_and(|total| total <= view.bytes) {
        return Err(mismatch(LayoutMember::ViewSize));
    }
    Ok(size)
}

/// Tests only: opens the section `name` asking for `access`, then closes it; the system's error
/// code when it refuses.
#[cfg(test)]
pub(crate) fn open_with_access(name: &SurfaceName, access: u32) -> Result<(), u32> {
    let wide_name = wide(name);
    // SAFETY: `wide_name` is NUL-terminated; the call takes nothing else by pointer.
    let raw = unsafe { OpenFileMappingW(access, 0, wide_name.as_ptr()) };
    if raw.is_null() {
        // SAFETY: GetLastError only reads this thread's last error, which the call set.
        return Err(unsafe { GetLastError() });
    }
    // SAFETY: the call returned an open section handle that nothing else owns; dropping it
    // closes it.
    drop(unsafe { OwnedHandle::from_raw_handle(raw) });
    Ok(())
}
