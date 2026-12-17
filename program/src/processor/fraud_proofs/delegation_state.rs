use dpi::{
    error::DlpError, DelegationState, UndelegationRequester,
    DELEGATION_STATE_SEED,
};
use pinocchio::{error::ProgramError, AccountView, Address};
use wheels::{require, require_eq_keys};

use crate::{
    processor::internal::validate_commit_state,
    requires::require_initialized_pda,
};

/// Returns the rent reserve and opening balance of the validated delegation.
pub(super) fn validate_fraud_proof_delegation(
    delegation_state: &AccountView,
    delegated_account: &AccountView,
    delegation_cluster: &AccountView,
    owner: &Address,
    commit_seq: u32,
    writable: bool,
) -> Result<(u64, u64), ProgramError> {
    require_initialized_pda(
        delegation_state,
        &[DELEGATION_STATE_SEED, delegated_account.address().as_ref()],
        &crate::ID,
        writable,
        "delegation state",
    )?;
    let bytes = delegation_state.try_borrow()?;
    let state = DelegationState::decode(&bytes)?;
    require!(
        state.discriminator() == DelegationState::DISCRIMINATOR,
        ProgramError::InvalidAccountData
    );
    require_eq_keys!(
        state.delegated_account(),
        delegated_account.address(),
        DlpError::InvalidDelegatedAccount
    );
    validate_commit_state(delegation_cluster, &state, commit_seq)?;
    require_eq_keys!(
        state.original_owner(),
        owner,
        ProgramError::InvalidAccountData
    );
    match state.undelegation_requester() {
        n if n == UndelegationRequester::None.value() => {
            Ok((state.rent_reserve_lamports(), state.delegated_lamports()))
        }
        n if n == UndelegationRequester::Validator.value() => {
            Err(DlpError::AlreadyUndelegated.into())
        }
        n if n == UndelegationRequester::OwnerProgram.value() => {
            Err(DlpError::OwnerRequestedUndelegation.into())
        }
        _ => Err(ProgramError::InvalidAccountData),
    }
}
