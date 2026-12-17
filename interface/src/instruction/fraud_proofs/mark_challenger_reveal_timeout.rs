use solana_program::{
    instruction::{AccountMeta, Instruction},
    pubkey::Pubkey,
};

use crate::{challenge_pda, pending_commitment_pda, protocol_fees_vault_pda};

/// Anyone can settle an unrevealed challenge. The refund goes to the stored challenger.
pub fn mark_challenger_reveal_timeout(
    challenger: Pubkey,
    cluster: Pubkey,
    account: Pubkey,
    commit_seq: u32,
) -> Instruction {
    Instruction {
        program_id: crate::ID,
        accounts: vec![
            AccountMeta::new(challenger, false),
            AccountMeta::new(
                challenge_pda(&account, commit_seq, &challenger),
                false,
            ),
            AccountMeta::new(
                pending_commitment_pda(&account, commit_seq),
                false,
            ),
            AccountMeta::new_readonly(cluster, false),
            AccountMeta::new(protocol_fees_vault_pda(), false),
        ],
        data: dpi::Instruction::MarkChallengerRevealTimeout.to_vec(),
    }
}
