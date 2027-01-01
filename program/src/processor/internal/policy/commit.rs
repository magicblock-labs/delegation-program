#[cfg(verus_keep_ghost)]
use {crate::commit as spec, vstd::prelude::*};

use super::{Cursor, Reject, ACTIVE, OWNER, VALIDATOR};

// Check the fixed layout before reading the bump at its known offset.
#[cfg_attr(verus_keep_ghost, verus_spec(result =>
    ensures result.is_ok() == (signed && len == expected)
))]
#[inline(always)]
pub(crate) fn header(
    signed: bool,
    len: usize,
    expected: usize,
) -> Result<(), Reject> {
    if !signed {
        return Err(Reject::MissingSignature);
    }
    if len != expected {
        return Err(Reject::InvalidData);
    }
    Ok(())
}

/// The binding must be checked before the caller can read the live cluster.
#[cfg_attr(verus_keep_ghost, verus_spec(result =>
    ensures result.is_ok() == spec::next(bound, last, submitted)
))]
#[inline(always)]
pub(crate) fn sequence(
    bound: bool,
    last: u32,
    submitted: u32,
) -> Result<(), Reject> {
    if !bound {
        return Err(Reject::InvalidData);
    }
    if submitted != last.checked_add(1).ok_or(Reject::Overflow)? {
        return Err(Reject::OutOfOrder);
    }
    Ok(())
}

#[cfg_attr(verus_keep_ghost, verus_spec(result =>
    ensures spec::advance_contract(bound, old_cursor, submitted, allow, result)
))]
#[inline(always)]
pub(crate) fn advance(
    bound: bool,
    old_cursor: Cursor,
    submitted: u32,
    allow: bool,
) -> Result<Cursor, Reject> {
    sequence(bound, old_cursor.seq, submitted)?;
    let requester = if old_cursor.requester == ACTIVE {
        if allow {
            VALIDATOR
        } else {
            ACTIVE
        }
    } else {
        existing_request(old_cursor.requester, allow)?
    };
    Ok(Cursor {
        seq: submitted,
        requester,
    })
}

#[cfg_attr(verus_keep_ghost, verus_spec(result =>
    requires requester != ACTIVE,
    ensures result.is_ok() == spec::may_finalize(requester, allow),
            result.is_ok() ==> result->Ok_0 == requester
))]
#[cold]
#[inline(never)]
fn existing_request(requester: u8, allow: bool) -> Result<u8, Reject> {
    if requester == VALIDATOR {
        return Err(Reject::AlreadyUndelegated);
    }
    if requester != OWNER {
        return Err(Reject::InvalidData);
    }
    if !allow {
        return Err(Reject::OwnerRequested);
    }
    Ok(requester)
}

#[cfg_attr(verus_keep_ghost, verus_spec(result =>
    ensures result.is_ok() == !paused
))]
#[inline(always)]
pub(crate) fn require_unpaused(paused: bool) -> Result<(), Reject> {
    if paused {
        return Err(Reject::InvalidData);
    }
    Ok(())
}

#[cfg_attr(verus_keep_ghost, verus_spec(result =>
    ensures result.is_ok() == !challenge
))]
#[inline(always)]
pub(crate) fn require_direct_mode(challenge: bool) -> Result<(), Reject> {
    if challenge {
        return Err(Reject::InvalidInstruction);
    }
    Ok(())
}

#[cfg_attr(verus_keep_ghost, verus_spec(result =>
    ensures result.is_ok() == current
))]
#[inline(always)]
pub(crate) fn require_current_validator(current: bool) -> Result<(), Reject> {
    if !current {
        return Err(Reject::InvalidAuthority);
    }
    Ok(())
}

/// A successful commit consumes a pending resize, if any.
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub(crate) struct Commit {
    pub cursor: Cursor,
    pub clear_resize: bool,
}

#[cfg_attr(verus_keep_ghost, verus_spec(result =>
    ensures spec::finish_contract(cursor, balance, rent, len, new_len, pending, result)
))]
#[inline(always)]
pub(crate) fn finish(
    cursor: Cursor,
    balance: u64,
    rent: u64,
    len: usize,
    new_len: usize,
    pending: Option<(u32, usize)>,
) -> Result<Commit, Reject> {
    if balance < rent {
        return Err(Reject::InvalidState);
    }
    if let Some((seq, target)) = pending {
        if cursor.seq != seq {
            return Err(Reject::OutOfOrder);
        }
        if new_len != target {
            return Err(Reject::InvalidState);
        }
    }
    if new_len != len {
        return Err(Reject::InsufficientRent);
    }
    Ok(Commit {
        cursor,
        clear_resize: pending.is_some(),
    })
}
