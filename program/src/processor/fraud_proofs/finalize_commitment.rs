use delegation_program_interface as dpi;
use dpi::{
    error::DlpError,
    pda::{
        CHALLENGE_SEED, DELEGATION_CLUSTER_SEED, PAYLOAD_BUFFER_SEED,
        PENDING_COMMITMENT_SEED,
    },
    Challenge, ChallengeView, DelegationCluster, DelegationState,
    FraudProofDelegationState, PayloadBuffer, PendingCommitment,
    PendingCommitmentView, UndelegationRequester,
    CHALLENGE_OUTCOME_CHALLENGER_CORRECT_OPERATOR_SLASHED,
    CHALLENGE_STATUS_TERMINAL, PENDING_COMMITMENT_STATUS_ACTIVE,
    PENDING_COMMITMENT_STATUS_FINALIZED,
    PENDING_COMMITMENT_STATUS_RESOLVED_CHALLENGER,
    PENDING_COMMITMENT_STATUS_RESOLVED_OPERATOR,
    RESOLVED_STATE_SOURCE_CHALLENGER_REVEAL,
    RESOLVED_STATE_SOURCE_OPERATOR_COMMITMENT,
};
use pinocchio::{
    address::Address,
    error::ProgramError,
    sysvars::{clock::Clock, Sysvar},
    AccountView, ProgramResult,
};
use wheels::{
    layout::Decodable, require, require_eq, require_eq_keys, require_ge,
    require_gt, require_n_accounts_with_optionals, require_signer,
};

use crate::{
    legacy::processor::fast::utils::{pda::top_up_pda_rent, LamportsOperation},
    processor::{
        internal::{delegation_state_header_mut, validate_surplus_vault},
        resize_with_vault_rent,
    },
    requires::{require_initialized_pda, require_owned_pda},
};

