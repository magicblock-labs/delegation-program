use solana_program::{
    instruction::{AccountMeta, Instruction},
    pubkey::Pubkey,
};
use wheels::{layout::Encodable, DataLayoutError};

use crate::{
    compat::{Compatize, Modernize},
    pda::{delegation_state_pda, state_buffer_pda, surplus_vault_pda},
    DlpV2Instruction, UndelegateArgs,
};

/// Builds the shared undelegation instruction.
pub fn undelegate(
    current_validator: Pubkey,
    delegated_account: Pubkey,
    original_owner: Pubkey,
    delegation_cluster: Pubkey,
    delegation_rent_payer: Pubkey,
    args: UndelegateArgs,
) -> Result<Instruction, DataLayoutError> {
    let state_buffer_commit_seq = args.state_buffer_commit_seq;
    let mut accounts = vec![
        AccountMeta::new(current_validator, true),
        AccountMeta::new(delegated_account, false),
        AccountMeta::new_readonly(original_owner, false),
        AccountMeta::new(
            delegation_state_pda(&delegated_account.compatize()).modernize(),
            false,
        ),
        AccountMeta::new_readonly(delegation_cluster, false),
        AccountMeta::new(delegation_rent_payer, false),
        AccountMeta::new(
            surplus_vault_pda(&delegation_cluster.compatize()).modernize(),
            false,
        ),
    ];
    if let Some(commit_seq) = state_buffer_commit_seq {
        accounts.push(AccountMeta::new(
            state_buffer_pda(
                &delegated_account.compatize(),
                commit_seq,
                &current_validator.compatize(),
            )
            .modernize(),
            false,
        ));
    }

    Ok(Instruction {
        program_id: crate::id().modernize(),
        accounts,
        data: [DlpV2Instruction::Undelegate.to_vec(), args.encode()?].concat(),
    })
}
