use core::cmp::Ordering;

use bytemuck::cast_ref;
use delegation_program_interface as dpi;
use dpi::{
    error::DlpError, pda::PAYLOAD_BUFFER_SEED, CloseBufferArgs, PayloadBuffer,
};
use pinocchio::{
    address::address_eq, error::ProgramError, AccountView, ProgramResult,
};
use wheels::{
    layout::Decodable, require, require_eq, require_eq_keys,
    require_n_accounts, require_owned_by, require_signer,
};

use crate::requires::is_uninitialized_account;

/// Close the expected generation of an unlocked PayloadBuffer and refund its rent.
///
/// The operation is idempotent so validator cleanup can safely retry it after
/// an uncertain transaction result.
///
/// Accounts:
/// 0: `[signer]`   buffer authority
/// 1: `[writable]` PayloadBuffer PDA, initialized or not
/// 2: `[writable]` stored PayloadBuffer rent payer
#[inline(never)]
pub fn process_close_buffer(
    accounts: &[AccountView],
    data: &[u8],
) -> ProgramResult {
    let [
        authority, // force multi-line
        payload_buffer,
        rent_payer,
    ] = require_n_accounts!(accounts, 3);

    require_signer!(authority);
    require!(rent_payer.is_writable(), ProgramError::Immutable);

    let args = CloseBufferArgs::decode(data)?;
    let payload_buffer_bump = [args.payload_buffer_bump()];
    dpi::require_pda!(
        payload_buffer,
        &[
            PAYLOAD_BUFFER_SEED,
            authority.address().as_ref(),
            args.buffer_id().as_ref(),
            &payload_buffer_bump,
        ],
        &crate::ID,
        true
    );

    if is_uninitialized_account(payload_buffer) {
        return Ok(());
    }

    require_owned_by!(payload_buffer, &crate::ID);
    let payload_buffer_data = payload_buffer.try_borrow()?;
    let state = PayloadBuffer::decode(payload_buffer_data.as_ref())?;
    require_eq!(
        &state.discriminator(),
        &PayloadBuffer::DISCRIMINATOR,
        ProgramError::InvalidAccountData
    );
    require_eq!(
        state.bump(),
        args.payload_buffer_bump(),
        ProgramError::InvalidAccountData
    );
    require_eq_keys!(
        state.authority(),
        authority.address(),
        DlpError::InvalidAuthority
    );
    require_eq_keys!(
        cast_ref(state.buffer_id()),
        cast_ref(args.buffer_id()),
        ProgramError::InvalidAccountData
    );
    match state.generation().cmp(&args.expected_generation()) {
        Ordering::Greater => return Ok(()),
        Ordering::Less => return Err(ProgramError::InvalidInstructionData),
        Ordering::Equal => {}
    }
    require_eq_keys!(
        state.rent_payer(),
        rent_payer.address(),
        DlpError::InvalidPayloadBufferRentPayer
    );
    require!(state.locked_by().is_none(), DlpError::PayloadBufferInUse);

    drop(payload_buffer_data);
    rent_payer.set_lamports(
        rent_payer
            .lamports()
            .checked_add(payload_buffer.lamports())
            .ok_or(DlpError::Overflow)?,
    );
    payload_buffer.set_lamports(0);
    unsafe {
        payload_buffer.assign(&pinocchio_system::ID);
    }
    payload_buffer.resize(0)
}
