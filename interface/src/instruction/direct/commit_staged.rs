use solana_program::{
    instruction::{AccountMeta, Instruction},
    pubkey::Pubkey,
};
use wheels::{layout::Encodable, DataLayoutError};

use crate::{pda::delegation_state_pda, CommitStagedArgs};

/// Builds a direct-cluster commit that consumes a finalized PayloadBuffer.
///
/// The account must already have the committed data length. This steady-state
/// path keeps cluster-wide accounts read-only or absent so commits for different
/// delegated accounts in the same cluster can execute in parallel. Use
/// `ResizeDelegatedAccount` before this instruction when the size changes.
pub fn commit_staged(
    current_validator: Pubkey,
    delegation_cluster: Pubkey,
    delegated_account: Pubkey,
    payload_buffer: Pubkey,
    args: CommitStagedArgs,
) -> Result<Instruction, DataLayoutError> {
    // CHECKPOINT: Do not add a writable cluster-wide account to this path.
    // Its absence is what preserves parallel commits across delegated accounts.
    Ok(Instruction {
        program_id: crate::ID,
        accounts: vec![
            AccountMeta::new_readonly(current_validator, true),
            AccountMeta::new(delegated_account, false),
            AccountMeta::new(delegation_state_pda(&delegated_account), false),
            AccountMeta::new_readonly(payload_buffer, false),
            AccountMeta::new_readonly(delegation_cluster, false),
        ],
        data: [dpi::Instruction::CommitStaged.to_vec(), args.encode()?]
            .concat(),
    })
}
