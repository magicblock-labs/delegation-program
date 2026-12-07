use solana_program::{
    instruction::{AccountMeta, Instruction},
    pubkey::Pubkey,
};
use wheels::{layout::Encodable, DataLayoutError};

use crate::{
    pda::{pending_commitment_pda_with_bump, state_buffer_pda_with_bump},
    CloseStateBufferArgs, DlpV2Instruction,
};

/// Builds an instruction that closes one StateBuffer.
pub fn close_state_buffer(
    authority: Pubkey,
    account: Pubkey,
    commit_seq: u32,
    rent_payer: Pubkey,
) -> Result<Instruction, DataLayoutError> {
    let (state_buffer, state_buffer_bump) =
        state_buffer_pda_with_bump(&account, commit_seq, &authority);
    let (pending_commitment, pending_commitment_bump) =
        pending_commitment_pda_with_bump(&account, commit_seq);

    Ok(Instruction {
        program_id: crate::ID,
        accounts: vec![
            AccountMeta::new_readonly(authority, true),
            AccountMeta::new(state_buffer, false),
            AccountMeta::new_readonly(account, false),
            AccountMeta::new(rent_payer, false),
            AccountMeta::new_readonly(pending_commitment, false),
        ],
        data: [
            DlpV2Instruction::CloseStateBuffer.to_vec(),
            CloseStateBufferArgs {
                commit_seq,
                state_buffer_bump,
                pending_commitment_bump,
            }
            .encode()?,
        ]
        .concat(),
    })
}
