use solana_program::{
    instruction::{AccountMeta, Instruction},
    pubkey::Pubkey,
};
use solana_sdk_ids::system_program;
use wheels::DataLayoutError;

use crate::pda::{
    delegation_state_pda, protocol_fees_vault_pda, surplus_vault_pda,
};

/// Maximum payload carried by `DelegateInline` after its one-byte tag.
pub const MAX_INLINE_DELEGATE_PAYLOAD_LEN: usize = 10 * 1024 - 1;

/// Builds an inline instruction that delegates one account to a cluster.
///
/// # Payload size and caller memory
///
/// In the normal owner-program CPI flow, Solana allows at most 10 KiB of total
/// instruction data. Account addresses and account metadata are separate and do
/// not consume this byte budget. DLP uses one byte for the instruction tag, so
/// `payload` may contain at most [`MAX_INLINE_DELEGATE_PAYLOAD_LEN`] bytes
/// (10,239 bytes).
///
/// An owner program constructing a large inline payload should keep its own SBF
/// memory limits in mind:
///
/// - Each stack frame is 4 KiB. A small payload may use the stack space still
///   available to the caller, but a near-limit payload cannot fit there.
/// - The default heap is 32 KiB. A `Vec<u8>` keeps only its small header on the
///   stack and stores its bytes on the heap, so it is usually the simpler choice
///   for a larger payload.
/// - A transaction may request a larger heap frame, up to 256 KiB, when the
///   caller needs more room. This costs additional compute units.
/// - This builder also allocates the CPI instruction data and account metadata.
///   Leave room for the caller's other allocations and avoid making multiple
///   full-size copies of the payload.
///
/// Use [`delegate_staged`] when the complete payload cannot be constructed
/// comfortably within the caller's memory budget or exceeds the inline limit.
pub fn delegate_inline(
    payer: Pubkey,
    original_owner: Pubkey,
    delegation_cluster: Pubkey,
    delegated_account: Pubkey,
    payload: &[u8],
) -> Result<Instruction, DataLayoutError> {
    delegate_many_inline(
        payer,
        original_owner,
        delegation_cluster,
        vec![delegated_account],
        payload,
    )
}

/// Builds an inline instruction that atomically delegates multiple accounts.
///
/// The payload limit documented on [`delegate_inline`] applies to the complete
/// batch, not to each delegated account.
///
/// In the normal owner-program CPI flow, each delegated PDA needs one signer-seed
/// group passed to `invoke_signed`. Solana accepts at most 16 PDA signer-seed
/// groups per CPI, so one such invocation can delegate at most 16 PDA accounts.
/// Transaction signers whose signer privilege is forwarded into the CPI do not
/// consume these groups, so this is not an on-chain Delegate entry limit. Other
/// transaction limits may reduce the practical batch size.
pub fn delegate_many_inline(
    payer: Pubkey,
    original_owner: Pubkey,
    delegation_cluster: Pubkey,
    delegated_accounts: Vec<Pubkey>,
    payload: &[u8],
) -> Result<Instruction, DataLayoutError> {
    if payload.len() > MAX_INLINE_DELEGATE_PAYLOAD_LEN {
        return Err(DataLayoutError::InvalidDataLength);
    }

    let mut data = Vec::with_capacity(1 + payload.len());
    data.push(crate::Instruction::DelegateInline as u8);
    data.extend_from_slice(payload);
    delegate_many(
        payer,
        original_owner,
        delegation_cluster,
        None,
        delegated_accounts,
        data,
    )
}

/// Builds a staged instruction that delegates one account to a cluster.
pub fn delegate_staged(
    payer: Pubkey,
    original_owner: Pubkey,
    delegation_cluster: Pubkey,
    source_buffer: Pubkey,
    delegated_account: Pubkey,
) -> Result<Instruction, DataLayoutError> {
    delegate_many_staged(
        payer,
        original_owner,
        delegation_cluster,
        source_buffer,
        vec![delegated_account],
    )
}

/// Builds a staged instruction that atomically delegates multiple accounts.
pub fn delegate_many_staged(
    payer: Pubkey,
    original_owner: Pubkey,
    delegation_cluster: Pubkey,
    source_buffer: Pubkey,
    delegated_accounts: Vec<Pubkey>,
) -> Result<Instruction, DataLayoutError> {
    delegate_many(
        payer,
        original_owner,
        delegation_cluster,
        Some(source_buffer),
        delegated_accounts,
        crate::Instruction::DelegateStaged.to_vec(),
    )
}

fn delegate_many(
    payer: Pubkey,
    original_owner: Pubkey,
    delegation_cluster: Pubkey,
    source_buffer: Option<Pubkey>,
    delegated_accounts: Vec<Pubkey>,
    data: Vec<u8>,
) -> Result<Instruction, DataLayoutError> {
    if delegated_accounts.is_empty() {
        return Err(DataLayoutError::InvalidDataLength);
    }

    let mut accounts = Vec::with_capacity(
        6 + usize::from(source_buffer.is_some()) + 2 * delegated_accounts.len(),
    );
    accounts.push(AccountMeta::new(payer, true));
    accounts.push(AccountMeta::new_readonly(original_owner, false));
    accounts.push(AccountMeta::new_readonly(delegation_cluster, false));
    accounts.push(AccountMeta::new(protocol_fees_vault_pda(), false));
    accounts.push(AccountMeta::new(
        surplus_vault_pda(&delegation_cluster),
        false,
    ));
    if let Some(source_buffer) = source_buffer {
        accounts.push(AccountMeta::new_readonly(source_buffer, false));
    }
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
        data,
    })
}
