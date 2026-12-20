// SPDX-License-Identifier: AGPL-3.0-only

//! A surface's name (`contracts/live-view-surface.md`, "Name and rights"): the session's local
//! namespace, the product's prefix and 16 bytes of the operating system's random source in
//! lowercase hexadecimal, minted as the Runtime mints its other random identifiers
//! (`fill_system_random`). It names no alias, serial or other device identity.

use crate::error::SurfaceError;

/// What every surface's name starts with.
pub const NAME_PREFIX: &str = "Local\\ActingCommand.LiveView.";
/// The random bytes of a name; it holds twice as many hexadecimal digits.
const RANDOM_BYTES: usize = 16;
const DIGITS: &[u8; 16] = b"0123456789abcdef";

/// The name of one surface: `Local\ActingCommand.LiveView.<32 lowercase hexadecimal digits>`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SurfaceName(String);

impl SurfaceName {
    /// A new name from the operating system's random source.
    pub(crate) fn mint() -> Result<Self, SurfaceError> {
        let mut bytes = [0_u8; RANDOM_BYTES];
        actingcommand_host_metrics::fill_system_random(&mut bytes)
            .map_err(|error| SurfaceError::RandomSource(error.kind()))?;
        let mut text = String::with_capacity(NAME_PREFIX.len() + RANDOM_BYTES * 2);
        text.push_str(NAME_PREFIX);
        for byte in bytes {
            text.push(char::from(DIGITS[usize::from(byte >> 4)]));
            text.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
        }
        Ok(Self(text))
    }

    /// The name `text` when it has the form of a surface's name (a reader opens no other); else
    /// [`SurfaceError::NotSurfaceName`].
    pub fn parse(text: &str) -> Result<Self, SurfaceError> {
        let digits = text
            .strip_prefix(NAME_PREFIX)
            .ok_or(SurfaceError::NotSurfaceName)?;
        let hexadecimal = digits
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
        if digits.len() != RANDOM_BYTES * 2 || !hexadecimal {
            return Err(SurfaceError::NotSurfaceName);
        }
        Ok(Self(text.to_owned()))
    }

    /// The name as text, as the Runtime's answer hands it to the console.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
