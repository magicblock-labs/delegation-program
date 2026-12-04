use delegation_program_interface as dpi;
use dpi::{CommitFinalizeFromBufferArgs, CommitPayloadKind, StateBuffer};
use pinocchio::{error::ProgramError, AccountView, ProgramResult};
use wheels::{require, require_n_accounts};

use crate::processor::internal::{
    apply_commit_finalize, CommitFinalizeInput, DiffUpdate, FullDataUpdate,
};

/// Commit and apply one finalized StateBuffer for a Direct cluster.
///
/// The delegated account must already have the committed data length. Keeping
/// resizing and rent movement in `ResizeDelegatedAccount` allows this path to
/// leave every cluster-wide account read-only, so different delegated accounts
/// in the same cluster can finalize in parallel.
///
/// Accounts:
/// 0: `[signer]`           current validator
/// 1: `[writable]`         delegated account
/// 2: `[writable]`         DelegationState PDA
/// 3: `[]`                 finalized StateBuffer PDA
/// 4: `[]`                 DelegationCluster PDA
#[inline(always)]
pub fn process_commit_finalize_from_buffer(
    accounts: &[AccountView],
    data: &[u8],
) -> ProgramResult {
    let [
        current_validator, // force multi-line
        delegated_account,
        delegation_state,
        state_buffer,
        delegation_cluster,
    ] = require_n_accounts!(accounts, 5);

    require!(
        data.len() == CommitFinalizeFromBufferArgs::DATA_LEN,
        ProgramError::InvalidInstructionData
    );
    // SAFETY: The exact-length check covers this entirely fixed-size layout.
    let args = unsafe { CommitFinalizeFromBufferArgs::decode_unchecked(data) };
    let commit_seq = args.commit_seq();
    let allow_undelegation = args.allow_undelegation();
    let payload_kind = args.payload_kind();

    // CHECKPOINT: The assigned validator can submit arbitrary bytes through
    // ordinary CommitFinalize, so allowing it to choose bytes from another
    // account grants no additional authority. We retain the finalized-state
    // check because it cheaply catches incomplete uploads made through
    // WriteStateBuffer. The following costly StateBuffer checks are
    // deliberately omitted:
    //
    // - PDA, owner, discriminator, and stored authority, account, and commit
    //   sequence bindings: deriving and decoding them only authenticates where
    //   validator-chosen bytes were staged;
    //
    // - payload length and capacity, and alignment padding: these only catch
    //   mistakes made while staging validator-chosen bytes;
    //
    // - data hash: comparing bytes with a hash stored in the same
    //   validator-chosen account does not authenticate an external commitment.
    //
    // The checks required for unsafe access are retained in cheaper forms:
    //
    // - Pinocchio clones duplicate account positions over the same underlying
    //   account, so address-reference pointer comparisons prove that the
    //   payload does not alias either account whose data is mutated;
    //
    // - `state_buffer_payload` checks the payload offset once instead of
    //   decoding and validating the complete StateBuffer layout;
    //
    // - `DiffSet::try_new` validates diff structure below, while full account
    //   data is intentionally opaque.
    require!(
        !core::ptr::eq(state_buffer.address(), delegated_account.address()),
        ProgramError::InvalidAccountData
    );
    require!(
        !core::ptr::eq(state_buffer.address(), delegation_state.address()),
        ProgramError::InvalidAccountData
    );

    // SAFETY: The pointer checks above prove that the buffer does not share
    // backing data with either account mutated during finalization.
    let state_buffer_data = unsafe { state_buffer.borrow_unchecked() };
    let payload = state_buffer_payload(state_buffer_data)?;

    // SAFETY: The pointer checks above establish the non-aliasing required by
    // `apply_commit_finalize` while `payload` remains alive.
    match payload_kind {
        value if value == CommitPayloadKind::FullData.value() => unsafe {
            apply_commit_finalize(
                current_validator,
                delegated_account,
                delegation_state,
                delegation_cluster,
                CommitFinalizeInput {
                    commit_seq,
                    allow_undelegation,
                    state_update: FullDataUpdate(payload),
                },
            )
        },
        value if value == CommitPayloadKind::Diff.value() => unsafe {
            apply_commit_finalize(
                current_validator,
                delegated_account,
                delegation_state,
                delegation_cluster,
                CommitFinalizeInput {
                    commit_seq,
                    allow_undelegation,
                    state_update: DiffUpdate(dpi::diff::DiffSet::try_new(
                        payload,
                    )?),
                },
            )
        },
        _ => Err(ProgramError::InvalidInstructionData),
    }
}

#[inline(always)]
fn state_buffer_payload(data: &[u8]) -> Result<&[u8], ProgramError> {
    require!(
        data.len() >= StateBuffer::PAYLOAD_BYTES_OFFSET,
        ProgramError::InvalidAccountData
    );

    // SAFETY: The length check above covers the finalized byte.
    require!(
        unsafe { *data.get_unchecked(StateBuffer::OFFSET_FINALIZED) } == 1,
        ProgramError::InvalidInstructionData
    );

    // SAFETY: The length check above covers the payload's starting offset.
    Ok(unsafe { data.get_unchecked(StateBuffer::PAYLOAD_BYTES_OFFSET..) })
}
