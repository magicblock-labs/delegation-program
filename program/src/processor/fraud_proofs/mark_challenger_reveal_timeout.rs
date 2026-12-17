use dpi::{
    Challenge, DelegationCluster, PendingCommitment,
    CHALLENGE_OUTCOME_REVEAL_TIMEOUT, CHALLENGE_STATUS_TERMINAL,
    PENDING_COMMITMENT_STATUS_ACTIVE,
};
use pinocchio::{
    error::ProgramError,
    sysvars::{clock::Clock, Sysvar},
    AccountView, ProgramResult,
};
use wheels::{layout::Decodable, require, require_n_accounts};

use super::challenger_reveal::{
    settle_challenge_penalty, validate_challenge, validate_delegation_cluster,
    validate_pending_commitment,
};

/// Accounts: challenger refund recipient, challenge, pending commitment, cluster, fee vault.
#[inline(never)]
pub fn process_mark_challenger_reveal_timeout(
    accounts: &[AccountView],
    data: &[u8],
) -> ProgramResult {
    let [challenger, challenge, pending, cluster, vault] =
        require_n_accounts!(accounts, 5);
    require!(data.is_empty(), ProgramError::InvalidInstructionData);
    require!(
        challenger.is_writable() && vault.is_writable(),
        ProgramError::Immutable
    );
    let mut commitment = PendingCommitment::decode_mut(pending)?;
    let mut record = Challenge::decode_mut(challenge)?;
    let state = commitment.as_view();
    let reveal = record.as_view();
    validate_pending_commitment(&state, pending, challenge)?;
    validate_challenge(&reveal, challenge, pending, challenger, &state)?;
    let bytes = cluster.try_borrow()?;
    validate_delegation_cluster(
        &DelegationCluster::decode(&bytes)?,
        cluster,
        &state,
        vault,
    )?;
    require!(
        Clock::get()?.slot > reveal.reveal_deadline_slot(),
        ProgramError::InvalidInstructionData
    );

    // CHECKPOINT: reuse the snapshotted matching-reveal penalty until timeout economics are set.
    settle_challenge_penalty(
        challenge,
        vault,
        challenger,
        reveal.challenger_stake_lamports(),
        state.match_penalty_bps(),
    )?;
    *record.status_mut() = CHALLENGE_STATUS_TERMINAL;
    *record.outcome_mut() = CHALLENGE_OUTCOME_REVEAL_TIMEOUT;
    *record.challenger_stake_lamports_mut() = 0;
    // CHECKPOINT: reopen the original window with its existing approvals and deadline.
    // Expiring the commitment instead would also require releasing its operator buffer.
    commitment.active_challenge_mut().set(None);
    *commitment.status_mut() = PENDING_COMMITMENT_STATUS_ACTIVE;
    Ok(())
}
