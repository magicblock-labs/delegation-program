use dlp_api::{compat::borsh, require_eq_keys};
use pinocchio::{
    address::{address_eq, Address},
    cpi::{invoke_signed, Signer},
    error::ProgramError,
    instruction::{seeds, InstructionAccount, InstructionView},
    sysvars::{rent::Rent, Sysvar},
    AccountView, ProgramResult,
};
use pinocchio_log::log;
use pinocchio_system::instructions as system;

use super::to_pinocchio_program_error;
#[cfg(feature = "log-cost")]
use crate::compute;
use crate::{
    consts::{
        COMMIT_FEE_LAMPORTS, EXTERNAL_UNDELEGATE_DISCRIMINATOR,
        SESSION_FEE_LAMPORTS,
    },
    error::DlpError,
    pda,
    processor::fast::utils::pda::{
        close_pda, close_pda_with_fees, create_pda, AccountSpace,
    },
    require_n_accounts_with_optionals,
    requires::{
        require_initialized_delegation_metadata, require_initialized_pda,
        require_initialized_protocol_fees_vault,
        require_initialized_validator_fees_vault, require_owned_pda,
        require_signer, require_uninitialized_pda, CommitRecordCtx,
        CommitStateAccountCtx, UndelegateBufferCtx,
    },
    state::{
        DelegationMetadata, DelegationRecord, UndelegationRequest,
        UndelegationRequester,
    },
};

