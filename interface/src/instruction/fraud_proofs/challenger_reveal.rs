use solana_program::{
    instruction::{AccountMeta, Instruction},
    pubkey::Pubkey,
};
use wheels::layout::Encodable;

use crate::{
    pda::{
        challenge_pda, pending_commitment_pda, protocol_fees_vault_pda,
        state_buffer_pda,
    },
    ChallengerRevealArgs, DlpV2Instruction,
};

/// Builds the instruction that reveals challenger state for a v2 challenge.
pub fn challenger_reveal(
    challenger: Pubkey,
    operator: Pubkey,
    delegation_cluster: Pubkey,
    account: Pubkey,
    commit_seq: u32,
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
            AccountMeta::new_readonly(
                state_buffer_pda(&account, commit_seq, &operator),
                false,
            ),
            AccountMeta::new_readonly(
                state_buffer_pda(&account, commit_seq, &challenger),
                false,
            ),
            AccountMeta::new_readonly(delegation_cluster, false),
            AccountMeta::new(protocol_fees_vault_pda(), false),
        ],
        data: [
            DlpV2Instruction::ChallengerReveal.to_vec(),
            args.encode().unwrap(),
        ]
        .concat(),
    }
}
