use solana_program::{
    instruction::{AccountMeta, Instruction},
    pubkey::Pubkey,
};
use solana_sdk_ids::system_program;
use wheels::{layout::Encodable, DataLayoutError};

use crate::{
    compat::{Compatize, Modernize},
    legacy::pda::{fees_vault_pda, DELEGATE_BUFFER_TAG},
    pda::{delegation_state_pda, surplus_vault_pda},
    DelegateAccountArgs, DelegateArgs, DelegationSeed, DlpV2Instruction,
};

/// One account to include in a Delegate instruction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DelegateEntry {
    /// Account to delegate.
    pub delegated_account: Pubkey,

    /// Bump used with `seeds` to derive an off-curve delegated account.
    pub delegated_account_bump: u8,

    /// Original owner-program seeds used to derive the delegated account.
    pub seeds: Vec<DelegationSeed>,
}

impl DelegateEntry {
    pub fn new(
        delegated_account: Pubkey,
        delegated_account_bump: u8,
        seeds: Vec<DelegationSeed>,
    ) -> Self {
        Self {
            delegated_account,
            delegated_account_bump,
            seeds,
        }
    }
}

/// Builds an instruction that delegates one account to a cluster.
pub fn delegate(
    payer: Pubkey,
    original_owner: Pubkey,
    delegation_cluster: Pubkey,
    entry: DelegateEntry,
) -> Result<Instruction, DataLayoutError> {
    delegate_many(payer, original_owner, delegation_cluster, vec![entry])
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
    entries: Vec<DelegateEntry>,
) -> Result<Instruction, DataLayoutError> {
    if entries.is_empty() {
        return Err(DataLayoutError::InvalidDataLength);
    }

    let mut accounts = Vec::with_capacity(6 + 3 * entries.len());
    accounts.push(AccountMeta::new(payer, true));
    accounts.push(AccountMeta::new_readonly(original_owner, false));
    accounts.push(AccountMeta::new_readonly(delegation_cluster, false));
    accounts.push(AccountMeta::new_readonly(system_program::id(), false));
    accounts.push(AccountMeta::new(fees_vault_pda().modernize(), false));
    accounts.push(AccountMeta::new(
        surplus_vault_pda(&delegation_cluster.compatize()).modernize(),
        false,
    ));

    let mut args = Vec::with_capacity(entries.len());
    for entry in entries {
        let (delegate_buffer, delegate_buffer_bump) =
            Pubkey::find_program_address(
                &[DELEGATE_BUFFER_TAG, entry.delegated_account.as_ref()],
                &original_owner,
            );
        let delegation_state =
            delegation_state_pda(&entry.delegated_account.compatize());

        accounts.extend_from_slice(&[
            AccountMeta::new(entry.delegated_account, true),
            AccountMeta::new(delegate_buffer, false),
            AccountMeta::new(delegation_state.modernize(), false),
        ]);
        args.push(DelegateAccountArgs {
            delegate_buffer_bump,
            delegated_account_bump: entry.delegated_account_bump,
            seeds: entry.seeds,
        });
    }

    let data = [
        DlpV2Instruction::Delegate.to_vec(),
        DelegateArgs { entries: args }.encode()?,
    ]
    .concat();

    Ok(Instruction {
        program_id: crate::id().modernize(),
        accounts,
        data,
    })
}
