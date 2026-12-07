#[allow(unused_imports)]
pub(crate) use dpi::legacy::{
    account_size_class, args, consts, discriminator, pda, pod_view, state,
};
#[allow(unused_imports)]
pub(crate) use dpi::{
    commit_record_seeds_from_delegated_account,
    commit_state_seeds_from_delegated_account,
    delegate_buffer_seeds_from_delegated_account,
    delegation_metadata_seeds_from_delegated_account,
    delegation_record_seeds_from_delegated_account,
    ephemeral_balance_seeds_from_payer, fees_vault_seeds,
    magic_fee_vault_seeds_from_validator, program_config_seeds_from_program_id,
    undelegate_buffer_seeds_from_delegated_account,
    undelegation_request_seeds_from_delegated_account,
    validator_fees_vault_seeds_from_validator,
};
#[allow(unused_imports)]
pub(crate) use dpi::{
    require_initialized_pda, require_initialized_pda_fast, require_pda,
};

pub mod processor;

#[inline(never)]
pub(crate) fn process_instruction(
    discriminator: discriminator::DlpDiscriminator,
    program_id: &pinocchio::Address,
    accounts: &[pinocchio::AccountView],
    data: &[u8],
) -> Option<pinocchio::ProgramResult> {
    use discriminator::DlpDiscriminator;

    match discriminator {
        DlpDiscriminator::Delegate => Some(processor::fast::process_delegate(
            program_id, accounts, data,
        )),
        DlpDiscriminator::DelegateWithAnyValidator => {
            Some(processor::fast::process_delegate_with_any_validator(
                program_id, accounts, data,
            ))
        }
        DlpDiscriminator::DelegateWithActions => {
            Some(processor::fast::process_delegate_with_actions(
                program_id, accounts, data,
            ))
        }
        DlpDiscriminator::CommitState => Some(
            processor::fast::process_commit_state(program_id, accounts, data),
        ),
        DlpDiscriminator::CommitStateFromBuffer => {
            Some(processor::fast::process_commit_state_from_buffer(
                program_id, accounts, data,
            ))
        }
        DlpDiscriminator::CommitDiff => Some(
            processor::fast::process_commit_diff(program_id, accounts, data),
        ),
        DlpDiscriminator::CommitDiffFromBuffer => {
            Some(processor::fast::process_commit_diff_from_buffer(
                program_id, accounts, data,
            ))
        }
        DlpDiscriminator::CommitFinalize => {
            Some(processor::fast::process_commit_finalize(
                program_id, accounts, data,
            ))
        }
        DlpDiscriminator::CommitFinalizeFromBuffer => {
            Some(processor::fast::process_commit_finalize_from_buffer(
                program_id, accounts, data,
            ))
        }
        DlpDiscriminator::Finalize => Some(processor::fast::process_finalize(
            program_id, accounts, data,
        )),
        DlpDiscriminator::Undelegate => Some(
            processor::fast::process_undelegate(program_id, accounts, data),
        ),
        DlpDiscriminator::UndelegateConfinedAccount => {
            Some(processor::fast::process_undelegate_confined_account(
                program_id, accounts, data,
            ))
        }
        DlpDiscriminator::RequestUndelegation => {
            Some(processor::fast::process_request_undelegation(
                program_id, accounts, data,
            ))
        }
        DlpDiscriminator::UndelegateWithRollbackAfterTimeout => Some(
            processor::fast::process_undelegate_with_rollback_after_timeout(
                program_id, accounts, data,
            ),
        ),
        _ => None,
    }
}
