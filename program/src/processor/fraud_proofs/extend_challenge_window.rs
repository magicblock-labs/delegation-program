use dpi::{
    PayloadBuffer, PendingCommitment, PENDING_COMMITMENT_SEED,
    PENDING_COMMITMENT_STATUS_ACTIVE, PENDING_COMMITMENT_STATUS_EXPIRED,
};
use pinocchio::{
    error::ProgramError,
    sysvars::{clock::Clock, Sysvar},
    AccountView, ProgramResult,
};
use wheels::{require, require_n_accounts};

use super::resolve_dispute::validate_locked_payload_buffer;
use crate::requires::require_initialized_pda;

/// Anyone may expire an under-approved commitment after its last approval slot.
/// Accounts: writable pending commitment and its writable operator payload buffer.
#[inline(never)]
pub fn process_extend_challenge_window(
    accounts: &[AccountView],
    data: &[u8],
) -> ProgramResult {
    let [pending, buffer] = require_n_accounts!(accounts, 2);
    require!(data.is_empty(), ProgramError::InvalidInstructionData);
    let mut commitment = PendingCommitment::decode_mut(pending)?;
    let state = commitment.as_view();
    require_initialized_pda(
        pending,
        &[
            PENDING_COMMITMENT_SEED,
            state.account_pubkey().as_ref(),
            &state.commit_seq().to_le_bytes(),
        ],
        &crate::ID,
        true,
        "pending commitment",
    )?;
    require!(
        state.discriminator() == PendingCommitment::DISCRIMINATOR,
        ProgramError::InvalidAccountData
    );
    require!(
        state.status() == PENDING_COMMITMENT_STATUS_ACTIVE
            && state.active_challenge().is_none()
            && state.resolved_state_source().is_none(),
        ProgramError::InvalidInstructionData
    );
    require!(
        Clock::get()?.slot > state.challenge_window_end_slot()
            && state.approval_count() < state.approval_threshold(),
        ProgramError::InvalidInstructionData
    );
    validate_locked_payload_buffer(
        buffer,
        state.operator_payload_buffer(),
        state.operator_payload_generation(),
        pending.address(),
    )?;

    // CHECKPOINT: expire on the first missed threshold. Before enabling extensions,
    // snapshot the extension policy and define how approvals carry over to the next window.
    PayloadBuffer::decode_mut(buffer)?.locked_by_mut().set(None);
    *commitment.status_mut() = PENDING_COMMITMENT_STATUS_EXPIRED;
    Ok(())
}
