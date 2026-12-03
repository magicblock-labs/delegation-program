use delegation_program_interface as dpi;
use dpi::{CommitFinalizeArgs, CommitPayloadKind};
use pinocchio::{error::ProgramError, AccountView, ProgramResult};
use wheels::{layout::Decodable, require_n_accounts};

use crate::processor::internal::{
    apply_commit_finalize, CommitFinalizeInput, DiffUpdate, FullDataUpdate,
};

/// Commit and immediately apply one state update for a Direct cluster.
///
/// The delegated account must already have the committed data length. Keeping
/// resizing and rent movement in `PrepareCommitFinalize` allows this path to
/// leave every cluster-wide account read-only, so different delegated accounts
/// in the same cluster can finalize in parallel.
///
/// Accounts:
/// 0: `[signer]`           current validator
/// 1: `[writable]`         delegated account
/// 2: `[writable]`         DelegationState PDA
/// 3: `[]`                 DelegationCluster PDA
#[inline(always)]
pub fn process_commit_finalize(
    accounts: &[AccountView],
    data: &[u8],
) -> ProgramResult {
    let [
        current_validator, // force multi-line
        delegated_account,
        delegation_state,
        delegation_cluster,
    ] = require_n_accounts!(accounts, 4);

    // return: 89

    let args = CommitFinalizeArgs::decode(data)?;

    // return: 126

    // SAFETY: This instruction holds no account-data references. The shared
    // implementation authenticates the canonical state PDA before borrowing
    // any other account data, and the state account is not passed to CPI.
    match args.payload_kind() {
        value if value == CommitPayloadKind::FullData.value() => {
            let state_update = FullDataUpdate(args.payload());

            // return: 162 CU

            let input = CommitFinalizeInput {
                commit_seq: args.commit_seq(),
                delegated_lamports: args.delegated_lamports(),
                allow_undelegation: args.allow_undelegation(),
                state_update,
            };

            // return: 201 CU

            unsafe {
                apply_commit_finalize(
                    current_validator,
                    delegated_account,
                    delegation_state,
                    delegation_cluster,
                    input,
                )
            }
        }
        value if value == CommitPayloadKind::Diff.value() => {
            let state_update =
                DiffUpdate(dpi::diff::DiffSet::try_new(args.payload())?);

            // return: 162 CU

            let input = CommitFinalizeInput {
                commit_seq: args.commit_seq(),
                delegated_lamports: args.delegated_lamports(),
                allow_undelegation: args.allow_undelegation(),
                state_update,
            };

            // return: 201 CU

            unsafe {
                apply_commit_finalize(
                    current_validator,
                    delegated_account,
                    delegation_state,
                    delegation_cluster,
                    input,
                )
            }
        }
        _ => Err(ProgramError::InvalidInstructionData),
    }
}
