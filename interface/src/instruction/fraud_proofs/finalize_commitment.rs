use solana_program::{
    instruction::{AccountMeta, Instruction},
    pubkey::Pubkey,
};
use solana_sdk_ids::system_program;

use crate::pda::{
    challenge_pda, legacy_delegation_metadata_pda,
    legacy_delegation_record_pda, pending_commitment_pda,
};

/// Builds the instruction that finalizes one approved commitment.
pub fn finalize_commitment(
    operator: Pubkey,
    delegation_cluster: Pubkey,
    account: Pubkey,
    commit_seq: u32,
    payload_buffer: Pubkey,
) -> Instruction {
    finalize_commitment_with_state_authority(
        operator,
        delegation_cluster,
        account,
        commit_seq,
        payload_buffer,
        None,
    )
}

/// Builds the instruction that finalizes a resolver-selected challenger state.
pub fn finalize_challenger_commitment(
    challenger: Pubkey,
    delegation_cluster: Pubkey,
    account: Pubkey,
    commit_seq: u32,
    payload_buffer: Pubkey,
) -> Instruction {
    let challenge = challenge_pda(&account, commit_seq, &challenger);

    finalize_commitment_with_state_authority(
        challenger,
        delegation_cluster,
        account,
        commit_seq,
        payload_buffer,
        Some(challenge),
    )
}

fn finalize_commitment_with_state_authority(
    state_authority: Pubkey,
    delegation_cluster: Pubkey,
    account: Pubkey,
    commit_seq: u32,
    payload_buffer: Pubkey,
    challenge: Option<Pubkey>,
) -> Instruction {
    let mut accounts = vec![
        AccountMeta::new(state_authority, true),
        AccountMeta::new(pending_commitment_pda(&account, commit_seq), false),
        AccountMeta::new(account, false),
        AccountMeta::new(legacy_delegation_record_pda(&account), false),
        AccountMeta::new(legacy_delegation_metadata_pda(&account), false),
        AccountMeta::new(payload_buffer, false),
        AccountMeta::new_readonly(delegation_cluster, false),
        AccountMeta::new_readonly(system_program::id(), false),
    ];
    if let Some(challenge) = challenge {
        accounts.push(AccountMeta::new_readonly(challenge, false));
    }

    Instruction {
        program_id: crate::ID,
        accounts,
        data: dpi::Instruction::FinalizeCommitment.to_vec(),
    }
}