/// Undelegate a delegated account
///
/// Accounts:
///
///  0: `[signer]`   the validator account
///  1: `[writable]` the delegated account
///  2: `[]`         the owner program of the delegated account
///  3: `[writable]` the undelegate buffer PDA we use to store the data temporarily
///  4: `[]`         the commit state PDA
///  5: `[]`         the commit record PDA
///  6: `[writable]` the delegation record PDA
///  7: `[writable]` the delegation metadata PDA
///  8: `[writable]` the delegation rent payer account
///  9: `[writable]` the protocol fees vault account
/// 10: `[writable]` the validator fees vault account
/// 11: `[]`         the system program (TODO (snawaz): soon to be removed from the requirement)
///
/// Requirements:
///
/// - delegated account is owned by delegation program
/// - delegation record is initialized
/// - delegation metadata is initialized
/// - protocol fees vault is initialized
/// - validator fees vault is initialized
/// - commit state is uninitialized
/// - commit record is uninitialized
/// - undelegation has been requested for the delegated account
/// - owner program account matches the owner in the delegation record
/// - delegation rent payer account matches the rent payer in the delegation metadata
///
/// Steps:
///
/// - Close the delegation metadata
/// - Close the delegation record
/// - If delegated account has no data, assign to prev owner (and stop here)
/// - If there's data, create an "undelegate_buffer" and store the data in it
/// - Close the original delegated account into its delegation record
/// - CPI to the original owner to re-open the PDA with the original owner and the new state
/// - CPI will be signed by the undelegation buffer PDA and by the delegation record PDA,
///   which pays for the PDA, and will call the external program using the discriminator
///   EXTERNAL_UNDELEGATE_DISCRIMINATOR
/// - Verify that the new state is the same as the committed state
/// - Close the undelegation buffer PDA
pub fn process_undelegate(
    _program_id: &Address,
    accounts: &[AccountView],
    _data: &[u8],
) -> ProgramResult {
    let (
        [
            validator, // force multi-line
            delegated_account,
            owner_program,
            undelegate_buffer_account,
            commit_state_account,
            commit_record_account,
            delegation_record_account,
            delegation_metadata_account,
            delegation_rent_payer,
            fees_vault,
            validator_fees_vault,
            system_program,
        ],
        optional_accounts,
    ) = require_n_accounts_with_optionals!(accounts, 12);

    let request_account = match optional_accounts.len() {
        0 => None,
        1 => Some(&optional_accounts[0]),
        _ => return Err(ProgramError::InvalidInstructionData),
    };

    if let Some(undelegation_request_account) = request_account {
        require_valid_undelegation_request(
            delegated_account,
            undelegation_request_account,
        )?;
    };

    // Check accounts
    require_signer(validator, "validator")?;
    require_owned_pda(
        delegated_account,
        &crate::fast::ID,
        "delegated account",
    )?;
    let delegation_record_bump = require_initialized_pda(
        delegation_record_account,
        &[
            pda::DELEGATION_RECORD_TAG,
            delegated_account.address().as_ref(),
        ],
        &crate::fast::ID,
        true,
        "delegation record",
    )?;
    require_initialized_delegation_metadata(
        delegated_account,
        delegation_metadata_account,
        true,
    )?;
    require_initialized_protocol_fees_vault(fees_vault, true)?;
    require_initialized_validator_fees_vault(
        validator,
        validator_fees_vault,
        true,
    )?;

    // Make sure there is no pending commits to be finalized before this call
    require_uninitialized_pda(
        commit_state_account,
        &[pda::COMMIT_STATE_TAG, delegated_account.address().as_ref()],
        &crate::fast::ID,
        false,
        CommitStateAccountCtx,
    )?;
    require_uninitialized_pda(
        commit_record_account,
        &[pda::COMMIT_RECORD_TAG, delegated_account.address().as_ref()],
        &crate::fast::ID,
        false,
        CommitRecordCtx,
    )?;

    // Load delegation record
    let delegation_record_data = delegation_record_account.try_borrow()?;
    let delegation_record =
        DelegationRecord::try_from_bytes_with_discriminator(
            &delegation_record_data,
        )
        .map_err(to_pinocchio_program_error)?;

    require_eq_keys!(
        &delegation_record.authority,
        validator.address(),
        DlpError::InvalidAuthority
    );

    // Check passed owner and owner stored in the delegation record match
    if !address_eq(
        &delegation_record.owner.to_bytes().into(),
        owner_program.address(),
    ) {
        log!("Expected delegation record owner to be : ");
        Address::from(delegation_record.owner.to_bytes()).log();
        log!("but got : ");
        owner_program.address().log();
        return Err(ProgramError::InvalidAccountOwner);
    }

    // Load delegated account metadata
    let delegation_metadata_data = delegation_metadata_account.try_borrow()?;
    let delegation_metadata =
        DelegationMetadata::try_from_bytes_with_discriminator(
            &delegation_metadata_data,
        )
        .map_err(to_pinocchio_program_error)?;
    let delegation_last_commit_id = delegation_metadata.last_commit_id;

    // Check if undelegation has been requested for the delegated account.
    if delegation_metadata.undelegation_requester == UndelegationRequester::None
    {
        log!("delegation metadata has no undelegation requester: ");
        delegation_metadata_account.address().log();
        return Err(DlpError::NotUndelegatable.into());
    }
    if delegation_metadata.undelegation_requester
        == UndelegationRequester::OwnerProgram
        && request_account.is_none()
    {
        return Err(DlpError::MissingUndelegationRequest.into());
    }

    // Check if the rent payer is correct
    if !address_eq(
        &delegation_metadata.rent_payer.to_bytes().into(),
        delegation_rent_payer.address(),
    ) {
        log!("Expected rent payer to be : ");
        Address::from(delegation_metadata.rent_payer.to_bytes()).log();
        log!("but got : ");
        delegation_rent_payer.address().log();
        return Err(
            DlpError::InvalidReimbursementAddressForDelegationRent.into()
        );
    }

    // Dropping delegation references
    drop(delegation_record_data);
    drop(delegation_metadata_data);

    // If there is no data, we can just assign the owner back and we're done
    if delegated_account.is_data_empty() {
        // TODO - we could also do this fast-path if the data was non-empty but zeroed-out
        unsafe {
            delegated_account.assign(owner_program.address());
        }
        process_delegation_cleanup(
            delegation_record_account,
            delegation_metadata_account,
            delegation_rent_payer,
            fees_vault,
            validator_fees_vault,
            delegation_last_commit_id,
        )?;
        if let Some(undelegation_request_account) = request_account {
            close_pda(undelegation_request_account, delegation_rent_payer)?;
        }
        return Ok(());
    }

    // Initialize the undelegation buffer PDA
    let undelegate_buffer_bump: u8 = require_uninitialized_pda(
        undelegate_buffer_account,
        &[
            pda::UNDELEGATE_BUFFER_TAG,
            delegated_account.address().as_ref(),
        ],
        &crate::fast::ID,
        true,
        UndelegateBufferCtx,
    )?;

    create_pda(
        undelegate_buffer_account,
        &crate::fast::ID,
        AccountSpace::CurrentRent(delegated_account.data_len()),
        &[Signer::from(&seeds!(
            pda::UNDELEGATE_BUFFER_TAG,
            delegated_account.address().as_ref(),
            &[undelegate_buffer_bump]
        ))],
        validator,
    )?;

    // Copy data in the undelegation buffer PDA
    (*undelegate_buffer_account.try_borrow_mut()?)
        .copy_from_slice(&delegated_account.try_borrow()?);

    // Call a CPI to the owner program to give it back the new state
    process_undelegation_with_cpi(
        delegated_account,
        owner_program,
        undelegate_buffer_account,
        undelegate_buffer_bump,
        delegation_record_account,
        delegation_record_bump,
        delegation_metadata,
        system_program,
    )?;

    // Done, close undelegation buffer
    close_pda(undelegate_buffer_account, validator)?;

    // Closing delegation accounts
    process_delegation_cleanup(
        delegation_record_account,
        delegation_metadata_account,
        delegation_rent_payer,
        fees_vault,
        validator_fees_vault,
        delegation_last_commit_id,
    )?;
    if let Some(undelegation_request_account) = request_account {
        close_pda(undelegation_request_account, delegation_rent_payer)?;
    }
    Ok(())
}

