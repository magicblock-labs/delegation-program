use solana_program::{
    instruction::{AccountMeta, Instruction},
    pubkey::Pubkey,
};
use wheels::{layout::Encodable, DataLayoutError};

use crate::{
    compat::{Compatize, Modernize},
    pda::delegation_state_pda,
    CommitFinalizeArgs, DlpV2Instruction,
};

/// Builds a direct-cluster commit that carries its payload inline.
///
/// The account must already have the committed data length. This steady-state
/// path keeps cluster-wide accounts read-only or absent so commits for different
/// delegated accounts in the same cluster can execute in parallel. Use
/// `ResizeDelegatedAccount` before this instruction when the size changes.
pub fn commit_finalize(
    current_validator: Pubkey,
    delegation_cluster: Pubkey,
    delegated_account: Pubkey,
    args: CommitFinalizeArgs,
) -> Result<Instruction, DataLayoutError> {
    // CHECKPOINT: Do not add a writable cluster-wide account to this path.
    // Its absence is what preserves parallel commits across delegated accounts.
    Ok(Instruction {
        program_id: crate::id().modernize(),
        accounts: vec![
            AccountMeta::new_readonly(current_validator, true),
            AccountMeta::new(delegated_account, false),
            AccountMeta::new(
                delegation_state_pda(&delegated_account.compatize())
                    .modernize(),
                false,
            ),
            AccountMeta::new_readonly(delegation_cluster, false),
        ],
        data: [DlpV2Instruction::CommitFinalize.to_vec(), args.encode()?]
            .concat(),
    })
}
