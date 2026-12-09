use delegation_program_interface as dpi;
use dpi::{
    consts::RETURN_DELEGATED_ACCOUNT_DISCRIMINATOR, PayloadBuffer,
    DELEGATION_STATE_SEED,
};
use pinocchio::{
    cpi::{invoke_signed, Seed, Signer},
    error::ProgramError,
    instruction::{InstructionAccount, InstructionView},
    AccountView, ProgramResult,
};

#[cfg(feature = "log-cost")]
use crate::cu;
use crate::require_eq_keys;

pub(crate) fn return_account_to_owner(
    delegated_account: &AccountView,
    owner_program: &AccountView,
    delegation_state: &AccountView,
    payload_buffer: Option<&AccountView>,
    surplus_vault: &AccountView,
    delegation_state_bump: u8,
) -> ProgramResult {
    let account_lamports = delegated_account.lamports();

    if delegated_account.is_data_empty() {
        unsafe {
            delegated_account.assign(owner_program.address());
        }
        return Ok(());
    }

    let bump = [delegation_state_bump];
    let signer_seeds = [
        Seed::from(DELEGATION_STATE_SEED),
        Seed::from(delegated_account.address().as_ref()),
        Seed::from(&bump),
    ];
    let signers = [Signer::from(&signer_seeds)];

    #[cfg(feature = "log-cost")]
    let mut benchmark = cu::BenchmarkComputeUnit::start("buffer_and_assign");

    if payload_buffer.is_none() {
        // DelegationState is no longer needed after validation, so reuse its
        // PDA as the temporary copy for ordinary-size accounts.
        delegation_state.resize(delegated_account.data_len())?;
        // SAFETY: The authenticated state PDA is distinct from the delegated
        // account, and no earlier state-data reference remains alive.
        unsafe {
            delegation_state
                .borrow_unchecked_mut()
                .copy_from_slice(delegated_account.borrow_unchecked());
        }
    }
    // SAFETY: No delegated-account data reference remains alive. The caller
    // authenticated the optional PayloadBuffer and verified its full payload.
    unsafe {
        delegated_account.borrow_unchecked_mut().fill(0);
        delegated_account.assign(owner_program.address());
    }

    #[cfg(feature = "log-cost")]
    benchmark.restart("invoke_signed");

    let mut callback_data =
        [0; RETURN_DELEGATED_ACCOUNT_DISCRIMINATOR.len() + 1 + 8];
    callback_data[..RETURN_DELEGATED_ACCOUNT_DISCRIMINATOR.len()]
        .copy_from_slice(&RETURN_DELEGATED_ACCOUNT_DISCRIMINATOR);
    callback_data[RETURN_DELEGATED_ACCOUNT_DISCRIMINATOR.len()] =
        delegation_state_bump;
    if let Some(payload_buffer) = payload_buffer {
        let source_range = &mut callback_data
            [RETURN_DELEGATED_ACCOUNT_DISCRIMINATOR.len() + 1..];
        source_range[..4].copy_from_slice(
            &(PayloadBuffer::OFFSET_PAYLOAD_BYTES as u32).to_le_bytes(),
        );
        source_range[4..].copy_from_slice(
            &(delegated_account.data_len() as u32).to_le_bytes(),
        );
        invoke_signed(
            &InstructionView {
                program_id: owner_program.address(),
                data: &callback_data,
                accounts: &[
                    InstructionAccount::new(
                        delegated_account.address(),
                        true,
                        false,
                    ),
                    InstructionAccount::new(
                        delegation_state.address(),
                        false,
                        true,
                    ),
                    InstructionAccount::new(
                        payload_buffer.address(),
                        false,
                        false,
                    ),
                    InstructionAccount::new(
                        surplus_vault.address(),
                        false,
                        false,
                    ),
                ],
            },
            &[
                delegated_account,
                delegation_state,
                payload_buffer,
                surplus_vault,
            ],
            &signers,
        )?;
    } else {
        invoke_signed(
            &InstructionView {
                program_id: owner_program.address(),
                data: &callback_data
                    [..RETURN_DELEGATED_ACCOUNT_DISCRIMINATOR.len() + 1],
                accounts: &[
                    InstructionAccount::new(
                        delegated_account.address(),
                        true,
                        false,
                    ),
                    InstructionAccount::new(
                        delegation_state.address(),
                        false,
                        true,
                    ),
                    // Include the read-only source of the pre-callback
                    // settlement so the runtime sees a balanced CPI account
                    // set. The owner program cannot modify the cluster vault.
                    InstructionAccount::new(
                        surplus_vault.address(),
                        false,
                        false,
                    ),
                ],
            },
            &[delegated_account, delegation_state, surplus_vault],
            &signers,
        )?;
    }

    #[cfg(feature = "log-cost")]
    drop(benchmark);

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
    // SAFETY: The caller authenticated each source account, and no mutable
    // reference overlaps these immutable comparisons.
    let restored = if let Some(payload_buffer) = payload_buffer {
        let data = unsafe { payload_buffer.borrow_unchecked() };
        let payload_end = PayloadBuffer::OFFSET_PAYLOAD_BYTES
            .checked_add(delegated_account.data_len())
            .ok_or(dpi::error::DlpError::Overflow)?;
        let payload = data
            .get(PayloadBuffer::OFFSET_PAYLOAD_BYTES..payload_end)
            .ok_or(ProgramError::InvalidAccountData)?;
        (unsafe { delegated_account.borrow_unchecked() }) == payload
    } else {
        unsafe {
            delegated_account.borrow_unchecked()
                == delegation_state.borrow_unchecked()
        }
    };
    if !restored {
        return Err(dpi::error::DlpError::InvalidAccountDataAfterCPI.into());
    }

    Ok(())
}
