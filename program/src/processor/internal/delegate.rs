use delegation_program_interface as dpi;
use dpi::{
    error::DlpError,
    pda::{DELEGATION_CLUSTER_SEED, DELEGATION_STATE_SEED},
    DelegationCluster, DelegationState, FraudProofDelegationState,
    UndelegationRequester, DELEGATION_FEE_LAMPORTS,
};
use pinocchio::{
    address::{Address, PDA_MARKER},
    cpi::{Seed, Signer},
    error::ProgramError,
    sysvars::{clock::Clock, rent::Rent, Sysvar},
    AccountView, ProgramResult,
};
use wheels::{
    layout::Decodable, require, require_eq, require_eq_keys, require_ge,
    require_owned_by, require_signer,
};

use crate::{
    legacy::processor::{
        fast::utils::{
            pda::create_pda_with_rent_exempt_lamports, LamportsOperation,
        },
        utils::curve::is_on_curve_fast,
    },
    processor::internal::{
        delegation_state_header_mut, validate_surplus_vault,
    },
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

    require_signer!(payer);

    require!(
        !account_pairs.is_empty(),
        ProgramError::InvalidInstructionData
    );
    require_eq!(
        account_pairs.len() % 2,
        0,
        ProgramError::InvalidInstructionData
    );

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
    require!(
        !delegation_cluster_state.paused(),
        ProgramError::InvalidAccountData
    );
    require_eq_keys!(
        delegation_cluster_state.protocol_fee_vault(),
        protocol_fee_vault.address(),
        ProgramError::InvalidAccountData
    );
    let state_len = if delegation_cluster_state.challenge_config().is_some() {
        FraudProofDelegationState::DATA_LEN
    } else {
        DelegationState::DATA_LEN
    };
    require!(protocol_fee_vault.is_writable(), ProgramError::Immutable);
    validate_surplus_vault(surplus_vault, &delegation_cluster_state, true)?;
    drop(delegation_cluster_data);

    let rent = Rent::get()?;
    let delegation_state_rent = rent.try_minimum_balance(state_len)?;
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

        require_signer!(delegated_account);
        require_owned_by!(delegated_account, &crate::ID);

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
        let delegated_account_top_up = if delegated_account.lamports() == 0
            && delegated_account.is_data_empty()
        {
            required_rent
        } else {
            0
        };
        let outgoing_lamports = DELEGATION_FEE_LAMPORTS
            .checked_add(delegated_account_top_up)
            .ok_or(DlpError::Overflow)?;
        let state_creation_lamports = delegation_state_rent
            .checked_add(outgoing_lamports)
            .ok_or(DlpError::Overflow)?;

        create_pda_with_rent_exempt_lamports(
            delegation_state,
            &crate::ID,
            state_len,
            state_creation_lamports,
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
        delegation_state.lamports_decrement_by(outgoing_lamports)?;
        protocol_fee_vault.lamports_increment_by(DELEGATION_FEE_LAMPORTS)?;
        if delegated_account_top_up != 0 {
            delegated_account
                .lamports_increment_by(delegated_account_top_up)?;
        }

        let delegated_account_lamports = delegated_account.lamports();
        require_ge!(
            delegated_account_lamports,
            required_rent,
            DlpError::InsufficientRent
        );
        let surplus_lamports = delegated_account_lamports - required_rent;
        let mut state_data = delegation_state.try_borrow_mut()?;
        let mut state = delegation_state_header_mut(&mut state_data)?;
        *state.discriminator_mut() = DelegationState::DISCRIMINATOR;
        *state.bump_mut() = delegation_state_bump;
        *state.delegated_account_mut() = *delegated_account.address();
        *state.delegation_cluster_mut() = *delegation_cluster.address();
        *state.original_owner_mut() = *original_owner.address();
        *state.rent_payer_mut() = *payer.address();
        state.delegation_slot_mut().set(delegation_slot);
        // Record the full balance before moving surplus into the pooled vault;
        // the validator needs it to initialize the account on the ER.
        state
            .delegated_lamports_mut()
            .set(delegated_account_lamports);
        state.rent_reserve_lamports_mut().set(required_rent);
        state.last_commit_seq_mut().set(0);
        *state.undelegation_requester_mut() =
            UndelegationRequester::None.value();
        state.resize_args_mut().set(None)?;

        drop(state);
        drop(state_data);
        if state_len == FraudProofDelegationState::DATA_LEN {
            FraudProofDelegationState::decode_mut(delegation_state)?
                .finalized_lamports_mut()
                .set(delegated_account_lamports);
        }

        let Some((account_data, source_tail)) =
            remaining_payload.split_at_checked(delegated_account.data_len())
        else {
            return Err(ProgramError::InvalidAccountData);
        };
        if !account_data.is_empty() {
            delegated_account
                .try_borrow_mut()?
                .copy_from_slice(account_data);
        }
        remaining_payload = source_tail;

        delegated_account.lamports_decrement_by(surplus_lamports)?;
        surplus_vault.lamports_increment_by(surplus_lamports)?;
    }

    require!(
        remaining_payload.is_empty(),
        ProgramError::InvalidAccountData
    );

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
