// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Pure VM lifecycle and external-restart command validation (ADR-018).
//!
//! The platform event channel transports a raw command (action, target VM,
//! sequence number). This module owns the board-agnostic policy: the Phase 1
//! action set, the build-time restart allow-list, the monotonic sequence
//! check and the requirement that a restart only applies to a halted VM.
//! EL2 never decides *when* a VM is unhealthy and never restarts a VM on its
//! own; it only validates an explicit platform request (INV-9, ADR-018).
//!
//! The module is `no_std` and allocation-free so both host unit tests and the
//! EL2 image exercise the exact same logic.

use crate::config::MAX_VMS;

/// Phase 1 platform action: restart one halted VM.
pub const PLATFORM_ACTION_RESTART_VM: u32 = 1;

/// Maximum number of VM names in the static restart allow-list.
pub const MAX_RESTART_ALLOWLIST: usize = MAX_VMS;

/// Published VM lifecycle state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VmLifecycleState {
    /// VM is running normally.
    Running,
    /// VM stopped because of an asynchronous lower-EL fault (INV-9).
    GuestFault,
    /// VM stopped and is not scheduled.
    Halted,
    /// An external restart command was accepted and is pending reset.
    RestartAccepted,
    /// An external restart command completed; the VM was reset.
    RestartCompleted,
    /// An external restart command was rejected; the VM is unchanged.
    RestartRejected,
}

impl VmLifecycleState {
    /// Stable log token for the state.
    ///
    /// # Examples
    ///
    /// No runnable example (log token); unit tests in this module check the
    /// exact strings used by the machine-readable vm-state records.
    pub const fn as_str(self) -> &'static str {
        match self {
            VmLifecycleState::Running => "running",
            VmLifecycleState::GuestFault => "guest-fault",
            VmLifecycleState::Halted => "halted",
            VmLifecycleState::RestartAccepted => "restart-accepted",
            VmLifecycleState::RestartCompleted => "restart-completed",
            VmLifecycleState::RestartRejected => "restart-rejected",
        }
    }

    /// Stable numeric code for the platform status area.
    ///
    /// # Examples
    ///
    /// No runnable example (status-area encoding); covered by the module unit
    /// tests.
    pub const fn as_code(self) -> u32 {
        match self {
            VmLifecycleState::Running => 0,
            VmLifecycleState::GuestFault => 1,
            VmLifecycleState::Halted => 2,
            VmLifecycleState::RestartAccepted => 3,
            VmLifecycleState::RestartCompleted => 4,
            VmLifecycleState::RestartRejected => 5,
        }
    }
}

/// Reason attached to a published VM lifecycle state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VmStateReason {
    /// No additional reason (normal running).
    None,
    /// Asynchronous lower-EL fault contained to one VM (INV-9).
    AsyncFault,
    /// Synchronous lower-EL guest fault.
    GuestFault,
    /// Guest requested PSCI SYSTEM_OFF.
    SystemOff,
    /// External restart completed.
    ExternalRestart,
    /// External command carried an unknown action.
    UnknownAction,
    /// External command named no configured VM.
    InvalidTarget,
    /// Target VM is not in the build-time restart allow-list.
    NotAllowed,
    /// Sequence number is zero, repeated or older than the last accepted one.
    StaleSeq,
    /// Target VM is not halted.
    NotHalted,
    /// Target VM already has an accepted restart pending.
    RestartPending,
    /// A requested rebuild could not be completed safely; the target stays halted.
    RebuildFailed,
}

impl VmStateReason {
    /// Stable log token for the reason.
    ///
    /// # Examples
    ///
    /// No runnable example (log token); unit tests in this module check the
    /// exact strings used by the machine-readable vm-state records.
    pub const fn as_str(self) -> &'static str {
        match self {
            VmStateReason::None => "none",
            VmStateReason::AsyncFault => "async-fault",
            VmStateReason::GuestFault => "guest-fault",
            VmStateReason::SystemOff => "system-off",
            VmStateReason::ExternalRestart => "external-restart",
            VmStateReason::UnknownAction => "unknown-action",
            VmStateReason::InvalidTarget => "invalid-target",
            VmStateReason::NotAllowed => "not-allowed",
            VmStateReason::StaleSeq => "stale-seq",
            VmStateReason::NotHalted => "not-halted",
            VmStateReason::RestartPending => "restart-pending",
            VmStateReason::RebuildFailed => "rebuild-failed",
        }
    }

    /// Stable numeric code for the platform status area.
    ///
    /// # Examples
    ///
    /// No runnable example (status-area encoding); covered by the module unit
    /// tests.
    pub const fn as_code(self) -> u32 {
        match self {
            VmStateReason::None => 0,
            VmStateReason::AsyncFault => 1,
            VmStateReason::GuestFault => 2,
            VmStateReason::SystemOff => 3,
            VmStateReason::ExternalRestart => 4,
            VmStateReason::UnknownAction => 5,
            VmStateReason::InvalidTarget => 6,
            VmStateReason::NotAllowed => 7,
            VmStateReason::StaleSeq => 8,
            VmStateReason::NotHalted => 9,
            VmStateReason::RestartPending => 10,
            VmStateReason::RebuildFailed => 11,
        }
    }
}

