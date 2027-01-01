//! Standalone proof crate. Compile with Verus, outside the Solana workspace.
#![allow(dead_code)]

#[path = "../program/src/processor/internal/policy/mod.rs"]
mod policy;

mod commit;
mod delegate;

use policy::{Cursor, ACTIVE};
use vstd::prelude::*;

verus! {

// One delegation session. Re-delegation creates a new history.
spec fn initial(c: Cursor) -> bool {
    c.seq == 0 && c.requester == ACTIVE
}

spec fn step(a: Cursor, b: Cursor, allow: bool) -> bool {
    commit::may_finalize(a.requester, allow) && commit::advances(a, b, allow)
}

// Only the two instructions under study can contribute to this history.
// Failed transactions leave it unchanged under atomic rollback.
spec fn history(records: Seq<Cursor>) -> bool
    decreases records.len(),
{
    if records.len() == 0 {
        false
    } else if records.len() == 1 {
        initial(records[0])
    } else {
        let prefix = records.drop_last();
        history(prefix) && (step(prefix.last(), records.last(), true)
            || step(prefix.last(), records.last(), false))
    }
}

// Delegate creates entry zero. After any number of successful direct
// commits the stored sequence is exactly the number of such commits.
proof fn no_gaps_or_wrap(records: Seq<Cursor>)
    requires history(records),
    ensures
        records.len() > 0,
        records.last().seq as int + 1 == records.len(),
        records.len() <= u32::MAX as int + 1,
    decreases records.len(),
{
    if records.len() > 1 {
        no_gaps_or_wrap(records.drop_last());
    }
}

} // verus!
