// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #515 FOCUS-READ (`runtime-client` 31; `contracts/application-lifecycle.md`, "The
//! foreground gate"): `ForegroundView`, a read of what is in front of one instance's device now,
//! for a person or an agent who has to see which window a dialog belongs to before anything is
//! pressed. Two read-only adb queries through the instance's own endpoint, as the foreground gate
//! reaches it (an emulator's `HOST:PORT`, a bound handset's serial, never a connect to it):
//!
//! - the activity Android reports as resumed, exactly the gate's read
//!   (`observe_foreground_application`), its package and, on an Android handset, its user;
//! - the window that holds the focus of each display whose block names one
//!   (`observe_window_focus`), at least one, none picked here; a device that names no display's
//!   focus fails the read.
//!
//! The two are two queries, one after the other, not one moment. The read is no gate and no
//! producer: it records nothing, writes no fact and invalidates none (`application.foreground`,
//! `device.connected` and `task.page` are the gate's and stay as they are), and the gate compares
//! as before. A query that fails ends this request alone: Failed `application_foreground_unknown`
//! (operation `read_foreground_view`), the instance and the Runtime going on. The one exception is
//! the gate's own rule: an adb child or pipe the query left unconfirmed is settled as every ADB
//! check of an instance's own settles it (`settle_unconfirmed_adb`: the instance fenced,
//! `instance_resources_fenced`, the request failing with the fence; only where no fence may take
//! it is the Runtime halted). An iOS handset has no adb: it is refused before anything is asked,
//! as every operation it has no backend for (`device_system_refusal`), and a fixture instance has
//! no device to read.

use super::*;
use crate::codes::{HostCode, HostLocation};
use actingcommand_contract::{ForegroundActivityView, ForegroundView};
use actingcommand_device::{DeviceError, DeviceResourceQuiescence};

const OPERATION: HostLocation = HostLocation::ReadForegroundView;

impl HostShared {
    /// `ForegroundView` (Workflow #515 FOCUS-READ): see the module's description. An alias no
    /// instance has is Denied `instance_unknown`.
    pub(super) fn foreground_view(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        instance_alias: &str,
    ) -> Result<OperationSuccess, RequestFailure> {
        self.require_physical_instance_alias(instance_alias)?;
        let resolved = self.resolve_instance(instance_alias)?;
        if let Some(refused) = super::lease::device_system_refusal(
            &resolved,
            super::lease::DeviceOperation::ForegroundView,
            OPERATION,
        ) {
            return Err(RequestFailure::request(
                refused,
                RuntimeReceiptState::Denied,
                None,
            ));
        }
        let instance_id = resolved.instance_id();
        let alias = resolved.instance_alias.as_str();
        let resumed = self
            .execution()?
            .observe_foreground_application(alias)
            .map_err(|error| self.foreground_read_failed(request, instance_id, alias, &error))?;
        let displays = self
            .execution()?
            .observe_window_focus(alias)
            .map_err(|error| self.foreground_read_failed(request, instance_id, alias, &error))?;
        let user = resumed.foreground_user;
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Completed,
            terminal: None,
            result: RuntimeResult::ForegroundViewed {
                view: ForegroundView {
                    instance_alias: alias.to_owned(),
                    resumed: resumed
                        .foreground
                        .map(|package| ForegroundActivityView { package, user }),
                    displays,
                },
            },
            failure_outcome: None,
        })
    }

    /// The end of a `ForegroundView` whose query failed with `error`: Failed
    /// `application_foreground_unknown` of this request alone, nothing recorded or invalidated; an
    /// adb child or pipe left unconfirmed is settled first (the instance fenced, the request
    /// failing with the fence; the Runtime halted only where no fence may take it). Since 0.12.185
    /// the read before a press on a screen no page is recognised on settles such a child here too.
    pub(super) fn foreground_read_failed(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        instance_id: InstanceId,
        alias: &str,
        error: &DeviceError,
    ) -> RequestFailure {
        let detail = format!("instance_alias={alias}; adb_failed={error}");
        if error.resource_quiescence() == Some(DeviceResourceQuiescence::Unconfirmed) {
            let mut unconfirmed = RuntimeHostError::fatal(
                HostCode::ApplicationForegroundUnknown,
                OPERATION,
                RuntimeErrorCode::RuntimeHalted,
            )
            .with_native_detail(detail);
            unconfirmed.lifecycle.instance_id = Some(instance_id);
            unconfirmed.lifecycle.resource_quiescence = Some(ResourceQuiescence::Unconfirmed);
            let links = self
                .events
                .request_links(request, Some(instance_id), None, None);
            return match self.settle_unconfirmed_adb(unconfirmed, instance_id, links) {
                Ok(fence) => RequestFailure::fence_without_terminal(fence),
                Err(fatal) => RequestFailure::poison_without_terminal(fatal),
            };
        }
        let mut failed = RuntimeHostError::request(
            HostCode::ApplicationForegroundUnknown,
            OPERATION,
            RuntimeErrorCode::BackendOperationFailed,
        )
        .with_native_detail(detail);
        failed.lifecycle.instance_id = Some(instance_id);
        RequestFailure::request(failed, RuntimeReceiptState::Failed, None)
    }
}