fn require_valid_undelegation_request(
    delegated_account: &AccountView,
    undelegation_request_account: &AccountView,
) -> ProgramResult {
    require_initialized_pda(
        undelegation_request_account,
        &[
            pda::UNDELEGATION_REQUEST_TAG,
            delegated_account.address().as_ref(),
        ],
        &crate::fast::ID,
        true,
        "undelegation request",
    )?;

    let request_data = undelegation_request_account.try_borrow()?;
    UndelegationRequest::try_from_bytes_with_discriminator(&request_data)
        .map_err(to_pinocchio_program_error)?;

    Ok(())
}

/// 1. Close the delegated account into its delegation record
/// 2. CPI to the owner program, which re-opens the account out of the record
/// 3. Check state
/// 4. Settle lamports balance
///
/// The owner program re-opens the delegated account with a system
/// `CreateAccount`, which needs a funded signer to pay for the rent. The
/// delegation record plays that payer: the delegated account is closed into
/// it, so the account's own lamports fund its re-creation, the same way for
/// every caller of this helper.
///
/// On return the delegation record is ours again, emptied of its data and
/// holding the lamports it came in with.
#[allow(clippy::too_many_arguments)]
pub(crate) fn process_undelegation_with_cpi(
    delegated_account: &AccountView,
    owner_program: &AccountView,
    undelegate_buffer_account: &AccountView,
    undelegate_buffer_bump: u8,
    delegation_record_account: &AccountView,
    delegation_record_bump: u8,
    delegation_metadata: DelegationMetadata,
    system_program: &AccountView,
) -> ProgramResult {
    let undelegate_buffer_bump = [undelegate_buffer_bump];
    let undelegate_buffer_seeds = seeds!(
        pda::UNDELEGATE_BUFFER_TAG,
        delegated_account.address().as_ref(),
        &undelegate_buffer_bump
    );
    let delegation_record_bump = [delegation_record_bump];
    let delegation_record_seeds = seeds!(
        pda::DELEGATION_RECORD_TAG,
        delegated_account.address().as_ref(),
        &delegation_record_bump
    );

    // The system program only debits data-less accounts it owns, so the
    // delegation record pays as one. It keeps its own lamports throughout.
    delegation_record_account.resize(0)?;
    unsafe {
        delegation_record_account.assign(&pinocchio_system::ID);
    }

    let delegated_account_lamports_before_close = delegated_account.lamports();
    close_pda(delegated_account, delegation_record_account)?;

    // Invoke the owner program's post-undelegation IX, to give the state back to the original program
    let payer_lamports_before_cpi = delegation_record_account.lamports();

    cpi_external_undelegate(
        delegation_record_account,
        delegated_account,
        undelegate_buffer_account,
        &[
            Signer::from(&undelegate_buffer_seeds),
            Signer::from(&delegation_record_seeds),
        ],
        system_program,
        owner_program.address(),
        delegation_metadata,
    )?;

    let payer_lamports_after_cpi = delegation_record_account.lamports();

    // Check that the payer lamports are exactly as expected
    let delegated_account_min_rent =
        Rent::get()?.try_minimum_balance(delegated_account.data_len())?;
    if payer_lamports_before_cpi
        != payer_lamports_after_cpi
            .checked_add(delegated_account_min_rent)
            .ok_or(DlpError::Overflow)?
    {
        return Err(DlpError::InvalidValidatorBalanceAfterCPI.into());
    }

    // Verify payer account state after CPI
    if !delegation_record_account.owned_by(&pinocchio_system::ID)
        || !delegation_record_account.is_data_empty()
    {
        return Err(DlpError::InvalidValidatorAccountAfterCPI.into());
    }

    // Check that the owner program properly moved the state back into the original account during CPI
    if delegated_account.try_borrow()?.as_ref()
        != undelegate_buffer_account.try_borrow()?.as_ref()
    {
        return Err(DlpError::InvalidAccountDataAfterCPI.into());
    }

    // Take the delegation record back, so that it closes like any PDA of ours
    system::Assign {
        account: delegation_record_account,
        owner: &crate::fast::ID,
    }
    .invoke_signed(&[Signer::from(&delegation_record_seeds)])?;

    // Return the extra lamports to the delegated account
    let delegated_account_extra_lamports =
        delegated_account_lamports_before_close
            .checked_sub(delegated_account_min_rent)
            .ok_or(DlpError::Overflow)?;

    delegation_record_account.set_lamports(
        payer_lamports_after_cpi
            .checked_sub(delegated_account_extra_lamports)
            .ok_or(DlpError::Overflow)?,
    );
    delegated_account.set_lamports(
        delegated_account
            .lamports()
            .checked_add(delegated_account_extra_lamports)
            .ok_or(DlpError::Overflow)?,
    );
    Ok(())
}

