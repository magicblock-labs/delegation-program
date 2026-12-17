use delegation_program_interface as dpi;
use dpi::{CommitManyStagedArgs, PayloadBuffer};
use pinocchio::{error::ProgramError, AccountView, ProgramResult};
use wheels::{require, require_n_accounts_with_optionals};

use crate::processor::internal::apply_commit_many;

/// Applies several state updates from one finalized PayloadBuffer.
///
/// Accounts:
/// 0: `[signer]`           current validator
/// 1: `[]`                 DelegationCluster PDA
/// 2: `[]`                 finalized PayloadBuffer PDA
/// 3+: repeated writable delegated-account and DelegationState PDA pairs
pub fn process_commit_many_staged(
    accounts: &[AccountView],
    data: &[u8],
) -> ProgramResult {
    let (
        [current_validator, delegation_cluster, payload_buffer],
        account_pairs,
    ) = require_n_accounts_with_optionals!(accounts, 3);

    require!(
        data.len() == CommitManyStagedArgs::DATA_LEN,
        ProgramError::InvalidInstructionData
    );
    // SAFETY: The exact-length check covers this entirely fixed-size layout.
    let args = unsafe { CommitManyStagedArgs::decode_unchecked(data) };

    // The shared buffer remains borrowed while every account pair is mutated.
    // Prove first that it cannot alias any mutable account position.
    for account in account_pairs {
        require!(
            !core::ptr::eq(payload_buffer.address(), account.address()),
            ProgramError::InvalidAccountData
        );
    }

    // SAFETY: The pointer checks above prove that the buffer cannot share
    // backing data with any account mutated by the batch.
    let payload_buffer_data = unsafe { payload_buffer.borrow_unchecked() };
    let payload =
        payload_buffer_payload(payload_buffer_data, args.payload_generation())?;

    // SAFETY: The pointer checks above establish non-aliasing for the complete
    // batch while `payload` remains alive.
    unsafe {
        apply_commit_many(
            current_validator,
            delegation_cluster,
            account_pairs,
            payload,
        )
    }
}

#[inline(always)]
fn payload_buffer_payload(
    data: &[u8],
    expected_generation: u64,
) -> Result<&[u8], ProgramError> {
    require!(
        data.len() >= PayloadBuffer::OFFSET_PAYLOAD_BYTES,
        ProgramError::InvalidAccountData
    );

    // SAFETY: The length check above covers all fixed fields read below.
    let generation = unsafe {
        data.as_ptr()
            .add(PayloadBuffer::OFFSET_GENERATION)
            .cast::<u64>()
            .read_unaligned()
    };
    require!(
        generation == expected_generation,
        ProgramError::InvalidInstructionData
    );
    require!(
        unsafe { *data.get_unchecked(PayloadBuffer::OFFSET_FINALIZED) } == 1,
        ProgramError::InvalidInstructionData
    );

    let payload_len = unsafe {
        data.as_ptr()
            .add(PayloadBuffer::OFFSET_TOTAL_LEN)
            .cast::<u32>()
            .read_unaligned() as usize
    };
    let payload_end = PayloadBuffer::OFFSET_PAYLOAD_BYTES
        .checked_add(payload_len)
        .ok_or(ProgramError::InvalidAccountData)?;
    require!(payload_end <= data.len(), ProgramError::InvalidAccountData);

    // SAFETY: The bounds check above covers the active payload range.
    Ok(unsafe {
        data.get_unchecked(PayloadBuffer::OFFSET_PAYLOAD_BYTES..payload_end)
    })
}
