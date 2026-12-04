use delegation_program_interface as dpi;
use dpi::{
    error::DlpError, pda::DELEGATION_STATE_SEED, DelegationCluster,
    DelegationState, ResizeDelegatedAccountArgs, StateBuffer, SurplusVault,
    UndelegationRequester,
};
use pinocchio::{
    address::{address_eq, PDA_MARKER},
    error::ProgramError,
    sysvars::{rent::Rent, Sysvar},
    AccountView, ProgramResult,
};
use wheels::{
    layout::Decodable, require, require_ge, require_le, require_n_accounts,
    require_ne, require_owned_by, require_signer,
};

use crate::{
    legacy::processor::fast::utils::LamportsOperation,
    processor::internal::{
        validate_commit_state, validate_direct_cluster_policy,
        validate_surplus_vault,
    },
};

/// Resize a delegated account by one runtime-permitted step before finalization.
///
/// Growth may require multiple calls. Shrinking always completes in one call.
/// Every successful call keeps the cached rent reserve synchronized with the
/// account's resulting data length.
///
/// Separating this rare shared mutation from `CommitFinalize*` is also a core
/// design goal: the steady-state commit paths keep cluster-wide accounts
/// read-only or absent, allowing different delegated accounts in one cluster to
/// finalize in parallel.
///
/// Accounts:
/// 0: `[signer]`           current validator
/// 1: `[writable]`         delegated account
/// 2: `[writable]`         DelegationState PDA
/// 3: `[]`                 DelegationCluster PDA
/// 4: `[writable]`         cluster SurplusVault PDA
#[inline(never)]
pub fn process_resize_delegated_account(
    accounts: &[AccountView],
    data: &[u8],
) -> ProgramResult {
    let [
        current_validator, // force multi-line
        delegated_account,
        delegation_state,
        delegation_cluster,
        surplus_vault,
    ] = require_n_accounts!(accounts, 5);

    require_signer!(current_validator);
    require_owned_by!(delegated_account, &crate::fast::ID);
    require!(delegated_account.is_writable(), ProgramError::Immutable);

    let args = ResizeDelegatedAccountArgs::decode(data)?;
    require_le!(
        args.target_data_len() as usize,
        StateBuffer::MAX_ACCOUNT_DATA_LEN,
        ProgramError::InvalidInstructionData
    );

    let state_data = delegation_state.try_borrow()?;
    let state = DelegationState::decode(state_data.as_ref())?;
    let state_bump = [state.bump()];
    // The bump was validated when the PDA was initialized. Hash the complete
    // PDA preimage directly to avoid repeating the curve check.
    dpi::require_initialized_pda_fast!(
        delegation_state,
        &[
            DELEGATION_STATE_SEED,
            delegated_account.address().as_ref(),
            &state_bump,
            crate::fast::ID.as_ref(),
            PDA_MARKER,
        ],
        false
    );
    validate_commit_state(delegation_cluster, &state, args.commit_seq())?;

    // An owner request still needs the validator's final resize and commit. A
    // validator request means that final commit already authorized the exit.
    require_ne!(
        state.undelegation_requester(),
        UndelegationRequester::Validator.value(),
        DlpError::AlreadyUndelegated
    );

    let rent_reserve_lamports = state.rent_reserve_lamports();
    drop(state_data);

    let cluster_data = delegation_cluster.try_borrow()?;
    let cluster = DelegationCluster::decode(cluster_data.as_ref())?;
    validate_direct_cluster_policy(current_validator, &cluster)?;
    validate_surplus_vault(surplus_vault, &cluster, true)?;
    drop(cluster_data);

    require_ge!(
        delegated_account.lamports(),
        rent_reserve_lamports,
        DlpError::InvalidDelegatedState
    );

    let current_data_len = delegated_account.data_len();
    let target_data_len = args.target_data_len() as usize;
    if current_data_len == target_data_len {
        return Ok(());
    }

    let next_data_len = if current_data_len < target_data_len {
        current_data_len
            .saturating_add(pinocchio::account::MAX_PERMITTED_DATA_INCREASE)
            .min(target_data_len)
    } else {
        target_data_len
    };
    let rent = Rent::get()?;
    let next_rent_reserve_lamports = rent.try_minimum_balance(next_data_len)?;

    if next_rent_reserve_lamports > rent_reserve_lamports {
        let additional_rent = next_rent_reserve_lamports
            .checked_sub(rent_reserve_lamports)
            .ok_or(DlpError::Overflow)?;
        require_ge!(
            surplus_vault.lamports(),
            rent.try_minimum_balance(SurplusVault::DATA_LEN)?
                .checked_add(additional_rent)
                .ok_or(DlpError::Overflow)?,
            DlpError::InsufficientSurplusVaultBalance
        );
        surplus_vault.lamports_decrement_by(additional_rent)?;
        delegated_account.lamports_increment_by(additional_rent)?;
        delegated_account.resize(next_data_len)?;
    } else {
        let released_rent = rent_reserve_lamports
            .checked_sub(next_rent_reserve_lamports)
            .ok_or(DlpError::Overflow)?;
        delegated_account.resize(next_data_len)?;
        delegated_account.lamports_decrement_by(released_rent)?;
        surplus_vault.lamports_increment_by(released_rent)?;
    }

    DelegationState::decode_mut(delegation_state)?
        .rent_reserve_lamports_mut()
        .set(next_rent_reserve_lamports);

    Ok(())
}
