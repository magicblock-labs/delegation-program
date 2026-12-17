use dpi::{
    error::DlpError, StakeActor, VerifierBond, VerifierRegistry,
    VerifierStatus, VERIFIER_REGISTRY_SEED,
};
use pinocchio::{
    error::ProgramError,
    sysvars::{clock::Clock, Sysvar},
    AccountView, ProgramResult,
};
use wheels::{layout::Decodable, require, require_n_accounts_with_optionals};

use super::request_stake_withdrawal::validate_stake_actor;
use crate::{
    legacy::processor::fast::utils::pda::close_pda,
    requires::require_initialized_pda,
};

/// Accounts: writable actor signer, writable bond, cluster, registry for a verifier.
#[inline(never)]
pub fn process_withdraw_stake(
    accounts: &[AccountView],
    data: &[u8],
) -> ProgramResult {
    let ([actor, bond, cluster], extra) =
        require_n_accounts_with_optionals!(accounts, 3);
    let kind = StakeActor::decode(data)?;
    let payout_delay = validate_stake_actor(kind, actor, bond, cluster)?;
    require!(actor.is_writable(), ProgramError::Immutable);
    let registry = match (kind, extra) {
        (StakeActor::Verifier, [registry]) => registry,
        (StakeActor::Operator, []) => {
            // CHECKPOINT: proposals do not reserve OperatorBond.locked_lamports yet.
            // Keep the bond slashable until every outstanding dispute is accounted for.
            return Err(DlpError::OperatorStakeWithdrawalUnavailable.into());
        }
        _ => return Err(ProgramError::InvalidInstructionData),
    };
    let bytes = bond.try_borrow()?;
    let state = VerifierBond::decode(&bytes)?;
    require!(
        state.discriminator() == VerifierBond::DISCRIMINATOR
            && state.delegation_cluster() == cluster.address()
            && state.verifier_identity() == actor.address()
            && state.status() == VerifierStatus::Exiting.value(),
        ProgramError::InvalidAccountData
    );
    let requested = state
        .withdraw_requested_slot()
        .ok_or(ProgramError::InvalidAccountData)?;
    // CHECKPOINT: use the cluster's payout timelock until stake exits get a dedicated delay.
    let unlock_slot = requested
        .checked_add(payout_delay)
        .ok_or(DlpError::Overflow)?;
    require!(
        Clock::get()?.slot >= unlock_slot,
        ProgramError::InvalidInstructionData
    );
    drop(bytes);

    require_initialized_pda(
        registry,
        &[VERIFIER_REGISTRY_SEED, cluster.address().as_ref()],
        &crate::ID,
        false,
        "verifier registry",
    )?;
    let bytes = registry.try_borrow()?;
    let registry = VerifierRegistry::decode(&bytes)?;
    require!(
        registry.discriminator() == VerifierRegistry::DISCRIMINATOR
            && registry.delegation_cluster() == cluster.address()
            && !registry
                .entries()
                .iter()
                .any(|entry| entry.verifier_identity() == actor.address()),
        ProgramError::InvalidAccountData
    );

    // CHECKPOINT: verifier bonds currently have no per-commitment locks. If added,
    // retain locked stake and defer closure until the last lock is released.
    close_pda(bond, actor)
}
