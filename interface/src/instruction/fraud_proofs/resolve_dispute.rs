use solana_program::{
    instruction::{AccountMeta, Instruction},
    pubkey::Pubkey,
};
use wheels::layout::Encodable;

use crate::{
    pda::{
        challenge_pda, operator_bond_pda, pending_commitment_pda,
        protocol_fees_vault_pda,
    },
    ResolveDisputeArgs,
};

/// Builds the instruction that applies a resolver decision for a challenge.
pub fn resolve_dispute(
    resolver: Pubkey,
    delegation_cluster: Pubkey,
    challenger: Pubkey,
    account: Pubkey,
    commit_seq: u32,
    rejected_payload_buffer: Pubkey,
    args: ResolveDisputeArgs,
) -> Instruction {
    Instruction {
        program_id: crate::ID,
        accounts: vec![
            AccountMeta::new_readonly(resolver, true),
            AccountMeta::new(
                challenge_pda(&account, commit_seq, &challenger),
                false,
            ),
            AccountMeta::new(
                pending_commitment_pda(&account, commit_seq),
                false,
            ),
            AccountMeta::new(operator_bond_pda(&delegation_cluster), false),
            AccountMeta::new(challenger, false),
            AccountMeta::new_readonly(delegation_cluster, false),
            AccountMeta::new(protocol_fees_vault_pda(), false),
            AccountMeta::new(rejected_payload_buffer, false),
        ],
        data: [
            dpi::Instruction::ResolveDispute.to_vec(),
            args.encode().unwrap(),
        ]
        .concat(),
    }
}
