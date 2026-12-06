use solana_program::{
    instruction::{AccountMeta, Instruction},
    pubkey::Pubkey,
};
use wheels::{layout::Encodable, DataLayoutError};

use crate::{
    compat::{Compatize, Modernize},
    pda::{delegation_state_pda, state_buffer_pda, surplus_vault_pda},
    DlpV2Instruction, UndelegateArgs,
};

/// Builds the undelegation instruction shared by Direct and fraud-proof
/// clusters.
///
/// For a Direct cluster, `Undelegate` first settles the delegated account to
/// `args.settlement_lamports`. A fraud-proof flow has already settled the
/// selected state during finalization, so undelegation only returns the account
/// to its original owner.
///
/// Without a state buffer, undelegation temporarily copies the account data into
/// `DelegationState`. This path is limited by Solana's maximum account-data
/// growth per instruction. A larger account requires a finalized full-state
/// buffer authored by the current validator. `args.state_buffer_commit_seq` and
/// `state_buffer_rent_payer` must then both be present. The buffer must contain
/// the current delegated-account bytes and, after restoration succeeds, is
/// closed to its recorded rent payer.
///
/// `state_buffer_rent_payer` must be present exactly when
/// `args.state_buffer_commit_seq` is present.
pub fn undelegate(
    current_validator: Pubkey,
    delegated_account: Pubkey,
    original_owner: Pubkey,
    delegation_cluster: Pubkey,
    delegation_rent_payer: Pubkey,
    state_buffer_rent_payer: Option<Pubkey>,
    args: UndelegateArgs,
) -> Result<Instruction, DataLayoutError> {
    let state_buffer_commit_seq = args.state_buffer_commit_seq;
    let mut accounts = vec![
        AccountMeta::new(current_validator, true),
        AccountMeta::new(delegated_account, false),
        AccountMeta::new_readonly(original_owner, false),
        AccountMeta::new(
            delegation_state_pda(&delegated_account.compatize()).modernize(),
            false,
        ),
        AccountMeta::new_readonly(delegation_cluster, false),
        AccountMeta::new(delegation_rent_payer, false),
        AccountMeta::new(
            surplus_vault_pda(&delegation_cluster.compatize()).modernize(),
            false,
        ),
    ];
    match (state_buffer_commit_seq, state_buffer_rent_payer) {
        (None, None) => {}
        (Some(commit_seq), Some(rent_payer)) => {
            accounts.extend_from_slice(&[
                AccountMeta::new(
                    state_buffer_pda(
                        &delegated_account.compatize(),
                        commit_seq,
                        &current_validator.compatize(),
                    )
                    .modernize(),
                    false,
                ),
                AccountMeta::new(rent_payer, false),
            ]);
        }
        _ => return Err(DataLayoutError::InvalidDataLength),
    }

    Ok(Instruction {
        program_id: crate::id().modernize(),
        accounts,
        data: [DlpV2Instruction::Undelegate.to_vec(), args.encode()?].concat(),
    })
}
