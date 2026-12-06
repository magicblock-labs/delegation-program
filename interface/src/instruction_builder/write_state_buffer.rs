use solana_program::{
    instruction::{AccountMeta, Instruction},
    pubkey::Pubkey,
};
use solana_sdk_ids::system_program;
use wheels::layout::Encodable;

use crate::{
    compat::{Compatize, Modernize},
    pda::state_buffer_pda,
    DlpV2Instruction, WriteStateBufferArgs,
};

/// Builds one chunk write to a DLP-owned state buffer.
///
/// `WriteStateBuffer` is shared by Direct and fraud-proof flows. The expected
/// authority depends on how the buffer will be consumed:
///
/// - a Direct-cluster validator stages bytes for `CommitFinalizeFromBuffer` or
///   buffered undelegation;
/// - the current validator, acting as the operator, stages its state before
///   `ProposeCommitment`;
/// - after `RaiseChallenge`, a challenger stages its state before
///   `ChallengerReveal`.
///
/// The instruction is intentionally cluster-neutral. Any signer can create a
/// buffer under its own authority, but doing so grants no protocol role. The
/// consuming instruction decides whether that authority and payload are valid
/// for its flow.
///
/// `payer` funds the buffer account and may differ from `authority`. The first
/// write records both identities. But it creates a contract: wherever the
/// buffer is eventually closed, its rent must return to the recorded payer. Our
/// previous code violated that contract by returning rent to the validator when
/// buffered undelegation closed a buffer funded by another account.
pub fn write_state_buffer(
    payer: Pubkey,
    authority: Pubkey,
    account: Pubkey,
    args: WriteStateBufferArgs,
) -> Instruction {
    Instruction {
        program_id: crate::id().modernize(),
        accounts: vec![
            AccountMeta::new(payer, true),
            AccountMeta::new_readonly(authority, true),
            AccountMeta::new(
                state_buffer_pda(
                    &account.compatize(),
                    args.commit_seq,
                    &authority.compatize(),
                )
                .modernize(),
                false,
            ),
            AccountMeta::new_readonly(account, false),
            AccountMeta::new_readonly(system_program::id(), false),
        ],
        data: [
            DlpV2Instruction::WriteStateBuffer.to_vec(),
            args.encode().unwrap(),
        ]
        .concat(),
    }
}
