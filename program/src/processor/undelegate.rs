use delegation_program_interface as dpi;
use dpi::{
    error::DlpError, pda::DELEGATION_STATE_SEED, DelegationCluster,
    DelegationState, SurplusVault, UndelegationRequester,
};
use pinocchio::{
    address::{Address, PDA_MARKER},
    error::ProgramError,
    sysvars::{rent::Rent, Sysvar},
    AccountView, ProgramResult,
};
use wheels::{
    require, require_eq_keys, require_ge, require_n_accounts, require_owned_by,
    require_signer,
};

use crate::{
    legacy::processor::fast::utils::{pda::close_pda, LamportsOperation},
    processor::internal::{return_account_to_owner, validate_surplus_vault},
};

/// Return a delegated account to its original owner.
///
/// Accounts:
/// 0: `[signer, writable]` current cluster validator
/// 1: `[writable]`         delegated account
/// 2: `[]`                 original owner program
/// 3: `[writable]`         DelegationState PDA and temporary data buffer
/// 4: `[]`                 DelegationCluster PDA
/// 5: `[writable]`         DelegationState rent payer
/// 6: `[writable]`         cluster SurplusVault PDA
#[inline(never)]
pub fn process_undelegate(
    accounts: &[AccountView],
    data: &[u8],
) -> ProgramResult {
    let [current_validator, delegated_account, owner_program, delegation_state, delegation_cluster, delegation_rent_payer, surplus_vault] =
        require_n_accounts!(accounts, 7);

    require!(data.is_empty(), ProgramError::InvalidInstructionData);
    require_signer!(current_validator);
    require!(current_validator.is_writable(), ProgramError::Immutable);
    require_owned_by!(delegated_account, &crate::fast::ID);
    require!(delegated_account.is_writable(), ProgramError::Immutable);
    require!(delegation_rent_payer.is_writable(), ProgramError::Immutable);
    require!(
        delegated_account.data_len()
            <= pinocchio::account::MAX_PERMITTED_DATA_INCREASE,
        DlpError::AccountDataTooLargeForUndelegation
    );

    let (state_bump, delegated_lamports, rent_reserve_lamports, direct_cluster) = {
        // SAFETY: No account-data reference is alive yet. The canonical state
        // address authenticated below makes it distinct from the delegated
        // account, and its stored cluster binding makes it distinct from the
        // cluster read later.
        let state_data = unsafe { delegation_state.borrow_unchecked() };
        require_ge!(
            state_data.len(),
            DelegationState::DATA_LEN,
            ProgramError::InvalidAccountData
        );
        // SAFETY: The length check covers the fixed prefix containing the bump.
        // Read it before trusting the unchecked view authenticated below.
        let state_bump =
            unsafe { *state_data.get_unchecked(DelegationState::OFFSET_BUMP) };
        {
            let state_bump_seed = [state_bump];
            let expected_state_address = solana_sha256_hasher::hashv(&[
                DELEGATION_STATE_SEED,
                delegated_account.address().as_ref(),
                &state_bump_seed,
                crate::fast::ID.as_ref(),
                PDA_MARKER,
            ])
            .to_bytes();
            // SAFETY: Address is transparent over [u8; 32].
            let expected_state_address =
                unsafe { &*expected_state_address.as_ptr().cast::<Address>() };
            require_eq_keys!(
                @no_key_logs;
                delegation_state.address(),
                expected_state_address,
                ProgramError::InvalidSeeds
            );
        }
        require_owned_by!(delegation_state, &crate::fast::ID);
        require!(delegation_state.is_writable(), ProgramError::Immutable);
        // SAFETY: The authenticated PDA's fixed namespace proves the account
        // type and delegated-account binding. Delegate initializes the complete
        // fixed layout, and later instructions preserve it.
        let state = unsafe { DelegationState::decode_unchecked(state_data) };
        require_eq_keys!(
            @no_key_logs;
            state.delegation_cluster(),
            delegation_cluster.address(),
            ProgramError::InvalidAccountData
        );
        require_eq_keys!(
            @no_key_logs;
            state.original_owner(),
            owner_program.address(),
            ProgramError::InvalidAccountOwner
        );
        require_eq_keys!(
            @no_key_logs;
            state.rent_payer(),
            delegation_rent_payer.address(),
            DlpError::InvalidReimbursementAddressForDelegationRent
        );
        match state.undelegation_requester() {
            value if value == UndelegationRequester::Validator.value() => {}
            value if value == UndelegationRequester::None.value() => {
                return Err(DlpError::NotUndelegatable.into());
            }
            value if value == UndelegationRequester::OwnerProgram.value() => {
                return Err(DlpError::OwnerRequestedUndelegation.into());
            }
            _ => return Err(ProgramError::InvalidAccountData),
        }

        // SAFETY: The authenticated state binds a cluster distinct from
        // itself, and only immutable cluster data is accessed in this scope.
        let cluster_data = unsafe { delegation_cluster.borrow_unchecked() };
        require_ge!(
            cluster_data.len(),
            DelegationCluster::MIN_DATA_LEN,
            ProgramError::InvalidAccountData
        );
        // SAFETY: The canonical DelegationState binds the exact cluster that
        // Delegate fully validated, clusters are not closeable, and the fixed
        // prefix is complete. The cluster mode below selects the settlement
        // model without changing authentication.
        let cluster =
            unsafe { DelegationCluster::decode_unchecked(cluster_data) };
        require_eq_keys!(
            @no_key_logs;
            cluster.current_validator(),
            current_validator.address(),
            DlpError::InvalidAuthority
        );

        (
            state_bump,
            state.delegated_lamports(),
            state.rent_reserve_lamports(),
            cluster.challenge_config().is_none(),
        )
    };

    require_ge!(
        delegated_account.lamports(),
        if direct_cluster {
            rent_reserve_lamports
        } else {
            delegated_lamports
        },
        DlpError::InvalidDelegatedState
    );

    validate_surplus_vault(surplus_vault, delegation_cluster, true)?;
    if direct_cluster {
        settle_exit_lamports(
            delegated_account,
            surplus_vault,
            delegated_lamports,
            rent_reserve_lamports,
        )?;
    }

    if !delegated_account.is_data_empty() {
        require!(owner_program.executable(), ProgramError::InvalidAccountData);
    }

    return_account_to_owner(
        delegated_account,
        owner_program,
        delegation_state,
        surplus_vault,
        state_bump,
    )?;
    close_pda(delegation_state, delegation_rent_payer)
}

fn settle_exit_lamports(
    delegated_account: &AccountView,
    surplus_vault: &AccountView,
    delegated_lamports: u64,
    rent_reserve_lamports: u64,
) -> ProgramResult {
    match delegated_lamports.cmp(&rent_reserve_lamports) {
        core::cmp::Ordering::Greater => {
            let payout = delegated_lamports
                .checked_sub(rent_reserve_lamports)
                .ok_or(DlpError::Overflow)?;
            require_ge!(
                surplus_vault.lamports(),
                Rent::get()?
                    .try_minimum_balance(SurplusVault::DATA_LEN)?
                    .checked_add(payout)
                    .ok_or(DlpError::Overflow)?,
                DlpError::InsufficientSurplusVaultBalance
            );
            surplus_vault.lamports_decrement_by(payout)?;
            delegated_account.lamports_increment_by(payout)
        }
        core::cmp::Ordering::Less => {
            let returned_reserve = rent_reserve_lamports
                .checked_sub(delegated_lamports)
                .ok_or(DlpError::Overflow)?;
            delegated_account.lamports_decrement_by(returned_reserve)?;
            surplus_vault.lamports_increment_by(returned_reserve)
        }
        core::cmp::Ordering::Equal => Ok(()),
    }
}
