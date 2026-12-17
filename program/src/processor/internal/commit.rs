use delegation_program_interface as dpi;
use dpi::{
    error::DlpError, pda::DELEGATION_STATE_SEED, DelegationCluster,
    DelegationClusterView, DelegationState, DelegationStateView,
    UndelegationRequester,
};
use pinocchio::{
    address::PDA_MARKER, error::ProgramError, AccountView, Address,
    ProgramResult,
};
use wheels::{
    layout::{Decodable, LayoutStorageMutUnchecked},
    require, require_eq, require_eq_keys, require_ge, require_signer,
};

use crate::{apply_diff_in_place, requires::require_initialized_pda};

pub(crate) trait CommitStateUpdate {
    fn data_len(&self) -> usize;

    fn apply(self, account_data: &mut [u8]) -> ProgramResult;
}

pub(crate) struct FullDataUpdate<'a>(pub(crate) &'a [u8]);

impl CommitStateUpdate for FullDataUpdate<'_> {
    #[inline(always)]
    fn data_len(&self) -> usize {
        self.0.len()
    }

    #[inline(always)]
    fn apply(self, account_data: &mut [u8]) -> ProgramResult {
        account_data.copy_from_slice(self.0);
        Ok(())
    }
}

pub(crate) struct DiffUpdate<'a>(pub(crate) dpi::diff::DiffSet<'a>);

impl CommitStateUpdate for DiffUpdate<'_> {
    #[inline(always)]
    fn data_len(&self) -> usize {
        self.0.changed_len()
    }

    #[inline(always)]
    fn apply(self, account_data: &mut [u8]) -> ProgramResult {
        apply_diff_in_place(account_data, &self.0)
    }
}

pub(crate) struct CommitInput<Update> {
    pub(crate) commit_seq: u32,
    pub(crate) allow_undelegation: bool,
    pub(crate) state_update: Update,
}

