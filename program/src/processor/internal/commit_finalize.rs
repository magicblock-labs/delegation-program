use delegation_program_interface as dpi;
use dpi::{
    error::DlpError, pda::DELEGATION_STATE_SEED, DelegationCluster,
    DelegationClusterView, DelegationState, DelegationStateView,
    UndelegationRequester,
};
use pinocchio::{
    address::{address_eq, PDA_MARKER},
    error::ProgramError,
    sysvars::{rent::Rent, Sysvar},
    AccountView, ProgramResult,
};
use pinocchio_system::instructions as system;
use wheels::{
    layout::{LayoutStorageMut, LayoutStorageMutUnchecked, LayoutWriteGuard},
    require, require_eq, require_eq_keys, require_ge, require_signer,
};

use crate::{
    apply_diff_in_place, legacy::processor::fast::utils::LamportsOperation,
};

pub(crate) enum CommitStateUpdate<'a> {
    FullData(&'a [u8]),
    Diff(dpi::diff::DiffSet<'a>),
}

impl CommitStateUpdate<'_> {
    fn data_len(&self) -> usize {
        match self {
            Self::FullData(data) => data.len(),
            Self::Diff(diff) => diff.changed_len(),
        }
    }
}

pub(crate) struct CommitFinalizeInput<'a> {
    pub(crate) commit_seq: u32,
    pub(crate) lamports: u64,
    pub(crate) owner: &'a dpi::compat::Pubkey,
    pub(crate) allow_undelegation: bool,
    pub(crate) state_update: CommitStateUpdate<'a>,
}

#[inline(always)]
pub(crate) fn apply_commit_finalize(
    current_validator: &AccountView,
    delegated_account: &AccountView,
    delegation_state: &AccountView,
    delegation_cluster: &AccountView,
    input: CommitFinalizeInput<'_>,
) -> ProgramResult {
    require_signer!(current_validator);
    let state_data = LayoutStorageMut::borrow_data_mut(delegation_state)?;
    apply_commit_finalize_with_state_data(
        current_validator,
        delegated_account,
        delegation_state,
        delegation_cluster,
        state_data,
        input,
    )
}

/// Applies CommitFinalize without runtime borrow tracking for DelegationState.
///
/// # Safety
///
/// No other reference to the state account's data may overlap this call.
#[inline(always)]
pub(crate) unsafe fn apply_commit_finalize_with_unchecked_state(
    current_validator: &AccountView,
    delegated_account: &AccountView,
    delegation_state: &AccountView,
    delegation_cluster: &AccountView,
    input: CommitFinalizeInput<'_>,
) -> ProgramResult {
    require_signer!(current_validator);
    // SAFETY: this function forwards its documented requirements.
    let state_data = unsafe {
        LayoutStorageMutUnchecked::borrow_data_mut_unchecked(delegation_state)
    };
    apply_commit_finalize_with_state_data(
        current_validator,
        delegated_account,
        delegation_state,
        delegation_cluster,
        state_data,
        input,
    )
}

