use solana_program::{
    instruction::{AccountMeta, Instruction},
    pubkey::Pubkey,
};
use solana_sdk_ids::system_program;
use wheels::DataLayoutError;

use crate::pda::{
    delegation_state_pda, protocol_fees_vault_pda, surplus_vault_pda,
};

/// Builds an instruction that delegates one account to a cluster.
pub fn delegate(
    payer: Pubkey,
    original_owner: Pubkey,
    delegation_cluster: Pubkey,
    source_buffer: Pubkey,
    delegated_account: Pubkey,
) -> Result<Instruction, DataLayoutError> {
    delegate_many(
        payer,
        original_owner,
        delegation_cluster,
        source_buffer,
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
    source_buffer: Pubkey,
    delegated_accounts: Vec<Pubkey>,
) -> Result<Instruction, DataLayoutError> {
    if delegated_accounts.is_empty() {
        return Err(DataLayoutError::InvalidDataLength);
    }

    let mut accounts = Vec::with_capacity(7 + 2 * delegated_accounts.len());
    accounts.push(AccountMeta::new(payer, true));
    accounts.push(AccountMeta::new_readonly(original_owner, false));
    accounts.push(AccountMeta::new_readonly(delegation_cluster, false));
    accounts.push(AccountMeta::new(protocol_fees_vault_pda(), false));
    accounts.push(AccountMeta::new(
        surplus_vault_pda(&delegation_cluster),
        false,
    ));
    accounts.push(AccountMeta::new_readonly(source_buffer, false));
    accounts.push(AccountMeta::new_readonly(system_program::id(), false));

    for delegated_account in delegated_accounts {
        let delegation_state = delegation_state_pda(&delegated_account);

        accounts.extend_from_slice(&[
            AccountMeta::new(delegated_account, true),
            AccountMeta::new(delegation_state, false),
        ]);
    }

    Ok(Instruction {
        program_id: crate::ID,
        accounts,
        data: dpi::Instruction::Delegate.to_vec(),
    })
}
