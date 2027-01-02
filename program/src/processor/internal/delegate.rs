use delegation_program_interface as dpi;
use dpi::{
    pda::{DELEGATION_CLUSTER_SEED, DELEGATION_STATE_SEED},
    DelegationCluster, DelegationState, DELEGATION_FEE_LAMPORTS,
};
use pinocchio::{
    address::{address_eq, Address, PDA_MARKER},
    cpi::{Seed, Signer},
    error::ProgramError,
    sysvars::{clock::Clock, rent::Rent, Sysvar},
    AccountView, ProgramResult,
};
use wheels::{
    layout::Decodable, require, require_eq, require_eq_keys, require_owned_by,
};

use super::policy::{copy_payload, delegate as policy};
use crate::{
    legacy::processor::{
        fast::utils::{
            pda::create_pda_with_rent_exempt_lamports, LamportsOperation,
        },
        utils::curve::is_on_curve_fast,
    },
    processor::internal::validate_surplus_vault,
    requires::StandardCtx,
};

pub(crate) struct DelegateAccounts<'a> {
    pub(crate) payer: &'a AccountView,
    pub(crate) original_owner: &'a AccountView,
    pub(crate) delegation_cluster: &'a AccountView,
    pub(crate) protocol_fee_vault: &'a AccountView,
    pub(crate) surplus_vault: &'a AccountView,
}

