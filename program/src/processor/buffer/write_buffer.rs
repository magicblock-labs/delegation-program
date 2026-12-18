use bytemuck::cast_ref;
use delegation_program_interface as dpi;
use dpi::{
    error::DlpError, pda::PAYLOAD_BUFFER_SEED, PayloadBuffer, WriteBufferArgs,
};
use pinocchio::{
    cpi::{Seed, Signer},
    error::ProgramError,
    sysvars::{rent::Rent, Sysvar},
    AccountView, ProgramResult,
};
use wheels::{
    layout::{Decodable, Encodable, MaxLenStorage, ResizeRentPolicy},
    require_eq, require_eq_keys, require_gt, require_le, require_n_accounts,
    require_ne, require_signer,
};

use crate::{
    legacy::processor::fast::utils::pda::{
        create_pda_with_rent_exempt_lamports, top_up_pda_rent,
    },
    requires::{
        is_uninitialized_account, require_initialized_pda,
        require_uninitialized_pda, StandardCtx,
    },
};

/// Write opaque payload bytes into a reusable DLP-owned PayloadBuffer.
///
/// The instruction is cluster-neutral and assigns no meaning to the payload.
/// Any signer may create a buffer under its own authority; consumers decide
/// whether that authority and generation are valid for their protocol flow.
///
/// A newer generation resets the active payload, hash, and finalized flag while
/// retaining allocated capacity. The recorded rent payer is fixed for the
/// lifetime of the buffer and funds any later growth.
///
/// `WriteBuffer` is deliberately authority-neutral because both sides may use
/// it:
///
/// - Direct flow: the validator uploads payload bytes for `CommitStaged` and
///   large-account undelegation.
/// - Fraud-proof operator flow: the current validator/operator uploads and
///   finalizes its state before `ProposeCommitment`.
/// - Fraud-proof challenger flow: the challenger uploads its state after
///   `RaiseChallenge` and before `ChallengerReveal`.
///
/// Accounts:
/// 0: `[signer, writable]` payer recorded for rent and later growth
/// 1: `[signer]`           authority identity for this buffer
/// 2: `[writable]`         PayloadBuffer PDA
/// 3: `[]`                 system program, required by system CPI
#[inline(never)]
pub fn process_write_buffer(
    accounts: &[AccountView],
    data: &[u8],
) -> ProgramResult {
    let [
        payer, // force multi-line
        authority,
        payload_buffer,
        _system_program,
    ] = require_n_accounts!(accounts, 4);

    require_signer!(payer);
    require_signer!(authority);

    let args = WriteBufferArgs::decode(data)?;
    let (offset, write_end) = validate_args(&args)?;

    let payload_buffer_seeds = [
        PAYLOAD_BUFFER_SEED,
        authority.address().as_ref(),
        args.buffer_id().as_ref(),
    ];

    if is_uninitialized_account(payload_buffer) {
        require_eq!(offset, 0, ProgramError::InvalidInstructionData);

        let payload_buffer_bump = require_uninitialized_pda(
            payload_buffer,
            &payload_buffer_seeds,
            &crate::ID,
            true,
            StandardCtx::new("payload buffer"),
        )?;
        let initial_payload_capacity = (args.total_len() as usize)
            .min(PayloadBuffer::MAX_INITIAL_PAYLOAD_LEN);
        require_le!(
            write_end,
            initial_payload_capacity,
            ProgramError::InvalidInstructionData
        );

        let final_len = PayloadBuffer::account_data_len_for_payload_capacity(
            args.total_len() as usize,
        )?;
        let rent_exempt_lamports =
            Rent::get()?.try_minimum_balance(final_len)?;

        create_pda_with_rent_exempt_lamports(
            payload_buffer,
            &crate::ID,
            PayloadBuffer::MIN_DATA_LEN,
            rent_exempt_lamports,
            &[Signer::from(&[
                Seed::from(PAYLOAD_BUFFER_SEED),
                Seed::from(authority.address().as_ref()),
                Seed::from(args.buffer_id().as_ref()),
                Seed::from(&[payload_buffer_bump]),
            ])],
            payer,
        )?;

        PayloadBuffer {
            discriminator: PayloadBuffer::DISCRIMINATOR,
            bump: payload_buffer_bump,
            authority: *authority.address(),
            rent_payer: *payer.address(),
            buffer_id: *args.buffer_id(),
            generation: args.generation(),
            locked_by: None,
            data_hash: [0; 32],
            total_len: args.total_len(),
            finalized: false,
            payload_alignment_padding: [0],
            payload: Vec::new(),
        }
        .encode_to(payload_buffer.try_borrow_mut()?.as_mut())?;
    } else {
        require_initialized_pda(
            payload_buffer,
            &payload_buffer_seeds,
            &crate::ID,
            true,
            "payload buffer",
        )?;
        prepare_existing_generation(
            payer,
            authority,
            payload_buffer,
            &args,
            offset,
        )?;
    }

    write_chunk(payload_buffer, &args, offset, write_end)
}

