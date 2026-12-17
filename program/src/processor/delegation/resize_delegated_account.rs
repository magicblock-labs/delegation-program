use delegation_program_interface as dpi;
use dpi::{
    error::DlpError, pda::DELEGATION_STATE_SEED, DelegationCluster,
    DelegationState, ResizeDelegatedAccountArgs, SurplusVault,
    UndelegationRequester,
};
use pinocchio::{
    address::{address_eq, PDA_MARKER},
    error::ProgramError,
    sysvars::{rent::Rent, Sysvar},
    AccountView, ProgramResult,
};
use solana_system_interface::MAX_PERMITTED_DATA_LENGTH;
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

/// Resizes a delegated account before its next commit is finalized.
///
/// The first call provides the commit sequence and final target length. The
/// instruction records them in DelegationState and performs the first resize
/// step. If growth needs more than one call, later calls reuse the stored values
/// and therefore contain no additional instruction data. Shrinking completes in
/// one call.
///
/// # Guarantees
///
/// The stored resize arguments remain until the matching
/// `CommitInline` or `CommitStaged` succeeds. Together,
/// `ResizeDelegatedAccount`, the Direct commit instructions, and
/// `Undelegate` guarantee that:
///
/// - later resize calls cannot replace the stored sequence or target;
/// - finalization must use that sequence and reach the complete target length;
/// - a different resize operation cannot begin while one is pending;
/// - `Undelegate` cannot return the account while a resize is pending;
/// - successful finalization clears the stored arguments, while a failed
///   transaction leaves the previous state unchanged.
///
/// Each resize step moves rent between the delegated account and SurplusVault
/// and keeps the cached rent reserve in sync with the resulting account length.
///
/// # Design goal: preserve commit parallelism
///
/// Resizing may move rent through the cluster's shared SurplusVault. Performing
/// that work inside either Direct commit instruction would force otherwise
/// independent commits
/// to run one at a time because they would write to the same account. Keeping
/// it in this separate instruction lets normal commits avoid writable
/// cluster-wide accounts, so different delegated accounts in the same cluster
/// can finalize in parallel.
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
    require_owned_by!(delegated_account, &crate::ID);
    require!(delegated_account.is_writable(), ProgramError::Immutable);

    let mut state = DelegationState::decode_mut(delegation_state)?;
    let state_bump = [state.as_view().bump()];
    // The bump was validated when the PDA was initialized. Hash the complete
    // PDA preimage directly to avoid repeating the curve check.
    dpi::require_initialized_pda_fast!(
        delegation_state,
        &[
            DELEGATION_STATE_SEED,
            delegated_account.address().as_ref(),
            &state_bump,
            crate::ID.as_ref(),
            PDA_MARKER,
        ],
        false
    );
    let current_data_len = delegated_account.data_len();
    let resize_args = state
        .as_view()
        .resize_args()
        .map(|args| (args.commit_seq(), args.target_data_len() as usize));
    let (commit_seq, target_data_len) =
        if let Some((commit_seq, target_data_len)) = resize_args {
            require!(data.is_empty(), ProgramError::InvalidInstructionData);
            (commit_seq, target_data_len)
        } else {
            require!(
                data.len() == ResizeDelegatedAccountArgs::DATA_LEN,
                ProgramError::InvalidInstructionData
            );
            // SAFETY: The exact-length check covers both fixed-size fields.
            let args =
                unsafe { ResizeDelegatedAccountArgs::decode_unchecked(data) };
            let target_data_len = args.target_data_len() as usize;
            require_ne!(
                current_data_len,
                target_data_len,
                ProgramError::InvalidInstructionData
            );
            state
                .resize_args_mut()
                .set(Some(&ResizeDelegatedAccountArgs {
                    commit_seq: args.commit_seq(),
                    target_data_len: args.target_data_len(),
                }))?;
            (args.commit_seq(), target_data_len)
        };
    require_le!(
        target_data_len,
        MAX_PERMITTED_DATA_LENGTH as usize,
        ProgramError::InvalidInstructionData
    );
    validate_commit_state(delegation_cluster, &state.as_view(), commit_seq)?;

    // An owner request still needs the validator's final resize and commit. A
    // validator request means that final commit already authorized the exit.
    require_ne!(
        state.as_view().undelegation_requester(),
        UndelegationRequester::Validator.value(),
        DlpError::AlreadyUndelegated
    );

    let rent_reserve_lamports = state.as_view().rent_reserve_lamports();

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
    let next_rent_reserve_lamports = resize_with_vault_rent(
        delegated_account,
        surplus_vault,
        rent_reserve_lamports,
        next_data_len,
    )?;
    state
        .rent_reserve_lamports_mut()
        .set(next_rent_reserve_lamports);

    Ok(())
}

/// Funds growth or returns released rent before the new account size is applied.
pub(crate) fn resize_with_vault_rent(
    delegated_account: &AccountView,
    surplus_vault: &AccountView,
    rent_reserve_lamports: u64,
    next_data_len: usize,
) -> Result<u64, ProgramError> {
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

    Ok(next_rent_reserve_lamports)
}