#[inline(always)]
pub(crate) fn process_delegate(
    accounts: DelegateAccounts<'_>,
    account_pairs: &[AccountView],
    mut remaining_payload: &[u8],
) -> ProgramResult {
    let DelegateAccounts {
        payer,
        original_owner,
        delegation_cluster,
        protocol_fee_vault,
        surplus_vault,
    } = accounts;

    policy::batch(payer.is_signer(), account_pairs.len())?;

    let delegation_cluster_data = delegation_cluster.try_borrow()?;
    let delegation_cluster_state =
        DelegationCluster::decode(delegation_cluster_data.as_ref())?;
    let delegation_cluster_bump = [delegation_cluster_state.bump()];
    require_pda_hash(
        delegation_cluster,
        &[
            DELEGATION_CLUSTER_SEED,
            delegation_cluster_state.cluster_id().as_ref(),
            &delegation_cluster_bump,
            crate::ID.as_ref(),
            PDA_MARKER,
        ],
        false,
    )?;
    require_owned_by!(delegation_cluster, &crate::ID);
    require_eq!(
        &delegation_cluster_state.discriminator(),
        &DelegationCluster::DISCRIMINATOR,
        ProgramError::InvalidAccountData
    );
    policy::cluster(
        delegation_cluster_state.paused(),
        address_eq(
            delegation_cluster_state.protocol_fee_vault(),
            protocol_fee_vault.address(),
        ),
        protocol_fee_vault.is_writable(),
    )?;
    validate_surplus_vault(surplus_vault, &delegation_cluster_state, true)?;
    drop(delegation_cluster_data);

    let rent = Rent::get()?;
    let delegation_state_rent =
        rent.try_minimum_balance(DelegationState::DATA_LEN)?;
    let delegation_slot = Clock::get()?.slot;

    // CHECKPOINT: The following checks are deliberately omitted:
    //
    // - delegated-account seeds, bump, curve status, and PDA derivation: signer
    //   privilege already proves that the private-key holder or owner program
    //   authorized the delegation. That authority can also choose the program
    //   to which the account will later be returned;
    //
    // - staged-source address, owner, and writability: the authorized owner can
    //   choose arbitrary account bytes before delegation, so authenticating
    //   where those same bytes were staged grants no extra security. Delegate
    //   requires the selected payload to be consumed completely.
    //
    // The delegated account must still be a signer owned by DLP, and the
    // canonical DelegationState is still derived and validated below. Any check
    // not listed here must not be assumed safe to omit.

    for account_pair in account_pairs.chunks_exact(2) {
        let [delegated_account, delegation_state] = account_pair else {
            return Err(ProgramError::InvalidInstructionData);
        };

        policy::account(
            delegated_account.is_signer(),
            delegated_account.owned_by(&crate::ID),
        )?;

        let delegation_state_bump = dpi::requires::require_uninitialized_pda(
            delegation_state,
            &[DELEGATION_STATE_SEED, delegated_account.address().as_ref()],
            &crate::ID,
            true,
            StandardCtx::new("delegation state"),
        )?;
        let delegation_state_bump_seed = [delegation_state_bump];

        let required_rent =
            rent.try_minimum_balance(delegated_account.data_len())?;
        let funding = policy::funding(
            delegated_account.lamports(),
            delegated_account.is_data_empty(),
            required_rent,
            delegation_state_rent,
            DELEGATION_FEE_LAMPORTS,
        )?;

        create_pda_with_rent_exempt_lamports(
            delegation_state,
            &crate::ID,
            DelegationState::DATA_LEN,
            funding.target,
            &[Signer::from(&[
                Seed::from(DELEGATION_STATE_SEED),
                Seed::from(delegated_account.address().as_ref()),
                Seed::from(&delegation_state_bump_seed),
            ])],
            payer,
        )?;

        // The payer already funds DelegationState creation. Temporarily include
        // the delegation fee and any empty-account rent in that transfer, then
        // distribute them directly from the newly DLP-owned state account. This
        // avoids separate System Program transfer CPIs.
        delegation_state.lamports_decrement_by(funding.outgoing)?;
        protocol_fee_vault.lamports_increment_by(DELEGATION_FEE_LAMPORTS)?;
        if funding.top_up != 0 {
            delegated_account.lamports_increment_by(funding.top_up)?;
        }

        let opening =
            policy::open(delegated_account.lamports(), required_rent)?;
        let mut state = DelegationState::decode_mut(delegation_state)?;
        *state.discriminator_mut() = DelegationState::DISCRIMINATOR;
        *state.bump_mut() = delegation_state_bump;
        *state.delegated_account_mut() = *delegated_account.address();
        *state.delegation_cluster_mut() = *delegation_cluster.address();
        *state.original_owner_mut() = *original_owner.address();
        *state.rent_payer_mut() = *payer.address();
        state.delegation_slot_mut().set(delegation_slot);
        // Record the full balance before moving surplus into the pooled vault;
        // the validator needs it to initialize the account on the ER.
        state.delegated_lamports_mut().set(opening.balance);
        state.rent_reserve_lamports_mut().set(opening.reserve);
        state.last_commit_seq_mut().set(opening.cursor.seq);
        *state.undelegation_requester_mut() = opening.cursor.requester;
        state.finalized_lamports_mut().set(None);
        state.resize_args_mut().set(None)?;

        let (account_data, source_tail) = policy::take_payload(
            remaining_payload,
            delegated_account.data_len(),
        )?;
        if !account_data.is_empty() {
            copy_payload(
                &mut delegated_account.try_borrow_mut()?,
                account_data,
            );
        }
        remaining_payload = source_tail;

        delegated_account.lamports_decrement_by(opening.surplus)?;
        surplus_vault.lamports_increment_by(opening.surplus)?;
    }

    policy::end_of_payload(remaining_payload)?;

    Ok(())
}

/// Validates a PDA from the exact input hashed by `create_program_address`.
///
/// The caller must validate Solana's seed count and length limits before
/// appending the program id and [`PDA_MARKER`]. Rejecting on-curve hashes keeps
/// this equivalent to `create_program_address`; hash comparison alone does not.
#[inline(always)]
fn require_pda_hash(
    account: &AccountView,
    hash_input: &[&[u8]],
    is_writable: bool,
) -> ProgramResult {
    let derived = solana_sha256_hasher::hashv(hash_input).to_bytes();
    // SAFETY: `Address` is transparent over `[u8; 32]`.
    let derived = unsafe { &*derived.as_ptr().cast::<Address>() };

    require!(!is_on_curve_fast(derived), ProgramError::InvalidSeeds);
    require_eq_keys!(
        @no_key_logs;
        account.address(),
        derived,
        ProgramError::InvalidSeeds
    );
    if is_writable {
        require!(account.is_writable(), ProgramError::Immutable);
    }

    Ok(())
}
