use delegation_program_interface as dpi;
use dpi::{
    error::DlpError, pda::STATE_BUFFER_SEED, CommitFinalizeFromBufferArgs,
    CommitPayloadKind, StateBuffer,
};
use pinocchio::{
    address::address_eq, error::ProgramError, AccountView, ProgramResult,
};
use wheels::{
    layout::Decodable, require_eq, require_eq_keys, require_n_accounts,
    require_ne_keys,
};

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

    let args = CommitFinalizeFromBufferArgs::decode(data)?;
    let state_buffer_data = state_buffer.try_borrow()?;
    let buffer = StateBuffer::decode(state_buffer_data.as_ref())?;
    validate_state_buffer(
        current_validator,
        delegated_account,
        state_buffer,
        &buffer,
        args.commit_seq(),
    )?;

    // CHECKPOINT: The StateBuffer payload remains borrowed through
    // finalization. Reject duplicated account positions before taking the
    // shared unchecked DelegationState borrow. A future const-generic
    // checked/unchecked mode could replace this explicit check.
    require_ne_keys!(
        state_buffer.address(),
        delegation_state.address(),
        ProgramError::InvalidArgument
    );

    // SAFETY: The distinctness check above proves that the mutable state borrow
    // cannot alias the live StateBuffer payload reference.
    match args.payload_kind() {
        value if value == CommitPayloadKind::FullData.value() => unsafe {
            apply_commit_finalize(
                current_validator,
                delegated_account,
                delegation_state,
                delegation_cluster,
                CommitFinalizeInput {
                    commit_seq: args.commit_seq(),
                    lamports: args.lamports(),
                    allow_undelegation: args.allow_undelegation(),
                    state_update: FullDataUpdate(buffer.payload().as_slice()),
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
                    commit_seq: args.commit_seq(),
                    lamports: args.lamports(),
                    allow_undelegation: args.allow_undelegation(),
                    state_update: DiffUpdate(dpi::diff::DiffSet::try_new(
                        buffer.payload().as_slice(),
                    )?),
                },
            )
        },
        _ => Err(ProgramError::InvalidInstructionData),
    }
}

fn validate_state_buffer(
    current_validator: &AccountView,
    delegated_account: &AccountView,
    state_buffer: &AccountView,
    buffer: &dpi::StateBufferView<'_>,
    commit_seq: u32,
) -> ProgramResult {
    let commit_seq_bytes = commit_seq.to_le_bytes();
    let bump = [buffer.bump()];
    dpi::require_initialized_pda!(
        state_buffer,
        &[
            STATE_BUFFER_SEED,
            delegated_account.address().as_ref(),
            &commit_seq_bytes,
            current_validator.address().as_ref(),
            &bump,
        ],
        &crate::fast::ID,
        false
    );
    require_eq!(
        &buffer.discriminator(),
        &StateBuffer::DISCRIMINATOR,
        ProgramError::InvalidAccountData
    );
    require_eq_keys!(
        buffer.authority(),
        current_validator.address(),
        DlpError::InvalidAuthority
    );
    require_eq_keys!(
        buffer.account_pubkey(),
        delegated_account.address(),
        DlpError::InvalidDelegatedAccount
    );
    require_eq!(
        buffer.commit_seq(),
        commit_seq,
        ProgramError::InvalidInstructionData
    );
    require_eq!(
        buffer.finalized(),
        true,
        ProgramError::InvalidInstructionData
    );
    require_eq!(
        &buffer.payload_alignment_padding(),
        &[0; 2],
        ProgramError::InvalidAccountData
    );
    require_eq!(
        buffer.payload().len(),
        buffer.total_len() as usize,
        ProgramError::InvalidInstructionData
    );
    require_eq!(
        buffer.payload().capacity(),
        buffer.total_len() as usize,
        ProgramError::InvalidInstructionData
    );
    require_eq!(
        state_buffer.data_len(),
        StateBuffer::data_len_from_payload_capacity(
            buffer.payload().capacity()
        )?,
        ProgramError::InvalidAccountData
    );
    require_eq!(
        buffer.data_hash(),
        &account_data_hash(buffer.payload().as_slice()),
        ProgramError::InvalidInstructionData
    );

    Ok(())
}

fn account_data_hash(data: &[u8]) -> [u8; 32] {
    solana_sha256_hasher::hashv(&[b"magicblock.account_data.v1", data])
        .to_bytes()
}
