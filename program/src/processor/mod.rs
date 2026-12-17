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
use dpi::Instruction;
pub use fraud_proofs::*;
use pinocchio::{AccountView, ProgramResult};

#[inline(never)]
pub fn process_instruction(
    accounts: &[AccountView],
    data: &[u8],
    ix: Instruction,
) -> ProgramResult {
    // pinocchio_log::log!("fast_process_instruction: {}", ix.name());
    match ix {
        Instruction::InitDelegationCluster => {
            process_init_delegation_cluster(accounts, data)
        }
        Instruction::RegisterOperator => {
            process_register_operator(accounts, data)
        }
        Instruction::RegisterVerifier => {
            process_register_verifier(accounts, data)
        }
        Instruction::UpdateVerifierRegistry => {
            process_update_verifier_registry(accounts, data)
        }
        Instruction::UpdateDelegationCluster => {
            process_update_delegation_cluster(accounts, data)
        }
        Instruction::ProposeCommitment => {
            process_propose_commitment(accounts, data)
        }
        Instruction::ApproveCommitment => {
            process_approve_commitment(accounts, data)
        }
        Instruction::WriteBuffer => process_write_buffer(accounts, data),
        Instruction::FinalizeCommitment => {
            process_finalize_commitment(accounts, data)
        }
        Instruction::RaiseChallenge => process_raise_challenge(accounts, data),
        Instruction::ChallengerReveal => {
            process_challenger_reveal(accounts, data)
        }
        Instruction::ResolveDispute => process_resolve_dispute(accounts, data),
        Instruction::DelegateInline => process_delegate_inline(accounts, data),
        Instruction::CommitInline => process_commit_inline(accounts, data),
        Instruction::CommitStaged => process_commit_staged(accounts, data),
        Instruction::ResizeDelegatedAccount => {
            process_resize_delegated_account(accounts, data)
        }
        Instruction::Undelegate => process_undelegate(accounts, data),
        Instruction::CloseBuffer => process_close_buffer(accounts, data),
        Instruction::DelegateStaged => process_delegate_staged(accounts, data),
        Instruction::CommitManyInline => {
            process_commit_many_inline(accounts, data)
        }
        Instruction::CommitManyStaged => {
            process_commit_many_staged(accounts, data)
        }
        Instruction::CloseTerminalAccounts => {
            process_close_terminal_accounts(accounts, data)
        }
        Instruction::RequestStakeWithdrawal => {
            process_request_stake_withdrawal(accounts, data)
        }
        Instruction::WithdrawStake => process_withdraw_stake(accounts, data),
        Instruction::MarkChallengerRevealTimeout => {
            process_mark_challenger_reveal_timeout(accounts, data)
        }
        Instruction::ExtendChallengeWindow => {
            process_extend_challenge_window(accounts, data)
        }
    }
}
