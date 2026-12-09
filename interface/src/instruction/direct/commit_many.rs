use solana_program::{
    instruction::{AccountMeta, Instruction},
    pubkey::Pubkey,
};
use wheels::{layout::Encodable, DataLayoutError};

use crate::{
    pda::delegation_state_pda, CommitManyEntryHeader, CommitManyStagedArgs,
    CommitPayloadKind,
};

/// One delegated-account update in a CommitMany batch.
pub struct CommitManyEntry<'a> {
    pub delegated_account: Pubkey,
    pub commit_seq: u32,
    pub allow_undelegation: bool,
    pub payload_kind: CommitPayloadKind,
    pub payload: &'a [u8],
}

/// Payload bytes and the matching staged commit instruction.
pub struct StagedCommitMany {
    pub payload: Vec<u8>,
    pub instruction: Instruction,
}

/// Builds a Direct batch commit carrying its record stream inline.
pub fn commit_many_inline(
    current_validator: Pubkey,
    delegation_cluster: Pubkey,
    entries: &[CommitManyEntry<'_>],
) -> Result<Instruction, DataLayoutError> {
    let payload = encode_commit_many_payload(entries)?;
    let accounts = commit_many_accounts(
        current_validator,
        delegation_cluster,
        None,
        entries,
    )?;

    Ok(Instruction {
        program_id: crate::ID,
        accounts,
        data: [crate::Instruction::CommitManyInline.to_vec(), payload].concat(),
    })
}

/// Builds one encoded payload and the staged Direct batch commit that consumes it.
pub fn commit_many_staged(
    current_validator: Pubkey,
    delegation_cluster: Pubkey,
    payload_buffer: Pubkey,
    payload_generation: u64,
    entries: &[CommitManyEntry<'_>],
) -> Result<StagedCommitMany, DataLayoutError> {
    let payload = encode_commit_many_payload(entries)?;
    let accounts = commit_many_accounts(
        current_validator,
        delegation_cluster,
        Some(payload_buffer),
        entries,
    )?;
    let args = CommitManyStagedArgs { payload_generation };

    Ok(StagedCommitMany {
        payload,
        instruction: Instruction {
            program_id: crate::ID,
            accounts,
            data: [
                crate::Instruction::CommitManyStaged.to_vec(),
                args.encode()?,
            ]
            .concat(),
        },
    })
}

fn encode_commit_many_payload(
    entries: &[CommitManyEntry<'_>],
) -> Result<Vec<u8>, DataLayoutError> {
    if entries.is_empty() {
        return Err(DataLayoutError::InvalidDataLength);
    }

    let encoded_len = entries.iter().try_fold(0usize, |len, entry| {
        let payload_len = u32::try_from(entry.payload.len())
            .map_err(|_| DataLayoutError::LengthExceedsCapacity)?;
        let record_len = CommitManyEntryHeader::DATA_LEN
            .checked_add(payload_len as usize)
            .ok_or(DataLayoutError::LengthExceedsCapacity)?;
        len.checked_add(record_len)
            .ok_or(DataLayoutError::LengthExceedsCapacity)
    })?;
    let mut encoded = Vec::with_capacity(encoded_len);

    for entry in entries {
        let header = CommitManyEntryHeader {
            commit_seq: entry.commit_seq,
            allow_undelegation: entry.allow_undelegation,
            payload_kind: entry.payload_kind.value(),
            payload_len: u32::try_from(entry.payload.len())
                .map_err(|_| DataLayoutError::LengthExceedsCapacity)?,
        };
        encoded.extend_from_slice(&header.encode()?);
        encoded.extend_from_slice(entry.payload);
    }

    Ok(encoded)
}

fn commit_many_accounts(
    current_validator: Pubkey,
    delegation_cluster: Pubkey,
    payload_buffer: Option<Pubkey>,
    entries: &[CommitManyEntry<'_>],
) -> Result<Vec<AccountMeta>, DataLayoutError> {
    if entries.is_empty() {
        return Err(DataLayoutError::InvalidDataLength);
    }

    let mut accounts = Vec::with_capacity(
        2 + usize::from(payload_buffer.is_some()) + 2 * entries.len(),
    );
    accounts.push(AccountMeta::new_readonly(current_validator, true));
    accounts.push(AccountMeta::new_readonly(delegation_cluster, false));
    if let Some(payload_buffer) = payload_buffer {
        accounts.push(AccountMeta::new_readonly(payload_buffer, false));
    }
    for entry in entries {
        accounts.push(AccountMeta::new(entry.delegated_account, false));
        accounts.push(AccountMeta::new(
            delegation_state_pda(&entry.delegated_account),
            false,
        ));
    }

    Ok(accounts)
}
