# Can the checks reject a valid Delegate or accept an invalid Commit?

This experiment covers the common v2 Delegate logic and single-account Direct
Commit logic used by their inline and staged forms. The rules are inferred
from the current implementation. Reviewing those rules against protocol
intent is still necessary.

## Run it

With Python 3.8+ and Verus installed, run these from the repository root.

```sh
python3 verification/check.py  # verify the contracts
make verify                    # also verify that four incorrect edits fail
```

For a fresh setup, install the toolchain with
`rustup toolchain install 1.100.1 --profile minimal` and unpack the matching
[Verus release](https://github.com/verus-lang/verus/releases/tag/release/0.2026.12.27.fb52791)
for your platform. Keep the distribution together, including Z3 and vstd.
Run `VERUS=/absolute/path/to/verus make verify`. The runner also checks
`PATH` and a single unpacked `target/verus-tools/verus-*/verus`. A Cargo
clean removes that local copy. The workspace needs no Verus dependency.

[check.py](check.py) runs Verus with `--no-cheating`. The self-test changes
temporary copies one at a time. Each must fail a postcondition. A build or
setup failure fails the self-test too.

| Deliberate change | Expected diagnosis |
| --- | --- |
| Reject an account with exactly its rent | A legal Delegate is refused |
| Record rent as the opening balance | The record loses the surplus |
| Ignore a pending resize target | Commit can accept the wrong size |
| Leave a pending resize in the plan | A successful Commit leaves stale metadata |

## Read the specifications first

Start at `admissible` in [delegate.rs](delegate.rs) and [commit.rs](commit.rs).
Both ask whether there **exists** a legal outcome for an authorized,
well-formed request. The two proof harnesses then require
`out.is_ok() == admissible(...)` and a legal result on every success.
One direction catches missing checks. The reverse direction catches
unnecessary rejection, including an implementation that always fails.
The uniqueness proofs show that two legal outcomes must agree.

**Delegate.** Read `settled` for the five balances and opening record.
The payer never receives money and pays only if the state PDA ends at rent.
The fee vault gets the fee, the delegated account retains its rent, and the
surplus vault gets the remainder. The record preserves the full opening
balance. From these rules and conservation, `minimum_debit` derives

```text
grant = account rent if the account is empty and unfunded, otherwise 0
payer debit = max(0, state rent + fee + grant − prior state PDA balance)
```

`necessary_funds` derives the payer and vault bounds from any valid outcome.
`verify_delegate` constructs one using the production decisions and a model
of transfers. Accounting covers one pair. A separate induction checks exact
payload consumption for any sequence of lengths, including zeroes.

**Direct Commit.** Read `committed` and `advances`. A commit appends one
entry, keeps the existing length, and consumes any matching resize. An open
delegation with approval becomes terminal. An existing owner request needs
approval and stays marked as an owner request. Full updates replace every
byte. [main.rs](main.rs) proves by induction that the sequence equals the
number of successful commits in a session starting at Delegate, without gaps
or wraparound. This history excludes all other writers.

## Can a check go?

The two assertions in `verify_delegate` address the
[`checked_sub`](../program/src/legacy/processor/fast/utils/mod.rs) inside
both calls to `lamports_decrement_by`. After funding, the state can cover
the outgoing payment and still retain rent. The delegated account can
cover its surplus as long as its observed balance stays unchanged. Both
debits are safe in the model. Removing either guard would require proving
these assumptions at the actual call site. Other callers of the shared
helper have independent obligations.

`pending_sequence_if_reserved` shows that matching the
reserved sequence follows from the next-sequence rule **if** every pending
resize reserves exactly that next sequence. The proof does not establish
that invariant for every writer. Keep the check. Likewise, `state_write_required`
uses a runtime write rule and says nothing about the safety of earlier reads.
Equivalent acceptance alone cannot flag duplicate guards.

## What runs on chain

The proof crate imports the [production Rust helpers](../program/src/processor/internal/policy/)
directly. Their Verus annotations are disabled in a normal build. The
[Delegate](../program/src/processor/internal/delegate.rs) and
[Commit](../program/src/processor/internal/commit.rs) adapters call these
helpers around account access. The harnesses compose those calls separately.
An adapter that passes the wrong value or skips a call could still pass
verification. The [SBF regression test](../program/tests/test_delegate.rs)
exercises a real delegation, two commits and a rejected third commit.

We assume accurate account facts, distinct balance roles, correct PDA and
layout authentication, rent inputs, and a System Program CPI that funds
only the shortfall. Unsafe borrowing, adapter writes, rollback, diff
application, exact error mapping, and compiled SBF are outside the proof.
There is no proof for CommitMany, fraud proofs, legacy instructions or
Undelegate.

The refactor preserves the intended error codes. Extracted checks no longer
emit their previous `wheels` diagnostics.

## Compute units

Local SBF measurements with platform-tools v1.54 and `unit_test_config` cover
the following fixtures. Other builds and instruction paths can differ.

| Fixture | dlp-v2 (`2f5322b9`) | Initial POC (`c7c94d69`) | Optimized |
| --- | ---: | ---: | ---: |
| Delegate in `test_delegate_creates_cluster_bound_delegation_state` | 4,233 | 4,240 | 4,240 |
| Commit in `test_commit_inline_steady_state_perf` | 348 | 363 | 345 |

Commit checks pause status, direct mode and validator identity in sequence.
The proof still checks their combined effect against `live_authority`.
Reading the pending resize before the account length lets the compiler
reuse the length comparison for the full-data copy. The performance test
enforces the 348 CU baseline on the successful path without a pending resize.
