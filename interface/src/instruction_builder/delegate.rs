use solana_program::{
    instruction::{AccountMeta, Instruction},
    pubkey::Pubkey,
};
use solana_sdk_ids::system_program;
use wheels::{layout::Encodable, DataLayoutError};

use crate::{
    compat::{Compatize, Modernize},
    legacy::pda::DELEGATE_BUFFER_TAG,
    pda::delegation_state_pda_with_bump,
    DelegateArgs, DlpV2Instruction,
};

/// Builds the shared instruction that delegates an account to one cluster.
pub fn delegate(
    payer: Pubkey,
    delegated_account: Pubkey,
    original_owner: Pubkey,
    delegation_cluster: Pubkey,
    mut args: DelegateArgs,
) -> Result<Instruction, DataLayoutError> {
    let (delegate_buffer, delegate_buffer_bump) = Pubkey::find_program_address(
        &[DELEGATE_BUFFER_TAG, delegated_account.as_ref()],
        &original_owner,
    );
    let (delegation_state, delegation_state_bump) =
        delegation_state_pda_with_bump(&delegated_account.compatize());
    args.delegate_buffer_bump = delegate_buffer_bump;
    args.delegation_state_bump = delegation_state_bump;
    let data = [DlpV2Instruction::Delegate.to_vec(), args.encode()?].concat();

    Ok(Instruction {
        program_id: crate::id().modernize(),
        accounts: vec![
            AccountMeta::new(payer, true),
            AccountMeta::new(delegated_account, true),
            AccountMeta::new_readonly(original_owner, false),
            AccountMeta::new(delegate_buffer, false),
            AccountMeta::new(delegation_state.modernize(), false),
            AccountMeta::new_readonly(delegation_cluster, false),
            AccountMeta::new_readonly(system_program::id(), false),
        ],
        data,
    })
}
