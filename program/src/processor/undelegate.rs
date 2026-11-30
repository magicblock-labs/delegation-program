use delegation_program_interface as dpi;
use dpi::{
    error::DlpError,
    pda::{DELEGATION_STATE_SEED, UNDELEGATE_BUFFER_SEED},
    DelegationCluster, DelegationState, UndelegateArgs, UndelegationRequester,
};
use pinocchio::{
    address::{Address, PDA_MARKER},
    error::ProgramError,
    AccountView, ProgramResult,
};
use wheels::{
    layout::Decodable, require, require_eq_keys, require_ge,
    require_n_accounts, require_owned_by, require_signer,
};

use crate::{
    legacy::processor::fast::utils::pda::close_pda,
    processor::internal::{
        return_account_to_owner, write_owner_callback_data,
        MAX_OWNER_CALLBACK_DATA_LEN,
    },
    requires::{require_uninitialized_account, StandardCtx},
};

/// Return a delegated account to its original owner.
///
/// Accounts:
/// 0: `[signer, writable]` current cluster validator and buffer rent payer
/// 1: `[writable]`         delegated account
/// 2: `[]`                 original owner program
/// 3: `[writable]`         temporary undelegation buffer PDA
/// 4: `[writable]`         DelegationState PDA
/// 5: `[]`                 DelegationCluster PDA
/// 6: `[writable]`         DelegationState rent payer
/// 7: `[]`                 system program, forwarded to the owner callback
#[inline(never)]
pub fn process_undelegate(
    accounts: &[AccountView],
    data: &[u8],
) -> ProgramResult {
    let [current_validator, delegated_account, owner_program, undelegate_buffer, delegation_state, delegation_cluster, delegation_rent_payer, system_program] =
        require_n_accounts!(accounts, 8);

    require_signer!(current_validator);
    require!(current_validator.is_writable(), ProgramError::Immutable);
    require_owned_by!(delegated_account, &crate::fast::ID);
    require!(delegated_account.is_writable(), ProgramError::Immutable);
    require!(delegation_rent_payer.is_writable(), ProgramError::Immutable);
    require_eq_keys!(
        @no_key_logs;
        system_program.address(),
        &pinocchio_system::ID,
        ProgramError::IncorrectProgramId
    );

    let args = UndelegateArgs::decode(data)?;
    require!(
        delegated_account.data_len()
            <= pinocchio::account::MAX_PERMITTED_DATA_INCREASE,
        DlpError::AccountDataTooLargeForUndelegation
    );

    // SAFETY: No account-data reference is alive yet. The canonical state
    // address authenticated below makes it distinct from the delegated account
    // and undelegation buffer, and its stored cluster binding makes it distinct
    // from the cluster read later.
    let state_data = unsafe { delegation_state.borrow_unchecked() };
    require_ge!(
        state_data.len(),
        DelegationState::MIN_DATA_LEN,
        ProgramError::InvalidAccountData
    );
    // SAFETY: The length check covers the fixed prefix containing the bump.
    // Read it before trusting the unchecked view authenticated below.
    let state_bump =
        unsafe { [*state_data.get_unchecked(DelegationState::OFFSET_BUMP)] };
    {
        let expected_state_address = solana_sha256_hasher::hashv(&[
            DELEGATION_STATE_SEED,
            delegated_account.address().as_ref(),
            &state_bump,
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
    // SAFETY: The authenticated PDA's fixed namespace proves the account type,
    // and its delegated-account seed proves the serialized account binding.
    // Delegate initializes the full layout and later instructions preserve it.
    // `write_owner_callback_data` validates the variable seed tail before use.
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
    require_ge!(
        delegated_account.lamports(),
        state.lamports(),
        DlpError::InvalidDelegatedState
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
    let mut callback_data =
        core::mem::MaybeUninit::<[u8; MAX_OWNER_CALLBACK_DATA_LEN]>::uninit();
    // SAFETY: The authenticated state was initialized by Delegate, which caps
    // the seed count and every seed length. The destination provides the full
    // maximum callback size required by the unchecked encoder.
    let callback_data_len = unsafe {
        write_owner_callback_data(
            &state,
            callback_data.as_mut_ptr().cast::<u8>(),
        )?
    };

    // SAFETY: The authenticated state binds a cluster distinct from itself, and
    // only immutable cluster data is accessed before this slice expires.
    let cluster_data = unsafe { delegation_cluster.borrow_unchecked() };
    require_ge!(
        cluster_data.len(),
        DelegationCluster::MIN_DATA_LEN,
        ProgramError::InvalidAccountData
    );
    // SAFETY: The canonical DelegationState binds the exact cluster that
    // Delegate fully validated, clusters are not closeable, and the fixed
    // prefix is complete. Deriving the cluster PDA again would only repeat a
    // 1,500-CU check. This is independent of whether the cluster uses Direct or
    // fraud-proofs settlement.
    let cluster = unsafe { DelegationCluster::decode_unchecked(cluster_data) };
    require_eq_keys!(
        @no_key_logs;
        cluster.current_validator(),
        current_validator.address(),
        DlpError::InvalidAuthority
    );
    let undelegate_buffer_bump = [args.undelegate_buffer_bump()];
    {
        let expected_buffer_address = solana_sha256_hasher::hashv(&[
            UNDELEGATE_BUFFER_SEED,
            delegated_account.address().as_ref(),
            &undelegate_buffer_bump,
            crate::fast::ID.as_ref(),
            PDA_MARKER,
        ])
        .to_bytes();
        // SAFETY: Address is transparent over [u8; 32].
        let expected_buffer_address =
            unsafe { &*expected_buffer_address.as_ptr().cast::<Address>() };
        require_eq_keys!(
            @no_key_logs;
            undelegate_buffer.address(),
            expected_buffer_address,
            ProgramError::InvalidSeeds
        );
    }
    require!(undelegate_buffer.is_writable(), ProgramError::Immutable);
    require_uninitialized_account(
        undelegate_buffer,
        true,
        StandardCtx::new("undelegation buffer"),
    )?;
    if !delegated_account.is_data_empty() {
        require!(owner_program.executable(), ProgramError::InvalidAccountData);
    }

    return_account_to_owner(
        current_validator,
        delegated_account,
        owner_program,
        undelegate_buffer,
        system_program,
        args.undelegate_buffer_bump(),
        // SAFETY: The encoder initialized exactly this prefix.
        unsafe {
            core::slice::from_raw_parts(
                callback_data.as_ptr().cast::<u8>(),
                callback_data_len,
            )
        },
    )?;
    close_pda(delegation_state, delegation_rent_payer)
}
