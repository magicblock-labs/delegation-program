use solana_program::{
    instruction::{AccountMeta, Instruction},
    pubkey::Pubkey,
};
use wheels::{layout::Encodable, DataLayoutError};

use crate::{pda::payload_buffer_pda_with_bump, CloseBufferArgs};

/// Closes the expected generation of a PayloadBuffer. Cleanup succeeds if the
/// buffer is absent or has advanced. A request ahead of a live buffer fails.
pub fn close_buffer(
    authority: Pubkey,
    buffer_id: [u8; 32],
    rent_payer: Pubkey,
    expected_generation: u64,
) -> Result<Instruction, DataLayoutError> {
    let (payload_buffer, payload_buffer_bump) =
        payload_buffer_pda_with_bump(&authority, &buffer_id);

    Ok(Instruction {
        program_id: crate::ID,
        accounts: vec![
            AccountMeta::new_readonly(authority, true),
            AccountMeta::new(payload_buffer, false),
            AccountMeta::new(rent_payer, false),
        ],
        data: [
            dpi::Instruction::CloseBuffer.to_vec(),
            CloseBufferArgs {
                buffer_id,
                payload_buffer_bump,
                expected_generation,
            }
            .encode()?,
        ]
        .concat(),
    })
}
