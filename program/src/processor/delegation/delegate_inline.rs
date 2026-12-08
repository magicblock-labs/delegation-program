use pinocchio::{AccountView, ProgramResult};
use wheels::require_n_accounts_with_optionals;

use crate::processor::internal::{process_delegate, DelegateAccounts};

/// Delegate accounts using payload bytes carried in instruction data.
///
/// Accounts:
/// 0: `[signer, writable]` delegation-state rent payer
/// 1: `[]`                 original owner program
/// 2: `[]`                 DelegationCluster PDA
/// 3: `[writable]`         cluster protocol fee vault
/// 4: `[writable]`         cluster SurplusVault PDA
/// 5: `[]`                 system program, required by system CPI
///
/// The following account pair is repeated for each delegated account:
/// - `[signer, writable]` delegated account, signed by its owner program
/// - `[writable]`         DelegationState PDA
///
/// In the normal owner-program CPI flow, each delegated PDA needs one signer-seed
/// group passed to `invoke_signed`. Solana accepts at most 16 PDA signer-seed
/// groups per CPI, so one such invocation can delegate at most 16 PDA accounts.
/// Transaction signers whose signer privilege is forwarded into the CPI do not
/// consume these groups, so this is not an on-chain Delegate entry limit. Other
/// transaction limits may reduce the practical batch size.
#[inline(never)]
pub fn process_delegate_inline(
    accounts: &[AccountView],
    data: &[u8],
) -> ProgramResult {
    let (
        [
            payer, // force multi-line
            original_owner,
            delegation_cluster,
            protocol_fee_vault,
            surplus_vault,
            _system_program,
        ],
        account_pairs,
    ) = require_n_accounts_with_optionals!(accounts, 6);

    process_delegate(
        DelegateAccounts {
            payer,
            original_owner,
            delegation_cluster,
            protocol_fee_vault,
            surplus_vault,
        },
        account_pairs,
        data,
    )
}
