use solana_program::{
    instruction::{AccountMeta, Instruction},
    pubkey::Pubkey,
};
use wheels::layout::Encodable;

use crate::{
    pda::{challenge_pda, pending_commitment_pda, protocol_fees_vault_pda},
    ChallengerRevealArgs,
};

/// Builds the instruction that reveals challenger state for a challenge.
pub fn challenger_reveal(
    challenger: Pubkey,
    delegation_cluster: Pubkey,
    account: Pubkey,
    commit_seq: u32,
    operator_payload_buffer: Pubkey,
    challenger_payload_buffer: Pubkey,
    args: ChallengerRevealArgs,
) -> Instruction {
    Instruction {
        program_id: crate::ID,
        accounts: vec![
            AccountMeta::new(challenger, true),
            AccountMeta::new(
                challenge_pda(&account, commit_seq, &challenger),
                false,
            ),
            AccountMeta::new(
                pending_commitment_pda(&account, commit_seq),
                false,
            ),
            AccountMeta::new_readonly(operator_payload_buffer, false),
            AccountMeta::new(challenger_payload_buffer, false),
            AccountMeta::new_readonly(delegation_cluster, false),
            AccountMeta::new(protocol_fees_vault_pda(), false),
        ],
        data: [
            dpi::Instruction::ChallengerReveal.to_vec(),
            args.encode().unwrap(),
        ]
        .concat(),
    }
}