fn validate_args(
    args: &dpi::WriteBufferArgsView<'_>,
) -> Result<(usize, usize), ProgramError> {
    require_le!(
        args.total_len(),
        PayloadBuffer::MAX_TOTAL_PAYLOAD_LEN,
        ProgramError::InvalidInstructionData
    );
    let offset = args.offset() as usize;

    if args.total_len() == 0 {
        require_eq!(
            args.chunk().len(),
            0,
            ProgramError::InvalidInstructionData
        );
        require_eq!(offset, 0, ProgramError::InvalidInstructionData);
    } else {
        require_ne!(
            args.chunk().len(),
            0,
            ProgramError::InvalidInstructionData
        );
    }

    let write_end = offset
        .checked_add(args.chunk().len())
        .ok_or(DlpError::Overflow)?;
    require_le!(
        write_end,
        args.total_len() as usize,
        ProgramError::InvalidInstructionData
    );

    Ok((offset, write_end))
}

fn prepare_existing_generation(
    payer: &AccountView,
    authority: &AccountView,
    payload_buffer_account: &AccountView,
    args: &dpi::WriteBufferArgsView<'_>,
    offset: usize,
) -> ProgramResult {
    let account_data = payload_buffer_account.try_borrow()?;
    let buffer = PayloadBuffer::decode(account_data.as_ref())?;

    require_eq!(
        &buffer.discriminator(),
        &PayloadBuffer::DISCRIMINATOR,
        ProgramError::InvalidAccountData
    );
    require_eq_keys!(
        buffer.authority(),
        authority.address(),
        DlpError::InvalidAuthority
    );
    require_eq_keys!(
        buffer.rent_payer(),
        payer.address(),
        DlpError::InvalidPayloadBufferRentPayer
    );
    require_eq_keys!(
        cast_ref(buffer.buffer_id()),
        cast_ref(args.buffer_id()),
        ProgramError::InvalidAccountData
    );

    // detect ongoing write
    if args.generation() == buffer.generation() {
        require_eq!(
            buffer.total_len(),
            args.total_len(),
            ProgramError::InvalidInstructionData
        );
        return Ok(());
    }

    require_gt!(
        args.generation(),
        buffer.generation(),
        ProgramError::InvalidInstructionData
    );
    require_eq!(offset, 0, ProgramError::InvalidInstructionData);
    require_eq!(
        buffer.locked_by().is_none(),
        true,
        DlpError::PayloadBufferInUse
    );

    let payload_capacity = buffer.payload().capacity();
    drop(account_data);

    if args.total_len() as usize > payload_capacity {
        top_up_pda_rent(
            payer,
            payload_buffer_account,
            PayloadBuffer::account_data_len_for_payload_capacity(
                args.total_len() as usize,
            )?,
        )?;
    }

    let mut buffer = PayloadBuffer::decode_mut(payload_buffer_account)?;
    buffer.generation_mut().set(args.generation());
    *buffer.data_hash_mut() = [0; 32];
    buffer.total_len_mut().set(args.total_len());
    buffer.finalized_mut().set(false);
    buffer.payload_mut().clear()
}

