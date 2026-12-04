use solana_program::{
    instruction::{AccountMeta, Instruction},
    pubkey::Pubkey,
};
use wheels::{layout::Encodable, DataLayoutError};

use crate::{
    compat::{Compatize, Modernize},
    pda::{delegation_state_pda, surplus_vault_pda},
    DlpV2Instruction, ResizeDelegatedAccountArgs,
};

/// Builds one delegated-account resize step for an upcoming commit.
///
/// `Some(args)` starts and records a resize operation. `None` continues the
/// operation already stored in DelegationState.
///
/// This instruction owns the rare resize and rent mutations so the steady-state
/// `CommitFinalize*` paths can keep cluster-wide accounts read-only and finalize
/// different delegated accounts in parallel.
pub fn resize_delegated_account(
    current_validator: Pubkey,
    delegation_cluster: Pubkey,
    delegated_account: Pubkey,
    args: Option<ResizeDelegatedAccountArgs>,
) -> Result<Instruction, DataLayoutError> {
    let data = if let Some(args) = args {
        [
            DlpV2Instruction::ResizeDelegatedAccount.to_vec(),
            args.encode()?,
        ]
        .concat()
    } else {
        DlpV2Instruction::ResizeDelegatedAccount.to_vec()
    };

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
        data,
    })
}

/// Builds the initialized resize step and every empty continuation needed to
/// reach `target_data_len`.
pub fn resize_delegated_account_instructions(
    current_validator: Pubkey,
    delegation_cluster: Pubkey,
    delegated_account: Pubkey,
    commit_seq: u32,
    current_data_len: usize,
    target_data_len: u32,
) -> Result<Vec<Instruction>, DataLayoutError> {
    let step_count = resize_delegated_account_step_count(
        current_data_len,
        target_data_len as usize,
    );
    let mut instructions = Vec::with_capacity(step_count);

    if step_count != 0 {
        instructions.push(resize_delegated_account(
            current_validator,
            delegation_cluster,
            delegated_account,
            Some(ResizeDelegatedAccountArgs {
                commit_seq,
                target_data_len,
            }),
        )?);
    }
    for _ in 1..step_count {
        instructions.push(resize_delegated_account(
            current_validator,
            delegation_cluster,
            delegated_account,
            None,
        )?);
    }

    Ok(instructions)
}

/// Returns the resize instructions needed to reach `target_data_len`.
pub fn resize_delegated_account_step_count(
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