/// CPI to the original owner program to re-open the PDA with the new state
///
/// `payer` and the undelegate buffer are passed as signers, on the authority
/// of `signers`.
fn cpi_external_undelegate(
    payer: &AccountView,
    delegated_account: &AccountView,
    undelegate_buffer_account: &AccountView,
    signers: &[Signer],
    system_program: &AccountView,
    owner_program_id: &Address,
    delegation_metadata: DelegationMetadata,
) -> ProgramResult {
    let data = {
        let mut data = Vec::with_capacity(32);
        data.extend_from_slice(&EXTERNAL_UNDELEGATE_DISCRIMINATOR);
        borsh::to_writer(&mut data, &delegation_metadata.seeds)
            .map_err(|_| ProgramError::BorshIoError)?;
        data
    };

    let external_undelegate_instruction = InstructionView {
        program_id: owner_program_id,
        data: &data,
        accounts: &[
            InstructionAccount::new(delegated_account.address(), true, false),
            InstructionAccount::new(
                undelegate_buffer_account.address(),
                true,
                true,
            ),
            InstructionAccount::new(payer.address(), true, true),
            InstructionAccount::new(system_program.address(), false, false),
        ],
    };

    invoke_signed(
        &external_undelegate_instruction,
        &[
            delegated_account,
            undelegate_buffer_account,
            payer,
            system_program,
        ],
        signers,
    )
}

fn process_delegation_cleanup(
    delegation_record_account: &AccountView,
    delegation_metadata_account: &AccountView,
    delegation_rent_payer: &AccountView,
    fees_vault: &AccountView,
    validator_fees_vault: &AccountView,
    delegation_last_commit_id: u64,
) -> ProgramResult {
    let commit_count = delegation_last_commit_id.saturating_sub(1);
    let commit_fee = COMMIT_FEE_LAMPORTS
        .checked_mul(commit_count)
        .ok_or(DlpError::Overflow)?;
    let total_fee_requested = commit_fee + SESSION_FEE_LAMPORTS;
    let total_lamports = delegation_record_account.lamports()
        + delegation_metadata_account.lamports();
    let mut fee_remaining = total_fee_requested.min(total_lamports);
    close_pda_with_fees(
        delegation_record_account,
        delegation_rent_payer,
        fees_vault,
        validator_fees_vault,
        &mut fee_remaining,
    )?;
    close_pda_with_fees(
        delegation_metadata_account,
        delegation_rent_payer,
        fees_vault,
        validator_fees_vault,
        &mut fee_remaining,
    )?;
    Ok(())
}
