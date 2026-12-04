use solana_program::{
    instruction::{AccountMeta, Instruction},
    pubkey::Pubkey,
};
use wheels::{layout::Encodable, DataLayoutError};

use crate::{
    compat::{Compatize, Modernize},
    pda::{delegation_state_pda, surplus_vault_pda},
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
    Ok(Instruction {
        program_id: crate::id().modernize(),
        accounts: vec![
            AccountMeta::new(current_validator, true),
            AccountMeta::new(delegated_account, false),
            AccountMeta::new_readonly(original_owner, false),
            AccountMeta::new(
                delegation_state_pda(&delegated_account.compatize())
                    .modernize(),
                false,
            ),
            AccountMeta::new_readonly(delegation_cluster, false),
            AccountMeta::new(delegation_rent_payer, false),
            AccountMeta::new(
                surplus_vault_pda(&delegation_cluster.compatize()).modernize(),
                false,
            ),
        ],
        data: [DlpV2Instruction::Undelegate.to_vec(), args.encode()?].concat(),
    })
}