/// Finalize one approved account-state commitment.
///
/// Accounts:
/// 0: `[signer, writable]` selected state authority
///                          (operator for active/operator-correct; challenger
///                          for challenger-correct)
/// 1: `[writable]`         PendingCommitment PDA
/// 2: `[writable]`         delegated account
/// 3: `[writable]`         DelegationState PDA
/// 4: `[writable]`         selected and locked PayloadBuffer PDA
/// 5: `[]`                 DelegationCluster PDA
/// 6: `[writable]`         cluster SurplusVault PDA for rent changes
/// 7: `[]`                 system program for funding pre-vault state upgrades
/// 8: `[]`                 terminal Challenge PDA for challenger state, optional
#[inline(never)]
pub fn process_finalize_commitment(
    accounts: &[AccountView],
    data: &[u8],
) -> ProgramResult {
    let (
        [
            state_authority, // force multi-line
            pending_commitment,
            delegated_account,
            delegation_state,
            payload_buffer,
            delegation_cluster,
            surplus_vault,
            _system_program,
        ],
        optional_accounts,
    ) = require_n_accounts_with_optionals!(accounts, 8);

    let challenge = match optional_accounts.len() {
        0 => None,
        1 => Some(&optional_accounts[0]),
        _ => return Err(ProgramError::InvalidInstructionData),
    };

    require_eq!(data.len(), 0, ProgramError::InvalidInstructionData);
    require_signer!(state_authority);
    if !delegated_account.is_writable() {
        return Err(ProgramError::Immutable);
    }

    require_owned_pda(delegated_account, &crate::ID, "delegated account")?;
    require_owned_pda(pending_commitment, &crate::ID, "pending commitment")?;
    require_owned_pda(payload_buffer, &crate::ID, "payload buffer")?;
    if let Some(challenge) = challenge {
        require_owned_pda(challenge, &crate::ID, "challenge")?;
    }

    let pending_data = pending_commitment.try_borrow()?;
    let pending = PendingCommitment::decode(pending_data.as_ref())?;
    validate_pending_commitment(
        &pending,
        pending_commitment,
        delegated_account,
    )?;
    let challenge_data = challenge.map(AccountView::try_borrow).transpose()?;
    let challenge_state = challenge_data
        .as_ref()
        .map(|data| Challenge::decode(data.as_ref()))
        .transpose()?;

    // CHECKPOINT: A resolver decision makes the selected state immediately
    // finalizable, so resolved paths bypass the happy-path window and approval
    // checks.
    let selected_state =
        match (pending.status(), pending.resolved_state_source()) {
            (PENDING_COMMITMENT_STATUS_ACTIVE, None) => {
                // Finalize operator state after approval and the challenge window.
                require_eq!(
                    challenge.is_none(),
                    true,
                    ProgramError::InvalidInstructionData
                );
                require_eq_keys!(
                    pending.operator_identity(),
                    state_authority.address(),
                    DlpError::InvalidAuthority
                );
                validate_happy_path(&pending)?;
                SelectedState::from_pending(
                    &pending,
                    pending_commitment.address(),
                )
            }
            (
                PENDING_COMMITMENT_STATUS_RESOLVED_OPERATOR,
                Some(RESOLVED_STATE_SOURCE_OPERATOR_COMMITMENT),
            ) => {
                // Finalize operator state selected by the dispute resolver.
                require_eq!(
                    challenge.is_none(),
                    true,
                    ProgramError::InvalidInstructionData
                );
                require_eq_keys!(
                    pending.operator_identity(),
                    state_authority.address(),
                    DlpError::InvalidAuthority
                );
                SelectedState::from_pending(
                    &pending,
                    pending_commitment.address(),
                )
            }
            (
                PENDING_COMMITMENT_STATUS_RESOLVED_CHALLENGER,
                Some(RESOLVED_STATE_SOURCE_CHALLENGER_REVEAL),
            ) => {
                // Finalize challenger state selected by the dispute resolver.
                let challenge =
                    challenge.ok_or(ProgramError::NotEnoughAccountKeys)?;
                let challenge_state = challenge_state
                    .as_ref()
                    .ok_or(ProgramError::InvalidAccountData)?;
                validate_challenge(
                    challenge_state,
                    challenge,
                    pending_commitment,
                    state_authority,
                    payload_buffer,
                    &pending,
                )?;
                SelectedState::from_challenge(
                    challenge_state,
                    challenge.address(),
                )
            }
            _ => return Err(ProgramError::InvalidInstructionData),
        };

    let delegation_cluster_data = delegation_cluster.try_borrow()?;
    let delegation_cluster_state =
        DelegationCluster::decode(delegation_cluster_data.as_ref())?;
    validate_delegation_cluster(
        &delegation_cluster_state,
        delegation_cluster,
        &pending,
    )?;

    require_eq_keys!(
        pending.delegation_state(),
        delegation_state.address(),
        ProgramError::InvalidAccountData
    );
    let (reserve, opening_balance) = super::validate_fraud_proof_delegation(
        delegation_state,
        delegated_account,
        delegation_cluster,
        selected_state.owner,
        pending.commit_seq(),
        true,
    )?;

    let payload_buffer_data = payload_buffer.try_borrow()?;
    let raw_state = validate_payload_buffer(
        payload_buffer,
        payload_buffer_data.as_ref(),
        state_authority,
        selected_state.payload_generation,
        selected_state.data_hash,
        selected_state.payload_lock,
    )?;
    require_eq_keys!(
        selected_state.payload_buffer,
        payload_buffer.address(),
        ProgramError::InvalidAccountData
    );

    require_ge!(
        delegated_account.lamports(),
        reserve,
        DlpError::InsufficientRent
    );
    let pre_vault = delegation_state.data_len() == DelegationState::DATA_LEN;
    let size_changed = raw_state.len() != delegated_account.data_len();
    validate_surplus_vault(surplus_vault, &delegation_cluster_state, true)?;
    if pre_vault {
        // Earlier Challenge delegations kept surplus on the base account.
        // Move it to the vault once when upgrading this state.
        top_up_pda_rent(
            state_authority,
            delegation_state,
            FraudProofDelegationState::DATA_LEN,
        )?;
        delegation_state.resize(FraudProofDelegationState::DATA_LEN)?;
        // Base-layer deposits made after delegation stay with the account.
        let surplus = opening_balance
            .saturating_sub(reserve)
            .min(delegated_account.lamports() - reserve);
        delegated_account.lamports_decrement_by(surplus)?;
        surplus_vault.lamports_increment_by(surplus)?;
    }
    let reserve = if size_changed {
        resize_with_vault_rent(
            delegated_account,
            surplus_vault,
            reserve,
            raw_state.len(),
        )?
    } else {
        reserve
    };
    require_ge!(selected_state.lamports, reserve, DlpError::InsufficientRent);
    {
        let mut bytes = delegation_state.try_borrow_mut()?;
        let mut state = delegation_state_header_mut(&mut bytes)?;
        state.rent_reserve_lamports_mut().set(reserve);
        delegated_account
            .try_borrow_mut()?
            .copy_from_slice(raw_state);
        state.last_commit_seq_mut().set(pending.commit_seq());
        if pending.allow_undelegation() {
            *state.undelegation_requester_mut() =
                UndelegationRequester::Validator.value();
        }
    }
    FraudProofDelegationState::decode_mut(delegation_state)?
        .finalized_lamports_mut()
        .set(selected_state.lamports);
    drop(payload_buffer_data);

    drop(delegation_cluster_data);
    drop(pending_data);
    PayloadBuffer::decode_mut(payload_buffer)?
        .locked_by_mut()
        .set(None);
    *PendingCommitment::decode_mut(pending_commitment)?.status_mut() =
        PENDING_COMMITMENT_STATUS_FINALIZED;

    Ok(())
}

