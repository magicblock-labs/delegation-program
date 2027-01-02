//! Direct Commit specification. A commit appends one entry to a logical
//! history. The history length is a mathematical integer, so it cannot wrap.
use vstd::prelude::*;

use crate::policy::{
    commit::*, copy_payload, Cursor, Reject, ACTIVE, OWNER, VALIDATOR,
};

verus! {

pub(crate) open spec fn next(bound: bool, last: u32, submitted: u32) -> bool {
    bound && (submitted as int == last as int + 1)
}

// Owner requests are sticky. An approving commit does not turn an owner
// request into validator authorization. Other bytes are outside the protocol.
pub(crate) open spec fn may_finalize(requester: u8, allow: bool) -> bool {
    requester == ACTIVE || (requester == OWNER && allow)
}

pub(crate) open spec fn advances(before: Cursor, after: Cursor, allow: bool) -> bool {
    &&& after.seq as int == before.seq as int + 1
    &&& (after.requester == OWNER) == (before.requester == OWNER)
    &&& (after.requester == VALIDATOR) == (before.requester == ACTIVE && allow)
    &&& (after.requester == ACTIVE) == !allow
}

pub(crate) open spec fn advance_contract(
    bound: bool, before: Cursor, submitted: u32, allow: bool, result: Result<Cursor, Reject>,
) -> bool {
    &&& result.is_ok() == (next(bound, before.seq, submitted)
        && may_finalize(before.requester, allow))
    &&& match result {
        Ok(after) => advances(before, after, allow),
        Err(_) => true,
    }
}

spec fn live_authority(paused: bool, challenge: bool, current: bool) -> bool {
    current && !paused && !challenge
}

// Finalization neither resizes nor moves rent. A prepared resize constrains
// the actual account length, even when the payload matches a partial step.
pub(crate) open spec fn ready(
    seq: u32, balance: u64, rent: u64, len: usize, new_len: usize,
    pending: Option<(u32, usize)>,
) -> bool {
    &&& balance >= rent
    &&& len == new_len
    &&& pending.is_none() || pending == Some((seq, len))
}

pub(crate) open spec fn finish_contract(
    cursor: Cursor, balance: u64, rent: u64, len: usize, new_len: usize,
    pending: Option<(u32, usize)>, result: Result<Commit, Reject>,
) -> bool {
    &&& result.is_ok() == ready(cursor.seq, balance, rent, len, new_len, pending)
    &&& match result {
        Ok(plan) => plan.cursor == cursor && plan.clear_resize == pending.is_some(),
        Err(_) => true,
    }
}

// All fields are symbolic, including bad signatures, stale data, and arbitrary
// requester bytes. PDA authentication and safe decoding remain adapter duties.
struct Request {
    signed: bool,
    state_len: usize,
    layout_len: usize,
    bound: bool,
    before: Cursor,
    submitted: u32,
    allow: bool,
    paused: bool,
    challenge: bool,
    current: bool,
    balance: u64,
    rent: u64,
    len: usize,
    new_len: usize,
    pending: Option<(u32, usize)>,
}

// One entry is appended, using exactly the submitted sequence. Any pending
// reservation must describe this entry and the size already on the account.
spec fn committed(r: Request, plan: Commit) -> bool {
    &&& crate::step(r.before, plan.cursor, r.allow)
    &&& plan.cursor.seq == r.submitted
    &&& r.new_len == r.len
    &&& plan.clear_resize == r.pending.is_some()
    &&& plan.clear_resize ==> r.pending == Some((plan.cursor.seq, r.len))
}

spec fn admissible(r: Request) -> bool {
    &&& r.signed && r.bound
    &&& live_authority(r.paused, r.challenge, r.current)
    &&& r.state_len == r.layout_len
    &&& r.balance >= r.rent
    &&& exists |plan: Commit| committed(r, plan)
}

proof fn unique_commit(r: Request, a: Commit, b: Commit)
    requires committed(r, a), committed(r, b),
    ensures a == b,
{}

// Compose the production decisions on either side of account authentication.
// No signedness, current authority or well-formed requester is assumed here.
fn verify_commit(r: Request) -> (out: Result<Commit, Reject>)
    ensures
        out.is_ok() == admissible(r),
        out.is_ok() ==> committed(r, out->Ok_0),
{
    proof {
        if admissible(r) {
            let witness = choose |plan: Commit| committed(r, plan);
            assert(witness.cursor.seq as int == r.before.seq as int + 1);
        }
    }
    header(r.signed, r.state_len, r.layout_len)?;
    let cursor = advance(r.bound, r.before, r.submitted, r.allow)?;
    require_unpaused(r.paused)?;
    require_direct_mode(r.challenge)?;
    require_current_validator(r.current)?;
    let plan = finish(cursor, r.balance, r.rent, r.len, r.new_len, r.pending)?;
    assert(committed(r, plan));
    Ok(plan)
}

// Full updates replace every byte on success. No write precedes the last
// policy check. For diffs we prove only the length and metadata decision.
fn verify_full_data(r: Request, dst: &mut [u8], data: &[u8]) -> (out: Result<Commit, Reject>)
    requires old(dst).len() == r.len, data.len() == r.new_len,
    ensures
        out.is_ok() == admissible(r),
        out.is_ok() ==> final(dst)@ == data@,
        out.is_err() ==> final(dst)@ == old(dst)@,
{
    let plan = verify_commit(r)?;
    copy_payload(dst, data);
    Ok(plan)
}

// A successful transition forces an observable state change. Conditional
// on the runtime write rule, the state must be owned and writable. This
// proves nothing about the validity of *reads* before the write.
proof fn state_write_required(
    before: Cursor, after: Cursor, allow: bool, owned: bool, writable: bool,
)
    requires
        advances(before, after, allow),
        before.seq != after.seq ==> owned && writable,
    ensures
        before.seq != after.seq,
        owned && writable,
{}

// The final commit closes this delegation to further commits. In particular
// even a matching next sequence and a second approval cannot reopen it.
proof fn final_is_terminal(before: Cursor, after: Cursor, retry_allows: bool)
    requires before.requester == ACTIVE, advances(before, after, true),
    ensures !may_finalize(after.requester, retry_allows),
{}

// A conditional redundancy result. We do NOT assume this invariant in
// verify_commit. Proving it for every writer would require a larger scope.
proof fn pending_sequence_if_reserved(last: u32, submitted: u32, reserved: u32)
    requires
        next(true, last, submitted),
        reserved as int == last as int + 1,
    ensures submitted == reserved,
{}

} // verus!
