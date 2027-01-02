#[cfg(verus_keep_ghost)]
use {crate::delegate as spec, vstd::prelude::*};

use super::{Cursor, Reject, ACTIVE};

#[cfg_attr(verus_keep_ghost, verus_spec(result =>
    ensures result.is_ok() == spec::valid_batch(signed, slots)
))]
#[inline(always)]
pub(crate) fn batch(signed: bool, slots: usize) -> Result<(), Reject> {
    if !signed {
        return Err(Reject::MissingSignature);
    }
    if slots == 0 || !slots.is_multiple_of(2) {
        return Err(Reject::InvalidInstruction);
    }
    Ok(())
}

#[cfg_attr(verus_keep_ghost, verus_spec(result =>
    ensures result.is_ok() == spec::accepts_deposits(paused, bound_fee_vault, writable)
))]
#[inline(always)]
pub(crate) fn cluster(
    paused: bool,
    bound_fee_vault: bool,
    writable: bool,
) -> Result<(), Reject> {
    if paused || !bound_fee_vault {
        return Err(Reject::InvalidData);
    }
    if !writable {
        return Err(Reject::Immutable);
    }
    Ok(())
}

#[cfg_attr(verus_keep_ghost, verus_spec(result =>
    ensures result.is_ok() == (signed && owned)
))]
#[inline(always)]
pub(crate) fn account(signed: bool, owned: bool) -> Result<(), Reject> {
    if !signed {
        return Err(Reject::MissingSignature);
    }
    if !owned {
        return Err(Reject::InvalidOwner);
    }
    Ok(())
}

/// Bring the state PDA to this target before distributing fees and any
/// rent top-up. The system CPI credits only the shortfall for a funded PDA.
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub(crate) struct Funding {
    pub target: u64,
    pub outgoing: u64,
    pub top_up: u64,
}

#[cfg_attr(verus_keep_ghost, verus_spec(result =>
    ensures spec::funding_contract(balance, empty, rent, state_rent, fee, result)
))]
#[inline(always)]
pub(crate) fn funding(
    balance: u64,
    empty: bool,
    rent: u64,
    state_rent: u64,
    fee: u64,
) -> Result<Funding, Reject> {
    let top_up = if balance == 0 && empty { rent } else { 0 };
    let outgoing = fee.checked_add(top_up).ok_or(Reject::Overflow)?;
    let target = state_rent.checked_add(outgoing).ok_or(Reject::Overflow)?;
    Ok(Funding {
        target,
        outgoing,
        top_up,
    })
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
pub(crate) struct Opening {
    pub balance: u64,
    pub reserve: u64,
    pub surplus: u64,
    pub cursor: Cursor,
}

/// Use the balance actually observed after the CPI and top-up.
#[cfg_attr(verus_keep_ghost, verus_spec(result =>
    ensures spec::opening_contract(balance, rent, result)
))]
#[inline(always)]
pub(crate) fn open(balance: u64, rent: u64) -> Result<Opening, Reject> {
    if balance < rent {
        return Err(Reject::InsufficientRent);
    }
    Ok(Opening {
        balance,
        reserve: rent,
        surplus: balance - rent,
        cursor: Cursor {
            seq: 0,
            requester: ACTIVE,
        },
    })
}

#[cfg_attr(verus_keep_ghost, verus_spec(result =>
    ensures spec::payload_contract(payload, len, result)
))]
#[inline(always)]
pub(crate) fn take_payload(
    payload: &[u8],
    len: usize,
) -> Result<(&[u8], &[u8]), Reject> {
    if payload.len() < len {
        return Err(Reject::InvalidData);
    }
    Ok(payload.split_at(len))
}

#[cfg_attr(verus_keep_ghost, verus_spec(result =>
    ensures result.is_ok() == (tail.len() == 0)
))]
#[inline(always)]
pub(crate) fn end_of_payload(tail: &[u8]) -> Result<(), Reject> {
    if !tail.is_empty() {
        return Err(Reject::InvalidData);
    }
    Ok(())
}
