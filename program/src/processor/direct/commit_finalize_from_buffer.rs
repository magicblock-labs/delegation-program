use delegation_program_interface as dpi;
use dpi::{
    pda::STATE_BUFFER_SEED, CommitFinalizeFromBufferArgs, CommitPayloadKind,
    StateBuffer,
};
use pinocchio::{
    address::{address_eq, PDA_MARKER},
    error::ProgramError,
    AccountView, Address, ProgramResult,
};
use wheels::{require, require_n_accounts};

use crate::processor::internal::{
    apply_commit_finalize, CommitFinalizeInput, DiffUpdate, FullDataUpdate,
};

/// Commit and apply one finalized StateBuffer for a Direct cluster.
///
/// Accounts:
/// 0: `[signer, writable]` current validator and lamport settlement account
/// 1: `[writable]`         delegated account
/// 2: `[writable]`         DelegationState PDA
/// 3: `[]`                 finalized StateBuffer PDA
/// 4: `[]`                 DelegationCluster PDA
/// 5: `[]`                 system program, required by system CPI
#[inline(never)]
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
        _system_program,
    ] = require_n_accounts!(accounts, 6);

    require!(
        data.len() == CommitFinalizeFromBufferArgs::DATA_LEN,
        ProgramError::InvalidInstructionData
    );
    // SAFETY: The exact-length check covers this entirely fixed-size layout.
    let args = unsafe { CommitFinalizeFromBufferArgs::decode_unchecked(data) };
    let commit_seq = args.commit_seq();
    let lamports = args.lamports();
    let allow_undelegation = args.allow_undelegation();
    let payload_kind = args.payload_kind();
    // SAFETY: StateBuffer authentication below proves this account uses a PDA
    // namespace distinct from every account mutated during finalization.
    let state_buffer_data = unsafe { state_buffer.borrow_unchecked() };
    let payload = state_buffer_payload(
        current_validator,
        delegated_account,
        state_buffer,
        state_buffer_data,
        commit_seq,
    )?;

    // SAFETY: The authenticated StateBuffer and DelegationState use distinct
    // PDA namespaces. Passing the same account in both positions would require
    // one address to satisfy both canonical PDA hashes before the unchecked
    // state borrow is reached.
    match payload_kind {
        value if value == CommitPayloadKind::FullData.value() => unsafe {
            apply_commit_finalize(
                current_validator,
                delegated_account,
                delegation_state,
                delegation_cluster,
                CommitFinalizeInput {
                    commit_seq,
                    lamports,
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
                    lamports,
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
fn state_buffer_payload<'a>(
    current_validator: &AccountView,
    delegated_account: &AccountView,
    state_buffer: &AccountView,
    data: &'a [u8],
    commit_seq: u32,
) -> Result<&'a [u8], ProgramError> {
    require!(
        data.len() >= StateBuffer::MIN_DATA_LEN,
        ProgramError::InvalidAccountData
    );

    // CHECKPOINT: WriteStateBuffer is the only production path that creates
    // this PDA and owns its layout. Finalization prevents payload mutation.
    // Together these establish the discriminator, owner, stored bindings,
    // lengths, capacity, alignment, and payload hash. Authenticate the PDA and
    // read only the one live state bit needed here instead of checking those
    // invariants again.
    //
    // SAFETY: The length check above covers the fixed prefix containing both
    // offsets and the payload begins at MIN_DATA_LEN.
    let bump = unsafe { [*data.get_unchecked(StateBuffer::OFFSET_BUMP)] };
    let commit_seq_bytes = commit_seq.to_le_bytes();
    let expected_address = solana_sha256_hasher::hashv(&[
        STATE_BUFFER_SEED,
        delegated_account.address().as_ref(),
        &commit_seq_bytes,
        current_validator.address().as_ref(),
        &bump,
        crate::fast::ID.as_ref(),
        PDA_MARKER,
    ])
    .to_bytes();
    // SAFETY: Address is transparent over [u8; 32].
    let expected_address =
        unsafe { &*expected_address.as_ptr().cast::<Address>() };
    require!(
        address_eq(state_buffer.address(), expected_address),
        ProgramError::InvalidSeeds
    );
    require!(
        unsafe { *data.get_unchecked(StateBuffer::OFFSET_FINALIZED) } == 1,
        ProgramError::InvalidInstructionData
    );

    // SAFETY: A finalized canonical buffer has an active payload spanning the
    // complete account-data suffix. WriteStateBuffer computes and stores the
    // hash while setting finalized, so hashing the same bytes again here would
    // not authenticate anything external.
    Ok(unsafe { data.get_unchecked(StateBuffer::PAYLOAD_BYTES_OFFSET..) })
}
