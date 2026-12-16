// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #402 SCRCPY-STILL: the scrcpy server's control channel, opened for one message only.
//!
//! The server encodes a frame only when the screen changes, so a still screen sends none. The
//! backend opens the control channel to ask, on a still screen, for a new capture session
//! (`RESET_VIDEO`: the server restarts its capture and encoder and sends a new session packet,
//! the codec configuration and a key frame of the screen as it is). That is the only message it
//! ever sends: [`ResetOnlyControl`] has no other way to write, and nothing else of the backend
//! writes to the control socket. Touch, keys, text, the clipboard, rotation and the display's
//! power stay out of it; touch stays on the instance's own input backend.
//!
//! What the device sends on the channel (its clipboard, acknowledgements) is read and dropped
//! by [`drain_device_messages`] on its own thread: nothing of it is kept or written to a log,
//! and a channel that stops being read never holds up the video.

use std::io::{self, ErrorKind, Read, Write};

/// The type of the `RESET_VIDEO` control message in the pinned server's protocol
/// (`ControlMessage.TYPE_RESET_VIDEO`). The message has no payload: it is this one byte.
pub(crate) const RESET_VIDEO_TYPE: u8 = 17;

/// The bytes of the one control message the backend sends.
const RESET_VIDEO_MESSAGE: [u8; 1] = [RESET_VIDEO_TYPE];

/// The chunk the device's messages are read into and dropped from.
const DRAIN_CHUNK_BYTES: usize = 4096;

/// What a capture may ask of the server's control channel: a new capture session, and nothing
/// else. The method takes no message, so no other message can be named through it.
pub(crate) trait ResetVideo {
    /// Sends the server the video reset.
    fn reset_video(&mut self) -> io::Result<()>;
}

/// The sending side of the control socket. Its only message is the video reset; the socket is
/// private to this module, so no other code reaches it to write anything else.
pub(crate) struct ResetOnlyControl<W: Write> {
    writer: W,
}

impl<W: Write> ResetOnlyControl<W> {
    pub(crate) fn new(writer: W) -> Self {
        Self { writer }
    }

    /// The writer, to read back what was sent.
    #[cfg(test)]
    pub(crate) fn into_inner(self) -> W {
        self.writer
    }
}

impl<W: Write> ResetVideo for ResetOnlyControl<W> {
    fn reset_video(&mut self) -> io::Result<()> {
        self.writer.write_all(&RESET_VIDEO_MESSAGE)?;
        self.writer.flush()
    }
}

/// Reads what the device sends on the control channel until it ends or fails, and drops it:
/// each chunk is overwritten by the next, nothing is parsed, kept or logged. Returns how many
/// bytes were dropped.
pub(crate) fn drain_device_messages(reader: &mut dyn Read) -> u64 {
    let mut chunk = [0u8; DRAIN_CHUNK_BYTES];
    let mut dropped = 0u64;
    loop {
        match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => dropped = dropped.saturating_add(read as u64),
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    dropped
}
