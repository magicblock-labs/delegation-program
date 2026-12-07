use solana_program::{
    instruction::{AccountMeta, Instruction},
    pubkey::Pubkey,
};

use crate::pda::{pending_commitment_pda, verifier_bond_pda};

/// Builds the instruction that approves one account-state commitment.
pub fn approve_commitment(
    verifier: Pubkey,
    delegation_cluster: Pubkey,
    account: Pubkey,
    commit_seq: u32,
) -> Instruction {
    Instruction {
        program_id: crate::ID,
        accounts: vec![
            AccountMeta::new_readonly(verifier, true),
            AccountMeta::new_readonly(
                verifier_bond_pda(&delegation_cluster, &verifier),
                false,
            ),
            AccountMeta::new(
                pending_commitment_pda(&account, commit_seq),
                false,
            ),
        ],
        data: dpi::Instruction::ApproveCommitment.to_vec(),
    }
}
