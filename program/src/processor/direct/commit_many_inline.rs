use pinocchio::{AccountView, ProgramResult};
use wheels::require_n_accounts_with_optionals;

use crate::processor::internal::apply_commit_many;

/// Applies several inline state updates through one Direct-cluster instruction.
///
/// Accounts:
/// 0: `[signer]`           current validator
/// 1: `[]`                 DelegationCluster PDA
/// 2+: repeated writable delegated-account and DelegationState PDA pairs
pub fn process_commit_many_inline(
    accounts: &[AccountView],
    data: &[u8],
) -> ProgramResult {
    let ([current_validator, delegation_cluster], account_pairs) =
        require_n_accounts_with_optionals!(accounts, 2);

    // SAFETY: instruction data cannot overlap account data.
    unsafe {
        apply_commit_many(
            current_validator,
            delegation_cluster,
            account_pairs,
            data,
        )
    }
}
