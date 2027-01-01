//! Delegate specification. Amounts in the contracts are mathematical integers.
//! Batch admission is separate from the per-pair accounting and byte partition.
use vstd::prelude::*;

use crate::policy::{copy_payload, delegate::*, Reject};

verus! {

pub(crate) open spec fn valid_batch(signed: bool, slots: usize) -> bool {
    let pairs = slots as int / 2;
    signed && pairs > 0 && 2 * pairs == slots
}

pub(crate) open spec fn accepts_deposits(paused: bool, bound: bool, writable: bool) -> bool {
    !paused && bound && writable
}

// The payer covers rent only for a completely empty, unfunded account.
// A funded PDA can contribute to this budget. Its starting balance is NOT
// the balance of the delegated account.
pub(crate) open spec fn subsidy(balance: u64, empty: bool, rent: u64) -> int {
    if empty && balance == 0 { rent as int } else { 0 }
}

pub(crate) open spec fn funding_contract(
    balance: u64, empty: bool, rent: u64, state_rent: u64, fee: u64,
    result: Result<Funding, Reject>,
) -> bool {
    let grant = subsidy(balance, empty, rent);
    let budget = state_rent as int + fee + grant;
    &&& result.is_ok() == (budget <= u64::MAX)
    &&& match result {
        Ok(plan) => {
            &&& plan.top_up == grant
            &&& plan.target as int - plan.outgoing == state_rent
            &&& plan.outgoing as int - plan.top_up == fee
        },
        Err(_) => true,
    }
}

pub(crate) open spec fn opening_contract(
    balance: u64, rent: u64, result: Result<Opening, Reject>,
) -> bool {
    &&& result.is_ok() == (balance >= rent)
    &&& match result {
        Ok(state) => {
            &&& state.balance == balance
            &&& state.reserve == rent
            &&& state.reserve as int + state.surplus == balance
            &&& crate::initial(state.cursor)
        },
        Err(_) => true,
    }
}

// A pair consumes precisely its own prefix. Concatenation must reproduce
// every byte, including when either slice is empty.
pub(crate) open spec fn payload_contract(
    bytes: &[u8], len: usize, result: Result<(&[u8], &[u8]), Reject>,
) -> bool {
    &&& result.is_ok() == (len <= bytes.len())
    &&& match result {
        Ok((prefix, tail)) => {
            &&& prefix.len() == len
            &&& prefix@ + tail@ =~= bytes@
        },
        Err(_) => true,
    }
}

struct Balances {
    payer: u64,
    state: u64,
    account: u64,
    fees: u64,
    vault: u64,
}

spec fn total(b: Balances) -> int {
    b.payer as int + b.state + b.account + b.fees + b.vault
}

struct Request {
    before: Balances,
    payer_signed: bool,
    account_signed: bool,
    account_owned: bool,
    paused: bool,
    bound_fee_vault: bool,
    fee_writable: bool,
    len: usize,
    rent: u64,
    state_rent: u64,
    fee: u64,
}

spec fn budget(r: Request) -> int {
    r.state_rent as int + r.fee + subsidy(r.before.account, r.len == 0, r.rent)
}

struct Effect {
    balances: Balances,
    record: Opening,
}

spec fn settled(r: Request, effect: Effect) -> bool {
    let b = r.before;
    let a = effect.balances;
    let o = effect.record;
    let grant = subsidy(b.account, r.len == 0, r.rent);
    &&& total(a) == total(b)
    &&& a.payer <= b.payer
    &&& a.state >= r.state_rent
    // No payer debit when the prefunded state covers the entire budget.
    &&& a.payer == b.payer || a.state == r.state_rent
    &&& a.fees as int == b.fees as int + r.fee
    &&& a.account == r.rent
    &&& o.balance as int == b.account as int + grant
    &&& o.reserve == a.account
    &&& o.surplus as int == o.balance as int - a.account
    &&& a.vault as int - b.vault == o.surplus
    &&& crate::initial(o.cursor)
}

// Admission asks whether ANY outcome satisfies the balance rules. The
// protocol uses one u64 funding target, even if the PDA is prefunded.
spec fn admissible(r: Request, bytes: &[u8]) -> bool {
    &&& r.payer_signed && r.account_signed && r.account_owned
    &&& accepts_deposits(r.paused, r.bound_fee_vault, r.fee_writable)
    &&& bytes.len() == r.len
    &&& budget(r) <= u64::MAX
    &&& exists |effect: Effect| settled(r, effect)
}

// Derive the exact payer charge from conservation and the *outcome* rules.
// In particular a prefunded PDA cannot cause an overcharge or a refund.
proof fn minimum_debit(r: Request, effect: Effect)
    requires settled(r, effect),
    ensures ({
        let b = r.before;
        b.payer as int - effect.balances.payer
            == if b.state >= budget(r) { 0 } else { budget(r) - b.state }
    }),
{}

// Derive necessary funding and headroom from an arbitrary legal outcome.
// These conditions do not appear in the admission predicate.
proof fn necessary_funds(r: Request, effect: Effect)
    requires settled(r, effect),
    ensures ({
        let b = r.before;
        let opening = b.account as int + subsidy(b.account, r.len == 0, r.rent);
        &&& opening >= r.rent
        &&& b.payer as int + b.state >= budget(r)
        &&& b.fees as int + r.fee <= u64::MAX
        &&& b.vault as int + opening - r.rent <= u64::MAX
    }),
{
    minimum_debit(r, effect);
}

// The rules determine the complete financial result and opening record.
proof fn unique_settlement(r: Request, a: Effect, b: Effect)
    requires settled(r, a), settled(r, b),
    ensures a == b,
{
    minimum_debit(r, a);
    minimum_debit(r, b);
}

// Proof-only composition. The balance operations model System Program
// funding and checked transfers between distinct accounts. The decisions
// themselves are imported directly from the on-chain program.
fn verify_delegate(r: Request, payload: &[u8]) -> (out: Result<Effect, Reject>)
    ensures
        out.is_ok() == admissible(r, payload),
        out.is_ok() ==> settled(r, out->Ok_0),
{
    proof {
        if admissible(r, payload) {
            let witness = choose |effect: Effect| settled(r, effect);
            necessary_funds(r, witness);
        }
    }
    batch(r.payer_signed, 2)?;
    cluster(r.paused, r.bound_fee_vault, r.fee_writable)?;
    account(r.account_signed, r.account_owned)?;
    let b = r.before;
    let f = funding(b.account, r.len == 0, r.rent, r.state_rent, r.fee)?;
    let debit = f.target.saturating_sub(b.state);
    let payer = b.payer.checked_sub(debit).ok_or(Reject::Overflow)?;
    // First lamports_decrement_by in process_delegate. Once the CPI funds
    // the shortfall, its checked_sub must succeed and preserve state rent.
    assert(b.state as int + debit >= f.outgoing as int + r.state_rent);
    let state = (b.state + debit) - f.outgoing;
    let fees = b.fees.checked_add(r.fee).ok_or(Reject::Overflow)?;
    let funded = b.account + f.top_up;
    let record = open(funded, r.rent)?;
    let (_, tail) = take_payload(payload, r.len)?;
    end_of_payload(tail)?;
    let vault = b.vault.checked_add(record.surplus).ok_or(Reject::Overflow)?;
    // Second lamports_decrement_by. The observed balance must remain
    // unchanged between opening the record and transferring its surplus.
    assert(funded >= record.surplus);
    let balances = Balances {
        payer, state, account: funded - record.surplus, fees, vault,
    };
    let effect = Effect { balances, record };
    // This particular result witnesses the existence required for admission.
    assert(settled(r, effect));
    Ok(effect)
}

// Mathematical length avoids overflow when the batch cannot fit in a slice.
spec fn required_bytes(lengths: Seq<usize>) -> nat
    decreases lengths.len(),
{
    if lengths.len() == 0 { 0 }
    else { lengths[0] as nat + required_bytes(lengths.drop_first()) }
}

// Induction over the account lengths. This is a proof harness, not recursion
// in the on-chain processor. The data of each pair is covered by consume_one.
fn verify_batch_payload(bytes: &[u8], lengths: &[usize]) -> (out: Result<(), Reject>)
    ensures out.is_ok() == (bytes.len() == required_bytes(lengths@)),
    decreases lengths.len(),
{
    if lengths.is_empty() {
        return end_of_payload(bytes);
    }
    let (_, rest) = lengths.split_at(1);
    assert(rest@ =~= lengths@.drop_first());
    let (_, tail) = take_payload(bytes, lengths[0])?;
    verify_batch_payload(tail, rest)
}

fn consume_one<'a>(dst: &mut [u8], payload: &'a [u8]) -> (out: Result<&'a [u8], Reject>)
    ensures
        out.is_ok() == (old(dst).len() <= payload.len()),
        out.is_ok() ==> final(dst)@ + (out->Ok_0)@ =~= payload@,
        out.is_err() ==> final(dst)@ == old(dst)@,
{
    let (prefix, tail) = take_payload(payload, dst.len())?;
    copy_payload(dst, prefix);
    Ok(tail)
}

} // verus!