fn validate_pending_commitment(
    pending: &PendingCommitmentView<'_>,
    pending_commitment: &AccountView,
    delegated_account: &AccountView,
) -> ProgramResult {
    if pending.discriminator() != PendingCommitment::DISCRIMINATOR {
        return Err(ProgramError::InvalidAccountData);
    }

    let commit_seq_bytes = pending.commit_seq().to_le_bytes();
    require_initialized_pda(
        pending_commitment,
        &[
            PENDING_COMMITMENT_SEED,
            pending.account_pubkey().as_ref(),
            &commit_seq_bytes,
        ],
        &crate::ID,
        true,
        "pending commitment",
    )?;
    require_eq_keys!(
        pending.account_pubkey(),
        delegated_account.address(),
        DlpError::InvalidDelegatedAccount
    );
    require_eq!(
        pending.active_challenge().is_none(),
        true,
        ProgramError::InvalidInstructionData
    );

    Ok(())
}

fn validate_happy_path(pending: &PendingCommitmentView<'_>) -> ProgramResult {
    require_ge!(
        pending.approval_count(),
        pending.approval_threshold(),
        ProgramError::InvalidInstructionData
    );
    require_eq!(
        pending.approval_threshold(),
        1,
        ProgramError::InvalidAccountData
    );
    require_eq!(
        pending.selected_verifiers().len(),
        1,
        ProgramError::InvalidAccountData
    );
    require_eq!(
        pending
            .selected_verifiers()
            .get(0)
            .ok_or(ProgramError::InvalidAccountData)?
            .approved(),
        true,
        ProgramError::InvalidInstructionData
    );
    require_gt!(
        Clock::get()?.slot,
        pending.challenge_window_end_slot(),
        ProgramError::InvalidInstructionData
    );

    Ok(())
}

fn validate_delegation_cluster(
    delegation_cluster: &dpi::DelegationClusterView<'_>,
    delegation_cluster_account: &AccountView,
    pending: &PendingCommitmentView<'_>,
) -> ProgramResult {
    if delegation_cluster.discriminator() != DelegationCluster::DISCRIMINATOR {
        return Err(ProgramError::InvalidAccountData);
    }
    require_initialized_pda(
        delegation_cluster_account,
        &[
            DELEGATION_CLUSTER_SEED,
            delegation_cluster.cluster_id().as_ref(),
        ],
        &crate::ID,
        false,
        "delegation cluster",
    )?;
    require_eq_keys!(
        delegation_cluster_account.address(),
        pending.delegation_cluster(),
        ProgramError::InvalidAccountData
    );
    require!(
        delegation_cluster.challenge_config().is_some(),
        ProgramError::InvalidAccountData
    );

    Ok(())
}

