use solana_program::{
    instruction::{AccountMeta, Instruction},
    pubkey::Pubkey,
};
use wheels::{layout::Encodable, DataLayoutError};

use crate::{
    compat::{Compatize, Modernize},
    pda::{delegation_state_pda, state_buffer_pda, surplus_vault_pda},
    CommitFinalizeFromBufferArgs, DlpV2Instruction, PrepareCommitFinalizeArgs,
};

/// Builds a direct-cluster commit that consumes a finalized StateBuffer.
///
/// The account must already have the committed data length. This steady-state
/// path keeps cluster-wide accounts read-only or absent so commits for different
/// delegated accounts in the same cluster can execute in parallel. Use
/// `PrepareCommitFinalize` before this instruction when the size changes.
pub fn commit_finalize_from_buffer(
    current_validator: Pubkey,
    delegation_cluster: Pubkey,
    delegated_account: Pubkey,
    args: CommitFinalizeFromBufferArgs,
) -> Result<Instruction, DataLayoutError> {
    // CHECKPOINT: Do not add a writable cluster-wide account to this path.
    // Its absence is what preserves parallel commits across delegated accounts.
    Ok(Instruction {
        program_id: crate::id().modernize(),
        accounts: vec![
            AccountMeta::new_readonly(current_validator, true),
            AccountMeta::new(delegated_account, false),
            AccountMeta::new(
                delegation_state_pda(&delegated_account.compatize())
                    .modernize(),
                false,
            ),
            AccountMeta::new_readonly(
                state_buffer_pda(
                    &delegated_account.compatize(),
                    args.commit_seq,
                    &current_validator.compatize(),
                )
                .modernize(),
                false,
            ),
            AccountMeta::new_readonly(delegation_cluster, false),
        ],
        data: [
            DlpV2Instruction::CommitFinalizeFromBuffer.to_vec(),
            args.encode()?,
        ]
        .concat(),
    })
}

/// Builds one resize step to run before finalizing an account update.
///
/// This instruction owns the rare resize and rent mutations so the steady-state
/// `CommitFinalize*` paths can keep cluster-wide accounts read-only and finalize
/// different delegated accounts in parallel.
pub fn prepare_commit_finalize(
    current_validator: Pubkey,
    delegation_cluster: Pubkey,
    delegated_account: Pubkey,
    args: PrepareCommitFinalizeArgs,
) -> Result<Instruction, DataLayoutError> {
    Ok(Instruction {
        program_id: crate::id().modernize(),
        accounts: vec![
            AccountMeta::new_readonly(current_validator, true),
            AccountMeta::new(delegated_account, false),
            AccountMeta::new(
                delegation_state_pda(&delegated_account.compatize())
                    .modernize(),
                false,
            ),
            AccountMeta::new_readonly(delegation_cluster, false),
            AccountMeta::new(
                surplus_vault_pda(&delegation_cluster.compatize()).modernize(),
                false,
            ),
        ],
        data: [
            DlpV2Instruction::PrepareCommitFinalize.to_vec(),
            args.encode()?,
        ]
        .concat(),
    })
}

/// Builds every resize step needed before finalizing `target_data_len`.
pub fn prepare_commit_finalize_instructions(
    current_validator: Pubkey,
    delegation_cluster: Pubkey,
    delegated_account: Pubkey,
    commit_seq: u32,
    current_data_len: usize,
    target_data_len: u32,
) -> Result<Vec<Instruction>, DataLayoutError> {
    let step_count = prepare_commit_finalize_step_count(
        current_data_len,
        target_data_len as usize,
    );
    let mut instructions = Vec::with_capacity(step_count);

    for _ in 0..step_count {
        instructions.push(prepare_commit_finalize(
            current_validator,
            delegation_cluster,
            delegated_account,
            PrepareCommitFinalizeArgs {
                commit_seq,
                target_data_len,
            },
        )?);
    }

    Ok(instructions)
}

/// Returns the resize instructions needed before finalization.
pub fn prepare_commit_finalize_step_count(
    current_data_len: usize,
    target_data_len: usize,
) -> usize {
    if target_data_len < current_data_len {
        return 1;
    }

    let growth = target_data_len.saturating_sub(current_data_len);
    if growth == 0 {
        return 0;
    }

    growth.div_ceil(crate::StateBuffer::MAX_ACCOUNT_DATA_GROWTH_PER_WRITE)
}