/// Raw command read from the platform event channel (ADR-018).
///
/// The platform only transports these three fields; all validation and state
/// changes happen in EL2.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlatformCommand {
    /// Requested action ([`PLATFORM_ACTION_RESTART_VM`] in Phase 1).
    pub action: u32,
    /// Target VM index.
    pub target_vm: u32,
    /// Monotonic command sequence number (zero is invalid).
    pub seq: u32,
}

/// One VM lifecycle state event published to the platform status channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VmStateEvent {
    /// VM index, or `u32::MAX` when the command named no configured VM.
    pub vm: u32,
    /// Published state.
    pub state: VmLifecycleState,
    /// Reason for the state.
    pub reason: VmStateReason,
    /// Command sequence number (0 for boot/fault transitions).
    pub seq: u32,
}

/// Result of validating a raw platform command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandDecision {
    /// Command is valid and may be scheduled for reset.
    Accept,
    /// Command is rejected with the given reason; no VM state changes.
    Reject(VmStateReason),
}

/// Validates one raw platform command against the static configuration and
/// current VM runtime state.
///
/// Checks, in order: supported action, configured target, static allow-list,
/// monotonic nonzero sequence number, no restart already pending and the target
/// VM being halted. The caller updates the last accepted sequence number only
/// when this returns [`CommandDecision::Accept`].
///
/// # Behavior
///
/// Rejections are deterministic and side-effect free: a rejected command never
/// changes a VM, never advances the sequence number and never stops other VMs
/// (ADR-018). The target must already be halted (for example by an INV-9
/// asynchronous fault, a synchronous guest fault or PSCI SYSTEM_OFF): EL2 does
/// not choose restart targets on its own.
///
/// # Examples
///
/// ```
/// use murus_hv_core::lifecycle::{evaluate_command, CommandDecision};
/// use murus_hv_core::lifecycle::{PLATFORM_ACTION_RESTART_VM, VmStateReason};
/// let names = ["primacy", "service"];
/// let allow = ["service"];
/// assert_eq!(
///     evaluate_command(PLATFORM_ACTION_RESTART_VM, 1, 1, &names, &allow, true, false, 0),
///     CommandDecision::Accept
/// );
/// assert_eq!(
///     evaluate_command(PLATFORM_ACTION_RESTART_VM, 0, 1, &names, &allow, true, false, 0),
///     CommandDecision::Reject(VmStateReason::NotAllowed)
/// );
/// ```
#[allow(clippy::too_many_arguments)]
pub fn evaluate_command(
    action: u32,
    target_vm: u32,
    seq: u32,
    vm_names: &[&str],
    allowlist: &[&str],
    target_halted: bool,
    restart_pending: bool,
    last_seq: u32,
) -> CommandDecision {
    if action != PLATFORM_ACTION_RESTART_VM {
        return CommandDecision::Reject(VmStateReason::UnknownAction);
    }
    let target = target_vm as usize;
    if target >= vm_names.len() || target >= MAX_VMS {
        return CommandDecision::Reject(VmStateReason::InvalidTarget);
    }
    if !allowlist.contains(&vm_names[target]) {
        return CommandDecision::Reject(VmStateReason::NotAllowed);
    }
    if seq == 0 || seq <= last_seq {
        return CommandDecision::Reject(VmStateReason::StaleSeq);
    }
    if restart_pending {
        return CommandDecision::Reject(VmStateReason::RestartPending);
    }
    if !target_halted {
        return CommandDecision::Reject(VmStateReason::NotHalted);
    }
    CommandDecision::Accept
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMES: [&str; 4] = ["primacy", "service", "guest1", "guest2"];
    const ALLOW: [&str; 2] = ["service", "guest1"];

    #[test]
    fn accepts_restart_for_allowed_halted_vm() {
        assert_eq!(
            evaluate_command(
                PLATFORM_ACTION_RESTART_VM,
                1,
                1,
                &NAMES,
                &ALLOW,
                true,
                false,
                0
            ),
            CommandDecision::Accept
        );
    }

    #[test]
    fn rejects_unknown_action() {
        assert_eq!(
            evaluate_command(99, 1, 1, &NAMES, &ALLOW, true, false, 0),
            CommandDecision::Reject(VmStateReason::UnknownAction)
        );
    }

    #[test]
    fn rejects_unknown_target() {
        assert_eq!(
            evaluate_command(
                PLATFORM_ACTION_RESTART_VM,
                9,
                1,
                &NAMES,
                &ALLOW,
                true,
                false,
                0
            ),
            CommandDecision::Reject(VmStateReason::InvalidTarget)
        );
    }

    #[test]
    fn rejects_target_not_in_allowlist() {
        assert_eq!(
            evaluate_command(
                PLATFORM_ACTION_RESTART_VM,
                0,
                1,
                &NAMES,
                &ALLOW,
                true,
                false,
                0
            ),
            CommandDecision::Reject(VmStateReason::NotAllowed)
        );
        assert_eq!(
            evaluate_command(
                PLATFORM_ACTION_RESTART_VM,
                1,
                1,
                &NAMES,
                &[],
                true,
                false,
                0
            ),
            CommandDecision::Reject(VmStateReason::NotAllowed)
        );
    }

    #[test]
    fn rejects_duplicate_and_stale_sequence_numbers() {
        assert_eq!(
            evaluate_command(
                PLATFORM_ACTION_RESTART_VM,
                1,
                0,
                &NAMES,
                &ALLOW,
                true,
                false,
                0
            ),
            CommandDecision::Reject(VmStateReason::StaleSeq)
        );
        assert_eq!(
            evaluate_command(
                PLATFORM_ACTION_RESTART_VM,
                1,
                3,
                &NAMES,
                &ALLOW,
                true,
                false,
                3
            ),
            CommandDecision::Reject(VmStateReason::StaleSeq)
        );
        assert_eq!(
            evaluate_command(
                PLATFORM_ACTION_RESTART_VM,
                1,
                2,
                &NAMES,
                &ALLOW,
                true,
                false,
                3
            ),
            CommandDecision::Reject(VmStateReason::StaleSeq)
        );
        assert_eq!(
            evaluate_command(
                PLATFORM_ACTION_RESTART_VM,
                1,
                4,
                &NAMES,
                &ALLOW,
                true,
                false,
                3
            ),
            CommandDecision::Accept
        );
    }

    #[test]
    fn rejects_unhalted_or_pending_target() {
        assert_eq!(
            evaluate_command(
                PLATFORM_ACTION_RESTART_VM,
                1,
                1,
                &NAMES,
                &ALLOW,
                false,
                false,
                0
            ),
            CommandDecision::Reject(VmStateReason::NotHalted)
        );
        assert_eq!(
            evaluate_command(
                PLATFORM_ACTION_RESTART_VM,
                1,
                1,
                &NAMES,
                &ALLOW,
                true,
                true,
                0
            ),
            CommandDecision::Reject(VmStateReason::RestartPending)
        );
    }

    #[test]
    fn state_and_reason_tokens_are_stable() {
        assert_eq!(VmLifecycleState::GuestFault.as_str(), "guest-fault");
        assert_eq!(
            VmLifecycleState::RestartCompleted.as_str(),
            "restart-completed"
        );
        assert_eq!(VmStateReason::AsyncFault.as_str(), "async-fault");
        assert_eq!(VmStateReason::RestartPending.as_str(), "restart-pending");
        assert_eq!(VmLifecycleState::Running.as_code(), 0);
        assert_eq!(VmStateReason::StaleSeq.as_code(), 8);
        assert_eq!(VmStateReason::RebuildFailed.as_str(), "rebuild-failed");
        assert_eq!(VmStateReason::RebuildFailed.as_code(), 11);
        assert_eq!(MAX_RESTART_ALLOWLIST, MAX_VMS);
    }
}