///
/// CHECKPOINT: The following checks are deliberately omitted:
///
/// - validator writability: the runtime rejects any required lamport mutation;
///
/// - delegated-account writability: the runtime rejects any required mutation;
///
/// - delegated-account ownership: the runtime rejects any data mutation,
///   resize, or lamport debit that requires DLP ownership;
///
/// - state ownership and writability: `last_commit_seq` always changes, so the
///   runtime enforces both and rolls the instruction back atomically.
///
/// - state discriminator: the fixed `DELEGATION_STATE_SEED` in the authenticated
///   PDA derivation proves that this account belongs to the delegation-state
///   namespace;
///
/// - serialized delegated-account binding: the authenticated state PDA is
///   derived from the passed delegated-account address, so the address already
///   proves this binding.
///
/// The canonical state address is still validated below. Any check not listed
/// here must not be assumed safe to omit.
///
#[inline(always)]
fn apply_commit_finalize_with_state_data<StateData>(
    current_validator: &AccountView,
    delegated_account: &AccountView,
    delegation_state: &AccountView,
    delegation_cluster: &AccountView,
    state_data: StateData,
    input: CommitFinalizeInput<'_>,
) -> ProgramResult
where
    StateData: LayoutWriteGuard,
{
    // return: 201 CU

    //if delegation_state.data_len() < 100000 {
    //    return Ok(());
    //}

    require_ge!(
        state_data.len(),
        DelegationState::MIN_DATA_LEN,
        ProgramError::InvalidAccountData
    );
    let state_bump = [state_data[DelegationState::OFFSETS[1]]];

    // This is the cross-cluster security boundary. Without it, one cluster's
    // validator could pass a DLP-owned account containing forged DelegationState
    // bytes and use it to claim an account delegated to another cluster.
    {
        let expected_state_address = solana_sha256_hasher::hashv(&[
            DELEGATION_STATE_SEED,
            delegated_account.address().as_ref(),
            &state_bump,
            crate::fast::ID.as_ref(),
            PDA_MARKER,
        ])
        .to_bytes();
        require!(
            address_eq(
                delegation_state.address(),
                &expected_state_address.into()
            ),
            ProgramError::InvalidSeeds
        );
    }

    // SAFETY: The checked guard contains the complete fixed prefix, and the
    // canonical PDA was authenticated above. Delegate initializes the complete
    // layout, and later instructions preserve it.
    let mut state = unsafe {
        DelegationState::decode_mut_from_guard_unchecked::<AccountView, _>(
            state_data,
        )
    };

    let (previous_lamports, next_undelegation_requester) = {
        let state = state.as_view();
        validate_commit_state(delegation_cluster, &state, input.commit_seq)?;
        require_eq_keys!(
            state.original_owner(),
            input.owner,
            ProgramError::InvalidAccountData
        );
        let next_undelegation_requester = match state.undelegation_requester() {
            value if value == UndelegationRequester::None.value() => {
                if input.allow_undelegation {
                    UndelegationRequester::Validator.value()
                } else {
                    value
                }
            }
            value if value == UndelegationRequester::Validator.value() => {
                return Err(DlpError::AlreadyUndelegated.into());
            }
            value if value == UndelegationRequester::OwnerProgram.value() => {
                require!(
                    input.allow_undelegation,
                    DlpError::OwnerRequestedUndelegation
                );
                value
            }
            _ => return Err(ProgramError::InvalidAccountData),
        };
        (state.lamports(), next_undelegation_requester)
    };

    let cluster_data = delegation_cluster.try_borrow()?;
    // SAFETY: The authenticated DelegationState binds this exact cluster,
    // which Delegate fully validates. Clusters are not closeable, and cluster
    // updates preserve this layout.
    let cluster =
        unsafe { DelegationCluster::decode_unchecked(cluster_data.as_ref()) };
    validate_direct_cluster_policy(current_validator, &cluster)?;
    drop(cluster_data);

    require_ge!(
        delegated_account.lamports(),
        previous_lamports,
        DlpError::InvalidDelegatedState
    );

    let previous_data_len = delegated_account.data_len();
    let next_data_len = input.state_update.data_len();
    if next_data_len != previous_data_len {
        delegated_account.resize(next_data_len)?;
    }
    //if input.lamports != previous_lamports {
    settle_lamports(
        current_validator,
        delegated_account,
        previous_lamports,
        input.lamports,
    )?;
    //}
    // Delegate establishes rent exemption. Recheck only when this instruction
    // can weaken it by increasing required rent or reducing the balance.
    if next_data_len > previous_data_len || input.lamports < previous_lamports {
        require_ge!(
            delegated_account.lamports(),
            Rent::get()?.try_minimum_balance(next_data_len)?,
            DlpError::InsufficientRent
        );
    }

    let mut account_data = delegated_account.try_borrow_mut()?;
    match input.state_update {
        CommitStateUpdate::FullData(data) => {
            account_data.as_mut().copy_from_slice(data);
        }
        CommitStateUpdate::Diff(diff) => {
            apply_diff_in_place(account_data.as_mut(), &diff)?;
        }
    }
    drop(account_data);

    state.lamports_mut().set(input.lamports);
    state.last_commit_seq_mut().set(input.commit_seq);
    *state.undelegation_requester_mut() = next_undelegation_requester;

    Ok(())
}

/// Validates the live policy read from a cluster already authenticated through
/// its address stored in `DelegationState`.
#[inline(always)]
pub(crate) fn validate_direct_cluster_policy(
    current_validator: &AccountView,
    cluster: &DelegationClusterView<'_>,
) -> ProgramResult {
    // CHECKPOINT: DelegationState binds the exact cluster account after full
    // validation during delegation. Revisit this trust if clusters ever become
    // closeable or reassignable.
    require!(!cluster.paused(), ProgramError::InvalidAccountData);
    require_eq!(
        cluster.challenge_config().is_none(),
        true,
        ProgramError::InvalidInstructionData
    );
    require_eq_keys!(
        cluster.current_validator(),
        current_validator.address(),
        DlpError::InvalidAuthority
    );

    Ok(())
}

/// Validates mutable commit state after the caller authenticates the canonical
/// state PDA. That authentication already proves the state namespace and its
/// delegated-account binding.
#[inline(always)]
pub(crate) fn validate_commit_state(
    delegation_cluster: &AccountView,
    state: &DelegationStateView<'_>,
    commit_seq: u32,
) -> ProgramResult {
    require_eq_keys!(
        state.delegation_cluster(),
        delegation_cluster.address(),
        ProgramError::InvalidAccountData
    );
    require_eq!(
        commit_seq,
        state
            .last_commit_seq()
            .checked_add(1)
            .ok_or(DlpError::Overflow)?,
        DlpError::NonceOutOfOrder
    );

    Ok(())
}

#[inline(always)]
fn settle_lamports(
    current_validator: &AccountView,
    delegated_account: &AccountView,
    previous_lamports: u64,
    commit_lamports: u64,
) -> ProgramResult {
    match commit_lamports.cmp(&previous_lamports) {
        core::cmp::Ordering::Greater => system::Transfer {
            from: current_validator,
            to: delegated_account,
            lamports: commit_lamports
                .checked_sub(previous_lamports)
                .ok_or(DlpError::Overflow)?,
        }
        .invoke(),
        core::cmp::Ordering::Less => {
            let delta = previous_lamports
                .checked_sub(commit_lamports)
                .ok_or(DlpError::Overflow)?;
            delegated_account.lamports_decrement_by(delta)?;
            current_validator.lamports_increment_by(delta)
        }
        core::cmp::Ordering::Equal => Ok(()),
    }
}
