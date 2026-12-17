use delegation_program_interface as dpi;
use dpi::{
    error::DlpError,
    pda::{DELEGATION_STATE_SEED, PAYLOAD_BUFFER_SEED},
    DelegationCluster, DelegationState, FraudProofDelegationState,
    PayloadBuffer, SurplusVault, UndelegateArgs, UndelegationRequester,
};
use pinocchio::{
    address::{address_eq, Address, PDA_MARKER},
    error::ProgramError,
    sysvars::{rent::Rent, Sysvar},
    AccountView, ProgramResult,
};
use wheels::{
    layout::Decodable, require, require_eq, require_eq_keys, require_ge,
    require_n_accounts_with_optionals, require_owned_by, require_signer,
};

use crate::{
    legacy::processor::fast::utils::{pda::close_pda, LamportsOperation},
    processor::internal::{return_account_to_owner, validate_surplus_vault},
};

/// Return a delegated account to its original owner.
///
/// Direct clusters settle the balance supplied by the current validator. Challenge
/// clusters settle the balance selected by fraud-proof finalization.
///
/// Ordinary-size accounts reuse `DelegationState` as the temporary byte buffer
/// passed to the owner callback. If the account exceeds Solana's one-instruction
/// data-growth limit, the caller must instead provide a finalized `PayloadBuffer`
/// containing the current account bytes. That buffer is transport only: its
/// authority must be the current validator, regardless of which state won an
/// earlier fraud-proof dispute.
///
/// Buffered undelegation only consumes the selected generation. The caller may
/// reuse the buffer or close it after this instruction succeeds.
///
/// Accounts:
/// 0: `[signer, writable]` current cluster validator
/// 1: `[writable]`         delegated account
/// 2: `[]`                 original owner program
/// 3: `[writable]`         DelegationState PDA and temporary data buffer
/// 4: `[]`                 DelegationCluster PDA
/// 5: `[writable]`         DelegationState rent payer
/// 6: `[writable]`         cluster SurplusVault PDA
/// 7: `[optional]`          finalized full-state PayloadBuffer
#[inline(never)]
pub fn process_undelegate(
    accounts: &[AccountView],
    data: &[u8],
) -> ProgramResult {
    let (
        [
            current_validator, // force multi-line
            delegated_account,
            owner_program,
            delegation_state,
            delegation_cluster,
            delegation_rent_payer,
            surplus_vault,
        ],
        optional_accounts,
    ) = require_n_accounts_with_optionals!(accounts, 7);

    require!(
        data.len() == UndelegateArgs::DATA_LEN,
        ProgramError::InvalidInstructionData
    );
    // SAFETY: The exact-length check covers this entirely fixed-size layout.
    let args = unsafe { UndelegateArgs::decode_unchecked(data) };
    require_signer!(current_validator);
    require!(current_validator.is_writable(), ProgramError::Immutable);
    require_owned_by!(delegated_account, &crate::ID);
    require!(delegated_account.is_writable(), ProgramError::Immutable);
    require!(delegation_rent_payer.is_writable(), ProgramError::Immutable);
    let payload_generation = args.payload_generation();
    let payload_buffer = match (payload_generation, optional_accounts) {
        (None, []) => {
            require!(
                delegated_account.data_len()
                    <= pinocchio::account::MAX_PERMITTED_DATA_INCREASE,
                DlpError::AccountDataTooLargeForUndelegation
            );
            None
        }
        (Some(generation), [payload_buffer]) => {
            validate_undelegation_payload_buffer(
                current_validator,
                delegated_account,
                payload_buffer,
                generation,
            )?;
            Some(payload_buffer)
        }
        _ => return Err(ProgramError::InvalidInstructionData),
    };

    let (state_bump, rent_reserve_lamports, settlement_lamports) = {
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
                crate::ID.as_ref(),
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
        require_owned_by!(delegation_state, &crate::ID);
        require!(delegation_state.is_writable(), ProgramError::Immutable);
        // SAFETY: The authenticated PDA's fixed namespace proves the account
        // type and delegated-account binding. Delegate initializes the complete
        // fixed layout, and later instructions preserve it.
        let state = unsafe {
            DelegationState::decode_unchecked(
                &state_data[..DelegationState::DATA_LEN],
            )
        };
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
        require!(
            state.resize_args().is_none(),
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
        validate_surplus_vault(surplus_vault, &cluster, true)?;

        (
            state_bump,
            state.rent_reserve_lamports(),
            if cluster.challenge_config().is_none() {
                Some(args.settlement_lamports())
            } else if state_data.len() == DelegationState::DATA_LEN {
                // Pre-vault Challenge delegations already hold their entire balance.
                None
            } else {
                Some(
                    FraudProofDelegationState::decode(state_data)?
                        .finalized_lamports(),
                )
            },
        )
    };

    require_ge!(
        delegated_account.lamports(),
        rent_reserve_lamports,
        DlpError::InvalidDelegatedState
    );

    if let Some(settlement_lamports) = settlement_lamports {
        settle_exit_lamports(
            delegated_account,
            surplus_vault,
            settlement_lamports,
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
        payload_buffer,
        surplus_vault,
        state_bump,
    )?;
    close_pda(delegation_state, delegation_rent_payer)
}

fn validate_undelegation_payload_buffer(
    current_validator: &AccountView,
    delegated_account: &AccountView,
    payload_buffer: &AccountView,
    generation: u64,
) -> ProgramResult {
    require_owned_by!(payload_buffer, &crate::ID);

    let payload_buffer_data = payload_buffer.try_borrow()?;
    let state = PayloadBuffer::decode(payload_buffer_data.as_ref())?;
    let payload_buffer_bump = [state.bump()];
    dpi::require_initialized_pda_fast!(
        payload_buffer,
        &[
            PAYLOAD_BUFFER_SEED,
            current_validator.address().as_ref(),
            state.buffer_id().as_ref(),
            &payload_buffer_bump,
            crate::ID.as_ref(),
            PDA_MARKER,
        ],
        false
    );
    require_eq!(
        &state.discriminator(),
        &PayloadBuffer::DISCRIMINATOR,
        ProgramError::InvalidAccountData
    );
    require_eq_keys!(
        state.authority(),
        current_validator.address(),
        DlpError::InvalidAuthority
    );
    require_eq!(
        state.generation(),
        generation,
        ProgramError::InvalidInstructionData
    );
    require_eq!(
        state.locked_by().is_none(),
        true,
        DlpError::PayloadBufferInUse
    );
    require!(state.finalized(), ProgramError::InvalidAccountData);
    require_eq!(
        state.total_len() as usize,
        delegated_account.data_len(),
        ProgramError::InvalidAccountData
    );
    require_eq!(
        state.payload().len(),
        delegated_account.data_len(),
        ProgramError::InvalidAccountData
    );
    require!(
        state.payload().as_slice() == delegated_account.try_borrow()?.as_ref(),
        ProgramError::InvalidAccountData
    );
    Ok(())
}

fn settle_exit_lamports(
    delegated_account: &AccountView,
    surplus_vault: &AccountView,
    settlement_lamports: u64,
    rent_reserve_lamports: u64,
) -> ProgramResult {
    let payout_lamports = settlement_lamports
        .checked_sub(rent_reserve_lamports)
        .ok_or(DlpError::InvalidDelegatedState)?;
    if payout_lamports == 0 {
        return Ok(());
    }

    require_ge!(
        surplus_vault.lamports(),
        Rent::get()?
            .try_minimum_balance(SurplusVault::DATA_LEN)?
            .checked_add(payout_lamports)
            .ok_or(DlpError::Overflow)?,
        DlpError::InsufficientSurplusVaultBalance
    );
    surplus_vault.lamports_decrement_by(payout_lamports)?;
    delegated_account.lamports_increment_by(payout_lamports)
}
