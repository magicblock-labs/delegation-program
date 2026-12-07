use solana_program::{
    instruction::{AccountMeta, Instruction},
    pubkey::Pubkey,
};
use solana_sdk_ids::system_program;
use wheels::layout::Encodable;

use crate::{
    pda::{
        legacy_delegation_metadata_pda, legacy_delegation_record_pda,
        operator_bond_pda, pending_commitment_pda, state_buffer_pda,
        verifier_registry_pda,
    },
    DlpV2Instruction, ProposeCommitmentArgs,
};

/// Builds the instruction that proposes one v2 account-state commitment.
pub fn propose_commitment(
    current_validator: Pubkey,
    delegation_cluster: Pubkey,
    account: Pubkey,
    args: ProposeCommitmentArgs,
) -> Instruction {
    Instruction {
        program_id: crate::ID,
        accounts: vec![
            AccountMeta::new(current_validator, true),
            AccountMeta::new_readonly(
                operator_bond_pda(&delegation_cluster),
                false,
            ),
            AccountMeta::new(
                pending_commitment_pda(&account, args.commit_seq),
                false,
            ),
            AccountMeta::new_readonly(
                state_buffer_pda(&account, args.commit_seq, &current_validator),
                false,
            ),
            AccountMeta::new_readonly(account, false),
            AccountMeta::new_readonly(
                legacy_delegation_record_pda(&account),
                false,
            ),
            AccountMeta::new_readonly(
                legacy_delegation_metadata_pda(&account),
                false,
            ),
            AccountMeta::new_readonly(delegation_cluster, false),
            AccountMeta::new(verifier_registry_pda(&delegation_cluster), false),
            AccountMeta::new_readonly(system_program::id(), false),
        ],
        data: [
            DlpV2Instruction::ProposeCommitment.to_vec(),
            args.encode().unwrap(),
        ]
        .concat(),
    }
}
