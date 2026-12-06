use solana_program::{
    instruction::{AccountMeta, Instruction},
    pubkey::Pubkey,
};
use solana_sdk_ids::system_program;
use wheels::DataLayoutError;

use crate::{
    compat::{Compatize, Modernize},
    legacy::pda::{fees_vault_pda, DELEGATE_BUFFER_TAG},
    pda::{delegation_state_pda, surplus_vault_pda},
    DlpV2Instruction,
};

/// Builds an instruction that delegates one account to a cluster.
pub fn delegate(
    payer: Pubkey,
    original_owner: Pubkey,
    delegation_cluster: Pubkey,
    delegated_account: Pubkey,
) -> Result<Instruction, DataLayoutError> {
    delegate_many(
        payer,
        original_owner,
        delegation_cluster,
        vec![delegated_account],
    )
}

/// Builds an instruction that atomically delegates multiple accounts to a cluster.
///
/// In the normal owner-program CPI flow, each delegated PDA needs one signer-seed
/// group passed to `invoke_signed`. Solana accepts at most 16 PDA signer-seed
/// groups per CPI, so one such invocation can delegate at most 16 PDA accounts.
/// Transaction signers whose signer privilege is forwarded into the CPI do not
/// consume these groups, so this is not an on-chain Delegate entry limit. Other
/// transaction limits may reduce the practical batch size.
pub fn delegate_many(
    payer: Pubkey,
    original_owner: Pubkey,
    delegation_cluster: Pubkey,
    delegated_accounts: Vec<Pubkey>,
) -> Result<Instruction, DataLayoutError> {
    if delegated_accounts.is_empty() {
        return Err(DataLayoutError::InvalidDataLength);
    }

    let mut accounts = Vec::with_capacity(6 + 3 * delegated_accounts.len());
    accounts.push(AccountMeta::new(payer, true));
    accounts.push(AccountMeta::new_readonly(original_owner, false));
    accounts.push(AccountMeta::new_readonly(delegation_cluster, false));
    accounts.push(AccountMeta::new_readonly(system_program::id(), false));
    accounts.push(AccountMeta::new(fees_vault_pda().modernize(), false));
    accounts.push(AccountMeta::new(
        surplus_vault_pda(&delegation_cluster.compatize()).modernize(),
        false,
    ));

    for delegated_account in delegated_accounts {
        let delegate_buffer = Pubkey::find_program_address(
            &[DELEGATE_BUFFER_TAG, delegated_account.as_ref()],
            &original_owner,
        )
        .0;
        let delegation_state =
            delegation_state_pda(&delegated_account.compatize());

        accounts.extend_from_slice(&[
            AccountMeta::new(delegated_account, true),
            AccountMeta::new_readonly(delegate_buffer, false),
            AccountMeta::new(delegation_state.modernize(), false),
        ]);
    }

    Ok(Instruction {
        program_id: crate::id().modernize(),
        accounts,
        data: DlpV2Instruction::Delegate.to_vec(),
    })
}
