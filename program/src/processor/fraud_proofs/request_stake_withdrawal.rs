use dpi::{
    error::DlpError, DelegationCluster, OperatorBond, OperatorStatus,
    StakeActor, VerifierBond, VerifierRegistry, VerifierRegistryEntry,
    VerifierStatus, DELEGATION_CLUSTER_SEED, VERIFIER_REGISTRY_SEED,
};
use pinocchio::{
    error::ProgramError,
    sysvars::{clock::Clock, Sysvar},
    AccountView, ProgramResult,
};
use wheels::{
    layout::Decodable, require, require_eq_keys,
    require_n_accounts_with_optionals, require_owned_by, require_signer,
};

use crate::requires::require_initialized_pda;

/// Accounts: actor signer, writable bond, cluster, writable registry for a verifier.
#[inline(never)]
pub fn process_request_stake_withdrawal(
    accounts: &[AccountView],
    data: &[u8],
) -> ProgramResult {
    let ([actor, bond, cluster], extra) =
        require_n_accounts_with_optionals!(accounts, 3);
    let kind = StakeActor::decode(data)?;
    validate_stake_actor(kind, actor, bond, cluster)?;
    let slot = Clock::get()?.slot;
    match (kind, extra) {
        (StakeActor::Operator, []) => {
            let mut state = OperatorBond::decode_mut(bond)?;
            let view = state.as_view();
            require!(
                view.discriminator() == OperatorBond::DISCRIMINATOR
                    && view.delegation_cluster() == cluster.address()
                    && view.status() == OperatorStatus::Active.value(),
                ProgramError::InvalidAccountData
            );
            *state.status_mut() = OperatorStatus::Exiting.value();
            state.withdraw_requested_slot_mut().set(Some(slot));
        }
        (StakeActor::Verifier, [registry]) => {
            let mut state = VerifierBond::decode_mut(bond)?;
            let view = state.as_view();
            require!(
                view.discriminator() == VerifierBond::DISCRIMINATOR
                    && view.delegation_cluster() == cluster.address()
                    && view.verifier_identity() == actor.address()
                    && view.status() == VerifierStatus::Active.value(),
                ProgramError::InvalidAccountData
            );
            remove_exiting_verifier(registry, cluster, actor)?;
            *state.status_mut() = VerifierStatus::Exiting.value();
            state.withdraw_requested_slot_mut().set(Some(slot));
        }
        _ => return Err(ProgramError::InvalidInstructionData),
    }
    Ok(())
}

/// Returns the configured payout delay for this Challenge cluster.
pub(super) fn validate_stake_actor(
    kind: StakeActor,
    actor: &AccountView,
    bond: &AccountView,
    cluster: &AccountView,
) -> Result<u64, ProgramError> {
    require_signer!(actor);
    let bytes = cluster.try_borrow()?;
    let state = DelegationCluster::decode(&bytes)?;
    require_initialized_pda(
        cluster,
        &[DELEGATION_CLUSTER_SEED, state.cluster_id().as_ref()],
        &crate::ID,
        false,
        "delegation cluster",
    )?;
    require!(
        state.discriminator() == DelegationCluster::DISCRIMINATOR,
        ProgramError::InvalidAccountData
    );
    let config = state
        .challenge_config()
        .ok_or(ProgramError::InvalidAccountData)?;
    if kind == StakeActor::Operator {
        // CHECKPOINT: bind the stake depositor explicitly if validator rotation changes exit authority.
        require_eq_keys!(
            actor.address(),
            state.current_validator(),
            DlpError::InvalidAuthority
        );
    }
    require_owned_by!(bond, &crate::ID);
    require!(bond.is_writable(), ProgramError::Immutable);
    require_eq_keys!(
        bond.address(),
        &kind.bond_pda(cluster.address(), actor.address()),
        ProgramError::InvalidSeeds
    );
    Ok(config.payout_timelock_slots())
}

fn remove_exiting_verifier(
    registry: &AccountView,
    cluster: &AccountView,
    actor: &AccountView,
) -> ProgramResult {
    require_initialized_pda(
        registry,
        &[VERIFIER_REGISTRY_SEED, cluster.address().as_ref()],
        &crate::ID,
        true,
        "verifier registry",
    )?;
    let mut registry = VerifierRegistry::decode_mut(registry)?;
    let view = registry.as_view();
    require!(
        view.discriminator() == VerifierRegistry::DISCRIMINATOR
            && view.delegation_cluster() == cluster.address(),
        ProgramError::InvalidAccountData
    );
    let entries = view.entries();
    let Some(index) = entries
        .iter()
        .position(|entry| entry.verifier_identity() == actor.address())
    else {
        return Ok(());
    };
    // CHECKPOINT: until #250 settles registry membership, an exiting verifier removes itself.
    let last = entries
        .get(entries.len() - 1)
        .ok_or(ProgramError::InvalidAccountData)?;
    let replacement = VerifierRegistryEntry {
        verifier_identity: *last.verifier_identity(),
        stake_lamports: last.stake_lamports(),
        weight: last.weight(),
    };
    let mut slots = registry.entries_mut();
    slots.set(index, &replacement)?;
    slots.pop()
}
