use delegation_program_interface as dpi;
use dpi::{
    consts::EXTERNAL_UNDELEGATE_DISCRIMINATOR, DelegationState,
    UNDELEGATE_BUFFER_SEED,
};
use pinocchio::{
    cpi::{invoke_signed, Seed, Signer},
    error::ProgramError,
    instruction::{InstructionAccount, InstructionView},
    AccountView, ProgramResult,
};

use crate::{
    legacy::processor::fast::utils::pda::{
        close_pda, create_pda, AccountSpace,
    },
    require_eq_keys,
};

pub(crate) const MAX_OWNER_CALLBACK_DATA_LEN: usize =
    EXTERNAL_UNDELEGATE_DISCRIMINATOR.len()
        + core::mem::size_of::<u32>()
        + DelegationState::MAX_SEEDS
            * (core::mem::size_of::<u32>() + DelegationState::MAX_SEED_LEN);

#[allow(clippy::too_many_arguments)]
pub(crate) fn return_account_to_owner(
    payer: &AccountView,
    delegated_account: &AccountView,
    owner_program: &AccountView,
    undelegate_buffer: &AccountView,
    system_program: &AccountView,
    undelegate_buffer_bump: u8,
    callback_data: &[u8],
) -> ProgramResult {
    let account_lamports = delegated_account.lamports();

    if delegated_account.is_data_empty() {
        unsafe {
            delegated_account.assign(owner_program.address());
        }
        return Ok(());
    }

    let bump = [undelegate_buffer_bump];
    let signer_seeds = [
        Seed::from(UNDELEGATE_BUFFER_SEED),
        Seed::from(delegated_account.address().as_ref()),
        Seed::from(&bump),
    ];
    let signers = [Signer::from(&signer_seeds)];

    create_pda(
        undelegate_buffer,
        &crate::fast::ID,
        AccountSpace::CurrentRent(delegated_account.data_len()),
        &signers,
        payer,
    )?;

    // SAFETY: The caller authenticates the canonical undelegation-buffer PDA,
    // whose fixed namespace makes it distinct from the delegated account.
    unsafe {
        undelegate_buffer
            .borrow_unchecked_mut()
            .copy_from_slice(delegated_account.borrow_unchecked());
        delegated_account.borrow_unchecked_mut().fill(0);
    }
    unsafe {
        delegated_account.assign(owner_program.address());
    }

    invoke_signed(
        &InstructionView {
            program_id: owner_program.address(),
            data: callback_data,
            accounts: &[
                InstructionAccount::new(
                    delegated_account.address(),
                    true,
                    false,
                ),
                InstructionAccount::new(
                    undelegate_buffer.address(),
                    true,
                    true,
                ),
                InstructionAccount::new(payer.address(), true, true),
                InstructionAccount::new(system_program.address(), false, false),
            ],
        },
        &[delegated_account, undelegate_buffer, payer, system_program],
        &signers,
    )?;

    require_eq_keys!(
        @no_key_logs;
        unsafe { delegated_account.owner() },
        owner_program.address(),
        ProgramError::InvalidAccountOwner
    );
    if delegated_account.lamports() != account_lamports {
        return Err(
            dpi::error::DlpError::InvalidValidatorBalanceAfterCPI.into()
        );
    }
    // SAFETY: The same distinct-account proof applies after CPI, and only
    // immutable slices are held for this comparison.
    if unsafe {
        delegated_account.borrow_unchecked()
            != undelegate_buffer.borrow_unchecked()
    } {
        return Err(dpi::error::DlpError::InvalidAccountDataAfterCPI.into());
    }

    close_pda(undelegate_buffer, payer)
}

/// Writes the owner-program callback data without allocating.
///
/// # Safety
///
/// `state` must be an authenticated DelegationState initialized by Delegate,
/// and `output` must point to MAX_OWNER_CALLBACK_DATA_LEN writable bytes.
pub(crate) unsafe fn write_owner_callback_data(
    state: &dpi::DelegationStateView<'_>,
    output: *mut u8,
) -> Result<usize, ProgramError> {
    let seeds = state
        .seeds()
        .map_err(|_| ProgramError::InvalidAccountData)?;
    let mut len = 0;
    unsafe {
        append_callback_data(
            output,
            &mut len,
            &EXTERNAL_UNDELEGATE_DISCRIMINATOR,
        );
        append_callback_data(
            output,
            &mut len,
            &(seeds.len() as u32).to_le_bytes(),
        );
    }
    for seed in seeds.iter() {
        unsafe {
            append_callback_data(
                output,
                &mut len,
                &(seed.value().len() as u32).to_le_bytes(),
            );
            append_callback_data(output, &mut len, seed.value());
        }
    }

    Ok(len)
}

#[inline(always)]
unsafe fn append_callback_data(output: *mut u8, len: &mut usize, value: &[u8]) {
    // SAFETY: The caller guarantees enough remaining destination bytes.
    unsafe {
        core::ptr::copy_nonoverlapping(
            value.as_ptr(),
            output.add(*len),
            value.len(),
        );
    }
    *len += value.len();
}
