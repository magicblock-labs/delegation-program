use solana_program::{
    instruction::{AccountMeta, Instruction},
    pubkey::Pubkey,
};
use wheels::{layout::Encodable, DataLayoutError};

use crate::{
    pda::{delegation_state_pda, surplus_vault_pda},
    UndelegateArgs,
};

/// Builds the undelegation instruction shared by Direct and fraud-proof
/// clusters.
///
/// For a Direct cluster, `Undelegate` first settles the delegated account to
/// `args.settlement_lamports`. A fraud-proof flow has already settled the
/// selected state during finalization, so undelegation only returns the account
/// to its original owner.
///
/// Without a payload buffer, undelegation temporarily copies the account data into
/// `DelegationState`. This path is limited by Solana's maximum account-data
/// growth per instruction. A larger account requires a finalized full-state
/// buffer authored by the current validator. `args.payload_generation` and
/// `payload_buffer` must then both be present. The buffer must contain the
/// current delegated-account bytes. The caller may reuse it or close it after
/// undelegation succeeds.
pub fn undelegate(
    current_validator: Pubkey,
    delegated_account: Pubkey,
    original_owner: Pubkey,
    delegation_cluster: Pubkey,
    delegation_rent_payer: Pubkey,
    payload_buffer: Option<Pubkey>,
    args: UndelegateArgs,
) -> Result<Instruction, DataLayoutError> {
    let mut accounts = vec![
        AccountMeta::new(current_validator, true),
        AccountMeta::new(delegated_account, false),
        AccountMeta::new_readonly(original_owner, false),
        AccountMeta::new(delegation_state_pda(&delegated_account), false),
        AccountMeta::new_readonly(delegation_cluster, false),
        AccountMeta::new(delegation_rent_payer, false),
        AccountMeta::new(surplus_vault_pda(&delegation_cluster), false),
    ];
    match (args.payload_generation, payload_buffer) {
        (None, None) => {}
        (Some(_), Some(payload_buffer)) => {
            accounts.push(AccountMeta::new_readonly(payload_buffer, false));
        }
        _ => return Err(DataLayoutError::InvalidDataLength),
    }

    Ok(Instruction {
        program_id: crate::ID,
        accounts,
        data: [dpi::Instruction::Undelegate.to_vec(), args.encode()?].concat(),
    })
}