fn write_chunk(
    payload_buffer_account: &AccountView,
    args: &dpi::WriteBufferArgsView<'_>,
    offset: usize,
    write_end: usize,
) -> ProgramResult {
    let buffer_fields = validate_payload_buffer(payload_buffer_account, args)?;

    // Accept an already-written matching chunk so transaction retries are idempotent.
    if offset < buffer_fields.payload_len {
        return validate_idempotent_retry(
            payload_buffer_account,
            args.chunk(),
            offset,
            write_end,
            buffer_fields.payload_len,
        );
    }

    require_eq!(
        buffer_fields.finalized,
        false,
        ProgramError::InvalidInstructionData
    );
    require_eq!(
        offset,
        buffer_fields.payload_len,
        ProgramError::InvalidInstructionData
    );

    let resize_step = if buffer_fields.payload_capacity == 0 {
        PayloadBuffer::MAX_INITIAL_PAYLOAD_LEN
    } else {
        PayloadBuffer::MAX_ACCOUNT_DATA_GROWTH_PER_WRITE
    };

    // Append the chunk through MaxLenStorage. ExtendableVec grows the backing
    // account as needed, while MaxLenStorage limits each growth to `resize_step`
    // and clamps the final growth to the exact account length required for
    // `total_len`.
    // Rent is topped up to the target size before chunk growth begins, so
    // CallerManaged avoids another rent transfer during each resize.
    // ResizeRentPolicy::Payer would fund each resize through a System Program
    // transfer and could be less efficient for a multi-chunk upload.
    PayloadBuffer::decode_mut(&MaxLenStorage::for_account(
        payload_buffer_account,
        PayloadBuffer::account_data_len_for_payload_capacity(
            buffer_fields.total_len,
        )?,
        resize_step,
        ResizeRentPolicy::CallerManaged,
    ))?
    .payload_mut()
    .extend_from_slice(args.chunk())?;

    let data_hash = if write_end == buffer_fields.total_len {
        let account_data = payload_buffer_account.try_borrow()?;
        let state = PayloadBuffer::decode(account_data.as_ref())?;
        let payload = state.payload();
        require_eq!(
            payload.len(),
            state.total_len() as usize,
            ProgramError::InvalidAccountData
        );
        Some(account_data_hash(payload.as_slice()))
    } else {
        None
    };

    if let Some(data_hash) = data_hash {
        let mut state = PayloadBuffer::decode_mut(payload_buffer_account)?;
        *state.data_hash_mut() = data_hash;
        state.finalized_mut().set(true);
    }

    Ok(())
}

struct PayloadBufferFields {
    total_len: usize,
    payload_len: usize,
    payload_capacity: usize,
    finalized: bool,
}

fn validate_payload_buffer(
    payload_buffer_account: &AccountView,
    args: &dpi::WriteBufferArgsView<'_>,
) -> Result<PayloadBufferFields, ProgramError> {
    let account_data = payload_buffer_account.try_borrow()?;
    let buffer = PayloadBuffer::decode(account_data.as_ref())?;

    require_eq!(
        buffer.generation(),
        args.generation(),
        ProgramError::InvalidInstructionData
    );
    require_eq!(
        buffer.total_len(),
        args.total_len(),
        ProgramError::InvalidInstructionData
    );
    require_eq!(
        &buffer.payload_alignment_padding(),
        &[0],
        ProgramError::InvalidAccountData
    );
    require_le!(
        buffer.payload().len(),
        buffer.total_len() as usize,
        ProgramError::InvalidAccountData
    );
    require_eq!(
        account_data.len(),
        PayloadBuffer::account_data_len_for_payload_capacity(
            buffer.payload().capacity()
        )?,
        ProgramError::InvalidAccountData
    );

    Ok(PayloadBufferFields {
        total_len: buffer.total_len() as usize,
        payload_len: buffer.payload().len(),
        payload_capacity: buffer.payload().capacity(),
        finalized: buffer.finalized(),
    })
}

fn validate_idempotent_retry(
    payload_buffer_account: &AccountView,
    chunk: &[u8],
    offset: usize,
    write_end: usize,
    payload_len: usize,
) -> ProgramResult {
    require_le!(write_end, payload_len, ProgramError::InvalidInstructionData);

    let account_data = payload_buffer_account.try_borrow()?;
    let buffer = PayloadBuffer::decode(account_data.as_ref())?;

    // Matching the stored bytes proves that repeating this write has no effect.
    require_eq!(
        &buffer.payload().as_slice()[offset..write_end],
        chunk,
        ProgramError::InvalidInstructionData
    );

    Ok(())
}

fn account_data_hash(data: &[u8]) -> [u8; 32] {
    solana_sha256_hasher::hashv(&[b"magicblock.account_data.v1", data])
        .to_bytes()
}
