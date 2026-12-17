use delegation_program_interface as dpi;
use dpi::{
    error::DlpError,
    pda::{DELEGATION_CLUSTER_SEED, DELEGATION_STATE_SEED},
    CommitManyEntryHeader, CommitPayloadKind, DelegationCluster,
    DelegationState, DelegationStateView, UndelegationRequester,
};
use pinocchio::{
    address::{address_eq, PDA_MARKER},
    error::ProgramError,
    AccountView, Address, ProgramResult,
};
use wheels::{
    layout::{Decodable, LayoutStorageMutUnchecked, PrefixDecodable},
    require, require_eq, require_eq_keys, require_ge, require_owned_by,
    require_signer,
};

use crate::apply_diff_in_place;

trait CommitManyStateUpdate {
    fn data_len(&self) -> usize;

    fn apply(self, account_data: &mut [u8]) -> ProgramResult;
}

struct FullDataUpdate<'a>(&'a [u8]);

impl CommitManyStateUpdate for FullDataUpdate<'_> {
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

struct DiffUpdate<'a>(dpi::diff::DiffSet<'a>);

impl CommitManyStateUpdate for DiffUpdate<'_> {
    #[inline(always)]
    fn data_len(&self) -> usize {
        self.0.changed_len()
    }

    #[inline(always)]
    fn apply(self, account_data: &mut [u8]) -> ProgramResult {
        apply_diff_in_place(account_data, &self.0)
    }
}

struct CommitManyInput<Update> {
    commit_seq: u32,
    allow_undelegation: bool,
    state_update: Update,
}

/// Applies one encoded record for every delegated-account/state pair.
///
/// This implementation is deliberately independent from the highly optimized
/// singular commit path. Changes made for batching must not complicate or
/// regress that hot path.
///
/// # Safety
///
/// `payload` must not overlap any account mutated through `account_pairs`.
pub(crate) unsafe fn apply_commit_many(
    current_validator: &AccountView,
    delegation_cluster: &AccountView,
    account_pairs: &[AccountView],
    payload: &[u8],
) -> ProgramResult {
    require!(
        !account_pairs.is_empty(),
        ProgramError::NotEnoughAccountKeys
    );
    require_eq!(
        account_pairs.len() % 2,
        0,
        ProgramError::NotEnoughAccountKeys
    );
    require_signer!(current_validator);

    validate_direct_cluster_policy(current_validator, delegation_cluster)?;

    let mut remaining = payload;
    for pair in account_pairs.chunks_exact(2) {
        // SAFETY: this function forwards its non-aliasing requirement.
        remaining =
            unsafe { apply_record(delegation_cluster, pair, remaining)? };
    }

    require!(remaining.is_empty(), ProgramError::InvalidInstructionData);
    Ok(())
}

unsafe fn apply_record<'a>(
    delegation_cluster: &AccountView,
    account_pair: &[AccountView],
    encoded: &'a [u8],
) -> Result<&'a [u8], ProgramError> {
    let [delegated_account, delegation_state] = account_pair else {
        return Err(ProgramError::NotEnoughAccountKeys);
    };
    let (header, remaining) = CommitManyEntryHeader::decode_prefix(encoded)?;
    let payload_len = header.payload_len() as usize;
    require!(
        payload_len <= remaining.len(),
        ProgramError::InvalidInstructionData
    );
    let (payload, remaining) = remaining.split_at(payload_len);

    match header.payload_kind() {
        value if value == CommitPayloadKind::FullData.value() => {
            // SAFETY: this function forwards its non-aliasing requirement.
            unsafe {
                apply_commit_many_entry(
                    delegated_account,
                    delegation_state,
                    delegation_cluster,
                    CommitManyInput {
                        commit_seq: header.commit_seq(),
                        allow_undelegation: header.allow_undelegation(),
                        state_update: FullDataUpdate(payload),
                    },
                )
            }?;
        }
        value if value == CommitPayloadKind::Diff.value() => {
            // SAFETY: this function forwards its non-aliasing requirement.
            unsafe {
                apply_commit_many_entry(
                    delegated_account,
                    delegation_state,
                    delegation_cluster,
                    CommitManyInput {
                        commit_seq: header.commit_seq(),
                        allow_undelegation: header.allow_undelegation(),
                        state_update: DiffUpdate(dpi::diff::DiffSet::try_new(
                            payload,
                        )?),
                    },
                )
            }?;
        }
        _ => return Err(ProgramError::InvalidInstructionData),
    }

    Ok(remaining)
}

/// Applies one entry after the batch-level validator and cluster checks.
///
/// # Safety
///
/// No other reference to the state account's data may overlap this call.
#[inline(always)]
unsafe fn apply_commit_many_entry<Update: CommitManyStateUpdate>(
    delegated_account: &AccountView,
    delegation_state: &AccountView,
    delegation_cluster: &AccountView,
    input: CommitManyInput<Update>,
) -> ProgramResult {
    // SAFETY: this function's caller guarantees exclusive state-data access.
    let state_data = unsafe {
        LayoutStorageMutUnchecked::borrow_data_mut_unchecked(delegation_state)
    };

    // These omissions have the same runtime-enforced safety properties as the
    // singular commit path. Keep this list local so changes to batching do not
    // alter that path's assumptions.
    //
    // - delegated-account writability and ownership: required mutations fail;
    //
    // - state ownership and writability: `last_commit_seq` always changes;
    //
    // - state discriminator and serialized delegated-account binding: the
    //   canonical state PDA proves both.
    require_ge!(
        state_data.len(),
        DelegationState::DATA_LEN,
        ProgramError::InvalidAccountData
    );

    // SAFETY: The length check covers the fixed prefix and its bump field.
    let state_bump =
        unsafe { [*state_data.get_unchecked(DelegationState::OFFSET_BUMP)] };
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

    // SAFETY: The complete fixed prefix and canonical PDA were validated.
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
    // Keep resizing and rent movement outside commit instructions so commits
    // for different delegated accounts remain parallel.
    require_eq!(
        next_data_len,
        delegated_account.data_len(),
        DlpError::InsufficientRent
    );
    // SAFETY: The authenticated state PDA proves these account positions are
    // distinct, and no other delegated-account data reference is alive.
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

#[inline(always)]
fn validate_direct_cluster_policy(
    current_validator: &AccountView,
    delegation_cluster: &AccountView,
) -> ProgramResult {
    require_owned_by!(delegation_cluster, &crate::ID);
    let cluster_data = delegation_cluster.try_borrow()?;
    let cluster = DelegationCluster::decode(cluster_data.as_ref())?;
    require!(
        cluster.discriminator() == DelegationCluster::DISCRIMINATOR,
        ProgramError::InvalidAccountData
    );
    dpi::require_pda!(
        delegation_cluster,
        &[
            DELEGATION_CLUSTER_SEED,
            cluster.cluster_id().as_ref(),
            &[cluster.bump()]
        ],
        &crate::ID,
        false
    );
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

#[inline(always)]
fn validate_commit_state(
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
