use solana_program::{
    instruction::{AccountMeta, Instruction},
    pubkey::Pubkey,
};
use solana_sdk_ids::system_program;
use wheels::layout::Encodable;

use crate::{pda::operator_bond_pda, DlpInstruction, RegisterOperatorArgs};

/// Builds the instruction that registers one operator for commitments.
pub fn register_operator(
    current_validator: Pubkey,
    config_authority: Pubkey,
    delegation_cluster: Pubkey,
    args: RegisterOperatorArgs,
) -> Instruction {
    Instruction {
        program_id: crate::ID,
        accounts: vec![
            AccountMeta::new(current_validator, true),
            AccountMeta::new_readonly(config_authority, true),
            AccountMeta::new(operator_bond_pda(&delegation_cluster), false),
            AccountMeta::new_readonly(delegation_cluster, false),
            AccountMeta::new_readonly(system_program::id(), false),
        ],
        data: [
            DlpInstruction::RegisterOperator.to_vec(),
            args.encode().unwrap(),
        ]
        .concat(),
    }
}
