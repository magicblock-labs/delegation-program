use delegation_program_interface as dpi;
use dpi::{CommitFinalizeArgs, CommitPayloadKind};
use pinocchio::{error::ProgramError, AccountView, ProgramResult};
use wheels::{layout::Decodable, require_n_accounts};

use crate::processor::internal::{
    apply_commit_finalize, CommitFinalizeInput, DiffUpdate, FullDataUpdate,
};

/// Commit and immediately apply one state update for a Direct cluster.
///
/// Accounts:
/// 0: `[signer, writable]` current validator and lamport settlement account
/// 1: `[writable]`         delegated account
/// 2: `[writable]`         DelegationState PDA
/// 3: `[]`                 DelegationCluster PDA
/// 4: `[]`                 system program, required by system CPI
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
        _system_program,
    ] = require_n_accounts!(accounts, 5);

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
                lamports: args.lamports(),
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
                lamports: args.lamports(),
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
