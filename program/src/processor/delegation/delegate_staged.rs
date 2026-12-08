use pinocchio::{error::ProgramError, AccountView, ProgramResult};
use wheels::{require, require_n_accounts_with_optionals};

use crate::processor::internal::{process_delegate, DelegateAccounts};

/// Delegate accounts using payload bytes staged in a source account.
///
/// Accounts:
/// 0: `[signer, writable]` delegation-state rent payer
/// 1: `[]`                 original owner program
/// 2: `[]`                 DelegationCluster PDA
/// 3: `[writable]`         cluster protocol fee vault
/// 4: `[writable]`         cluster SurplusVault PDA
/// 5: `[]`                 shared source account
/// 6: `[]`                 system program, required by system CPI
///
/// The following account pair is repeated for each delegated account:
/// - `[signer, writable]` delegated account, signed by its owner program
/// - `[writable]`         DelegationState PDA
#[inline(never)]
pub fn process_delegate_staged(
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
            source,
            _system_program,
        ],
        account_pairs,
    ) = require_n_accounts_with_optionals!(accounts, 7);

    require!(data.is_empty(), ProgramError::InvalidInstructionData);

    // When the delegated accounts have no data, the staged source must be
    // empty, so callers may pass the empty payer itself as the source account.
    // In that case, do not borrow it across state creation, where the payer is
    // passed writable to the System Program CPI.
    let source_data = if source.is_data_empty() {
        None
    } else {
        Some(source.try_borrow()?)
    };

    process_delegate(
        DelegateAccounts {
            payer,
            original_owner,
            delegation_cluster,
            protocol_fee_vault,
            surplus_vault,
        },
        account_pairs,
        source_data.as_ref().map_or(&[][..], |data| data.as_ref()),
    )
}
