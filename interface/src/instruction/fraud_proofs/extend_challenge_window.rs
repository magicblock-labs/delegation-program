use solana_program::{
    instruction::{AccountMeta, Instruction},
    pubkey::Pubkey,
};

use crate::pending_commitment_pda;

/// Expires an under-approved commitment and releases its operator buffer.
pub fn extend_challenge_window(
    account: Pubkey,
    commit_seq: u32,
    operator_payload_buffer: Pubkey,
) -> Instruction {
    Instruction {
        program_id: crate::ID,
        accounts: vec![
            AccountMeta::new(
                pending_commitment_pda(&account, commit_seq),
                false,
            ),
            AccountMeta::new(operator_payload_buffer, false),
        ],
        data: dpi::Instruction::ExtendChallengeWindow.to_vec(),
    }
}
