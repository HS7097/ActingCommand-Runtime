// SPDX-License-Identifier: AGPL-3.0-only

//! What can go wrong with a surface: each a typed word, its detail in its values.

use crate::words::UnknownWord;

/// Why a surface's size was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SizeError {
    /// A width, a height or an edge of 0.
    EmptyImage,
    /// A product or a sum of the arithmetic overflows `u64`, or the total does not fit `usize`.
    Overflow,
    /// The whole mapping would be larger than the caller's limit.
    OverLimit { total_bytes: u64, limit_bytes: u64 },
}

/// A Win32 call of this crate, named in its failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemCall {
    OpenProcessToken,
    GetTokenInformation,
    InitializeAcl,
    AddAccessAllowedAceEx,
    InitializeSecurityDescriptor,
    SetSecurityDescriptorDacl,
    SetSecurityDescriptorControl,
    CreateFileMapping,
    OpenFileMapping,
    MapViewOfFile,
    VirtualQuery,
}

/// The member of layout v1 that a section opened by name does not hold as the layout says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutMember {
    /// The view is smaller than the header, or than the header and the three slots it declares.
    ViewSize,
    Magic,
    LayoutName,
    HeaderBytes,
    SlotCount,
    SlotHeaderBytes,
    SlotBytes,
    PixelCapacity,
}

/// Why a surface could not be made or opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfaceError {
    Size(SizeError),
    /// The operating system's random source failed, so no name could be minted.
    RandomSource(std::io::ErrorKind),
    /// A section of the minted name exists already; nothing of it was used.
    NameTaken,
    /// The text is not the name of a surface (`Local\ActingCommand.LiveView.<32 hexadecimal
    /// digits>`).
    NotSurfaceName,
    /// A surface cannot start `ended`: only `SurfaceWriter::end` writes that.
    InitialStatusEnded,
    /// A Win32 call failed with this error code (`GetLastError`).
    System {
        call: SystemCall,
        os_error: u32,
    },
    /// What was mapped is no surface of layout v1.
    NotLiveView(LayoutMember),
}

/// Why a frame or a status was not written; nothing of it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteError {
    /// The session's alias is no instance alias: empty, longer than 256 bytes or with a control
    /// character.
    InvalidAlias,
    /// A scale with a numerator or a denominator of 0.
    InvalidScale,
    /// A row of the picture would be longer than `u32::MAX` bytes.
    RowOverflow,
    /// The pixels are not the picture's width × height × 4 bytes.
    PixelCount {
        expected_bytes: u64,
        given_bytes: u64,
    },
    /// The picture needs more bytes than a slot holds; the caller ends the view
    /// (`geometry_outgrew`) and the console opens a larger one.
    OverCapacity {
        frame_bytes: u64,
        capacity_bytes: u64,
    },
    /// An `ended` status: only `SurfaceWriter::end` writes one, and it gives the handles up too.
    StatusEnds,
    /// The frame numbers ran out (`u64`).
    FramesExhausted,
}

/// Why what a surface holds could not be read: a number no word of its vocabulary has, or members
/// that contradict each other. A read the writer tore is no error: it is `NotRead`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadError {
    UnknownWord(UnknownWord),
    Inconsistent(Inconsistency),
}

impl From<UnknownWord> for ReadError {
    fn from(word: UnknownWord) -> Self {
        Self::UnknownWord(word)
    }
}

/// Which members of a surface contradict each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Inconsistency {
    /// The state's word and the pause, end or time members.
    Status,
    /// The latest slot is none of the three.
    LatestSlot,
    /// A width or a height of 0.
    Extent,
    /// A scale with a 0.
    Scale,
    /// A stride other than the picture's width × 4.
    Stride,
    /// A picture larger than its slot holds.
    Capacity,
    /// The session alias's length over 256 bytes, or bytes that are no instance alias.
    Alias,
    /// Bytes of the run's or the frame's identifier that are neither all zero nor its text (since
    /// 0.12.198).
    Identity,
}