/// Applies a commit without runtime borrow tracking for DelegationState.
///
/// # Safety
///
/// No other reference to the state account's data may overlap this call.
#[inline(always)]
pub(crate) unsafe fn apply_commit<Update: CommitStateUpdate>(
    current_validator: &AccountView,
    delegated_account: &AccountView,
    delegation_state: &AccountView,
    delegation_cluster: &AccountView,
    input: CommitInput<Update>,
) -> ProgramResult {
    require_signer!(current_validator);
    // SAFETY: this function's caller guarantees exclusive state-data access.
    let state_data = unsafe {
        LayoutStorageMutUnchecked::borrow_data_mut_unchecked(delegation_state)
    };

    // CHECKPOINT: The following checks are deliberately omitted:
    //
    // - validator writability: the runtime rejects any required lamport mutation;
    //
    // - delegated-account writability: the runtime rejects any required mutation;
    //
    // - delegated-account ownership: the runtime rejects any data mutation,
    //   resize, or lamport debit that requires DLP ownership;
    //
    // - state ownership and writability: `last_commit_seq` always changes, so the
    //   runtime enforces both and rolls the instruction back atomically.
    //
    // - state discriminator: the fixed `DELEGATION_STATE_SEED` in the authenticated
    //   PDA derivation proves that this account belongs to the delegation-state
    //   namespace;
    //
    // - serialized delegated-account binding: the authenticated state PDA is
    //   derived from the passed delegated-account address, so the address already
    //   proves this binding.
    // The canonical state address is still validated below. Any check not listed
    // here must not be assumed safe to omit.
    // return: 201 CU

    //if delegation_state.data_len() < 100000 {
    //    return Ok(());
    //}

    require_eq!(
        state_data.len(),
        DelegationState::DATA_LEN,
        ProgramError::InvalidAccountData
    );

    // Note that the bump must be read directly before creating the unchecked
    // DelegationState view: it authenticates the state PDA, while creating the
    // view requires the complete record to already be trusted as valid. Do not
    // replace this read with `state.bump()`.
    //
    // SAFETY: The length check above covers the complete fixed prefix, which
    // contains the bump offset.
    let state_bump =
        unsafe { [*state_data.get_unchecked(DelegationState::OFFSET_BUMP)] };

    // This is the cross-cluster security boundary. Without it, one cluster's
    // validator could pass a DLP-owned account containing forged DelegationState
    // bytes and use it to claim an account delegated to another cluster.
    {
        let expected_state_address = solana_sha256_hasher::hashv(&[
            DELEGATION_STATE_SEED,
            delegated_account.address().as_ref(),
            &state_bump,
            crate::ID.as_ref(),
            PDA_MARKER,
        ])
        .to_bytes();
        // SAFETY: Address is transparent over [u8; 32].
        let expected_state_address =
            unsafe { &*expected_state_address.as_ptr().cast::<Address>() };

        require_eq_keys!(
            @no_key_logs;
            delegation_state.address(),
            expected_state_address,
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

    let (
        rent_reserve_lamports,
        previous_undelegation_requester,
        next_undelegation_requester,
        resize_args,
    ) = {
        let state = state.as_view();
        validate_commit_state(delegation_cluster, &state, input.commit_seq)?;
        let previous_undelegation_requester = state.undelegation_requester();
        let next_undelegation_requester = if previous_undelegation_requester
            == UndelegationRequester::None.value()
        {
            if input.allow_undelegation {
                UndelegationRequester::Validator.value()
            } else {
                previous_undelegation_requester
            }
        } else {
            resolve_existing_undelegation_requester(
                previous_undelegation_requester,
                input.allow_undelegation,
            )?
        };
        (
            state.rent_reserve_lamports(),
            previous_undelegation_requester,
            next_undelegation_requester,
            state.resize_args().map(|args| {
                (args.commit_seq(), args.target_data_len() as usize)
            }),
        )
    };

    // SAFETY: The authenticated DelegationState binds this exact cluster,
    // which Delegate fully validates. The canonical state and cluster PDA
    // namespaces make this account distinct from the mutably borrowed state.
    // Clusters are not closeable, and cluster updates preserve this layout.
    let cluster = unsafe {
        DelegationCluster::decode_unchecked(
            delegation_cluster.borrow_unchecked(),
        )
    };
    validate_direct_cluster_policy(current_validator, &cluster)?;

    require_ge!(
        delegated_account.lamports(),
        rent_reserve_lamports,
        DlpError::InvalidDelegatedState
    );

    let next_data_len = input.state_update.data_len();
    if let Some((resize_commit_seq, resize_target_data_len)) = resize_args {
        require_eq!(
            input.commit_seq,
            resize_commit_seq,
            DlpError::NonceOutOfOrder
        );
        require_eq!(
            next_data_len,
            resize_target_data_len,
            DlpError::InvalidDelegatedState
        );
    }
    // CHECKPOINT: Parallel finalization across different delegated accounts is
    // a core design goal. Do not move resizing, rent movement, or any other
    // cluster-wide write into the commit instructions.
    // ResizeDelegatedAccount owns those
    // mutations so this hot path needs only account-local writes and a read-only
    // DelegationCluster.
    require_eq!(
        next_data_len,
        delegated_account.data_len(),
        DlpError::InsufficientRent
    );
    // SAFETY: The authenticated state PDA is derived from this delegated
    // account, making the two account positions distinct. No other reference
    // to the delegated account data is alive in this instruction.
    let account_data = unsafe { delegated_account.borrow_unchecked_mut() };
    input.state_update.apply(account_data)?;

    state.last_commit_seq_mut().set(input.commit_seq);
    if resize_args.is_some() {
        state.resize_args_mut().set(None)?;
    }
    if next_undelegation_requester != previous_undelegation_requester {
        *state.undelegation_requester_mut() = next_undelegation_requester;
    }

    Ok(())
}

#[cold]
#[inline(never)]
fn resolve_existing_undelegation_requester(
    requester: u8,
    allow_undelegation: bool,
) -> Result<u8, ProgramError> {
    match requester {
        value if value == UndelegationRequester::Validator.value() => {
            Err(DlpError::AlreadyUndelegated.into())
        }
        value if value == UndelegationRequester::OwnerProgram.value() => {
            require!(allow_undelegation, DlpError::OwnerRequestedUndelegation);
            Ok(value)
        }
        _ => Err(ProgramError::InvalidAccountData),
    }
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
        @no_key_logs;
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
        @no_key_logs;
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

/// Validates the delegation for a Challenge commitment and returns its rent reserve.
pub(crate) fn validate_fraud_proof_delegation(
    delegation_state: &AccountView,
    delegated_account: &AccountView,
    delegation_cluster: &AccountView,
    owner: &Address,
    commit_seq: u32,
    writable: bool,
) -> Result<u64, ProgramError> {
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
            Ok(state.rent_reserve_lamports())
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
