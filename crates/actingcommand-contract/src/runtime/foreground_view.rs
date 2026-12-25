// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #515 FOCUS-READ (`runtime-client` revision 31; `contracts/application-lifecycle.md`,
//! "The foreground gate"): what `ForegroundView` answers, a read-only look at what is in front of
//! one instance's device now. `resumed` is the activity Android reports as resumed, exactly as the
//! switch before a run reads it (its package, and its Android user on an Android handset); `displays`
//! is the window that holds the focus of each display whose block of `dumpsys window displays`
//! names one, in the order it reports them, at least one (fix round 1: a device that names no
//! display's focus fails the read): an application's window (its package and Android user), a
//! system window (the one word its record names, as written, and the Android user) or none. The
//! Runtime picks no display. The read records nothing, writes and invalidates no fact and changes
//! no gate.

use serde::{Deserialize, Serialize};

/// The most displays one answer names. A device that reports more fails the read: the answer is
/// never a part of the displays.
pub const MAX_FOREGROUND_VIEW_DISPLAYS: usize = 32;
/// The most bytes of a package or of a system window's word in one answer.
pub const MAX_FOREGROUND_VIEW_NAME_BYTES: usize = 256;

/// The activity Android reports as resumed, as the switch before a run reads it: its package, and
/// the Android user it runs under on an Android handset (absent on every other instance, which is
/// compared by the package alone).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ForegroundActivityView {
    pub package: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<u32>,
}

/// What holds a display's window focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowFocusKind {
    /// An application's window (`Window{<hash> u<user> <package>/<activity>}`).
    Application,
    /// A system window, whose record names one word in place of a component (no `/`).
    SystemWindow,
    /// No window has the focus (`null`).
    #[serde(rename = "none")]
    NoFocus,
}

/// One display's window focus: the display's number (`mDisplayId`), what holds its focus, and the
/// application's `package` or the system window's `window` word with the Android `user` of its
/// record; neither of the three for a display whose focus is none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DisplayFocusView {
    pub display_id: u32,
    pub focus: WindowFocusKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<u32>,
}

impl DisplayFocusView {
    /// Whether the display's focus holds together: an application names its package and a user
    /// and no word; a system window its word and a user and no package; none names nothing.
    pub fn is_well_formed(&self) -> bool {
        match self.focus {
            WindowFocusKind::Application => {
                self.package.as_deref().is_some_and(foreground_view_name)
                    && self.window.is_none()
                    && self.user.is_some()
            }
            WindowFocusKind::SystemWindow => {
                self.window.as_deref().is_some_and(foreground_view_name)
                    && self.package.is_none()
                    && self.user.is_some()
            }
            WindowFocusKind::NoFocus => {
                self.package.is_none() && self.window.is_none() && self.user.is_none()
            }
        }
    }
}

/// `ForegroundView`'s answer (`RuntimeResult::ForegroundViewed`): the instance, the resumed
/// activity (absent when the device reports none) and the window focus of each display that names
/// one, at least one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ForegroundView {
    pub instance_alias: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resumed: Option<ForegroundActivityView>,
    pub displays: Vec<DisplayFocusView>,
}

impl ForegroundView {
    /// Whether the answer holds together: a valid alias, a resumed activity that names a package,
    /// one to [`MAX_FOREGROUND_VIEW_DISPLAYS`] displays (fix round 1: none is no answer), each well
    /// formed and each display once.
    pub fn is_well_formed(&self) -> bool {
        let mut seen = std::collections::BTreeSet::new();
        crate::validate_instance_alias(&self.instance_alias).is_ok()
            && self
                .resumed
                .as_ref()
                .is_none_or(|resumed| foreground_view_name(&resumed.package))
            && !self.displays.is_empty()
            && self.displays.len() <= MAX_FOREGROUND_VIEW_DISPLAYS
            && self
                .displays
                .iter()
                .all(|display| display.is_well_formed() && seen.insert(display.display_id))
    }
}

/// Whether `name`, a package or a system window's word, is 1 to [`MAX_FOREGROUND_VIEW_NAME_BYTES`]
/// bytes without a control character.
pub fn foreground_view_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_FOREGROUND_VIEW_NAME_BYTES
        && !name.chars().any(char::is_control)
}
