use delegation_program_interface as dpi;
mod buffer;
mod cluster;
mod delegation;
mod direct;
mod fraud_proofs;
pub(crate) mod internal;

pub use buffer::*;
pub use cluster::*;
pub use delegation::*;
pub use direct::*;
use dpi::DlpInstruction;
pub use fraud_proofs::*;
use pinocchio::{AccountView, ProgramResult};

#[inline(never)]
pub fn process_instruction(
    accounts: &[AccountView],
    data: &[u8],
    ix: DlpInstruction,
) -> ProgramResult {
    // pinocchio_log::log!("fast_process_instruction: {}", ix.name());
    match ix {
        DlpInstruction::InitDelegationCluster => {
            process_init_delegation_cluster(accounts, data)
        }
        DlpInstruction::RegisterOperator => {
            process_register_operator(accounts, data)
        }
        DlpInstruction::RegisterVerifier => {
            process_register_verifier(accounts, data)
        }
        DlpInstruction::UpdateVerifierRegistry => {
            process_update_verifier_registry(accounts, data)
        }
        DlpInstruction::UpdateDelegationCluster => {
            process_update_delegation_cluster(accounts, data)
        }
        DlpInstruction::ProposeCommitment => {
            process_propose_commitment(accounts, data)
        }
        DlpInstruction::ApproveCommitment => {
            process_approve_commitment(accounts, data)
        }
        DlpInstruction::WriteStateBuffer => {
            process_write_state_buffer(accounts, data)
        }
        DlpInstruction::FinalizeCommitment => {
            process_finalize_commitment(accounts, data)
        }
        DlpInstruction::RaiseChallenge => {
            process_raise_challenge(accounts, data)
        }
        DlpInstruction::ChallengerReveal => {
            process_challenger_reveal(accounts, data)
        }
        DlpInstruction::ResolveDispute => {
            process_resolve_dispute(accounts, data)
        }
        DlpInstruction::Delegate => process_delegate(accounts, data),
        DlpInstruction::CommitFinalize => {
            process_commit_finalize(accounts, data)
        }
        DlpInstruction::CommitFinalizeFromBuffer => {
            process_commit_finalize_from_buffer(accounts, data)
        }
        DlpInstruction::ResizeDelegatedAccount => {
            process_resize_delegated_account(accounts, data)
        }
        DlpInstruction::Undelegate => process_undelegate(accounts, data),
        DlpInstruction::CloseStateBuffer => {
            process_close_state_buffer(accounts, data)
        }
    }
}