fn validate_payload_buffer<'a>(
    payload_buffer_account: &AccountView,
    data: &'a [u8],
    state_authority: &AccountView,
    generation: u64,
    expected_data_hash: &[u8; 32],
    expected_lock: &Address,
) -> Result<&'a [u8], ProgramError> {
    let state = PayloadBuffer::decode(data)?;

    if state.discriminator() != PayloadBuffer::DISCRIMINATOR {
        return Err(ProgramError::InvalidAccountData);
    }
    require_eq_keys!(
        state.authority(),
        state_authority.address(),
        DlpError::InvalidAuthority
    );
    require_initialized_pda(
        payload_buffer_account,
        &[
            PAYLOAD_BUFFER_SEED,
            state_authority.address().as_ref(),
            state.buffer_id().as_ref(),
        ],
        &crate::ID,
        true,
        "payload buffer",
    )?;
    require_eq!(
        state.generation(),
        generation,
        ProgramError::InvalidInstructionData
    );
    require_eq_keys!(
        state.locked_by().ok_or(DlpError::PayloadBufferInUse)?,
        expected_lock,
        DlpError::PayloadBufferInUse
    );
    require_eq!(
        state.finalized(),
        true,
        ProgramError::InvalidInstructionData
    );
    require_eq!(
        state.payload().len(),
        state.total_len() as usize,
        ProgramError::InvalidInstructionData
    );
    require_eq!(
        state.data_hash(),
        expected_data_hash,
        ProgramError::InvalidInstructionData
    );

    Ok(state.payload().as_slice())
}

struct SelectedState<'a> {
    lamports: u64,
    owner: &'a Address,
    data_hash: &'a [u8; 32],
    payload_buffer: &'a Address,
    payload_generation: u64,
    payload_lock: &'a Address,
}

impl<'a> SelectedState<'a> {
    fn from_pending(
        pending: &'a PendingCommitmentView<'_>,
        payload_lock: &'a Address,
    ) -> Self {
        Self {
            lamports: pending.lamports(),
            owner: pending.owner(),
            data_hash: pending.data_hash(),
            payload_buffer: pending.operator_payload_buffer(),
            payload_generation: pending.operator_payload_generation(),
            payload_lock,
        }
    }

    fn from_challenge(
        challenge: &'a ChallengeView<'_>,
        payload_lock: &'a Address,
    ) -> Self {
        Self {
            lamports: challenge.challenger_lamports(),
            owner: challenge.challenger_owner(),
            data_hash: challenge.challenger_data_hash(),
            payload_buffer: challenge.challenger_payload_buffer(),
            payload_generation: challenge.challenger_payload_generation(),
            payload_lock,
        }
    }
}

fn validate_challenge(
    challenge: &ChallengeView<'_>,
    challenge_account: &AccountView,
    pending_commitment: &AccountView,
    state_authority: &AccountView,
    payload_buffer: &AccountView,
    pending: &PendingCommitmentView<'_>,
) -> ProgramResult {
    if challenge.discriminator() != Challenge::DISCRIMINATOR {
        return Err(ProgramError::InvalidAccountData);
    }

    let commit_seq_bytes = pending.commit_seq().to_le_bytes();
    require_initialized_pda(
        challenge_account,
        &[
            CHALLENGE_SEED,
            pending.account_pubkey().as_ref(),
            &commit_seq_bytes,
            challenge.challenger_identity().as_ref(),
        ],
        &crate::ID,
        false,
        "challenge",
    )?;
    require_eq!(
        challenge.status(),
        CHALLENGE_STATUS_TERMINAL,
        ProgramError::InvalidInstructionData
    );
    require_eq!(
        challenge.outcome(),
        CHALLENGE_OUTCOME_CHALLENGER_CORRECT_OPERATOR_SLASHED,
        ProgramError::InvalidInstructionData
    );
    require_eq_keys!(
        challenge.pending_commitment(),
        pending_commitment.address(),
        ProgramError::InvalidAccountData
    );
    require_eq!(
        challenge.state_commitment_hash(),
        pending.state_commitment_hash(),
        ProgramError::InvalidAccountData
    );
    require_eq_keys!(
        challenge.challenger_identity(),
        state_authority.address(),
        DlpError::InvalidAuthority
    );
    require_eq_keys!(
        challenge.challenger_payload_buffer(),
        payload_buffer.address(),
        ProgramError::InvalidAccountData
    );

    Ok(())
}
