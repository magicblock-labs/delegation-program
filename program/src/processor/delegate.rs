use delegation_program_interface as dpi;
use dpi::{
    error::DlpError,
    pda::{DELEGATION_CLUSTER_SEED, DELEGATION_STATE_SEED},
    DelegationCluster, DelegationState, UndelegationRequester,
    DELEGATION_FEE_LAMPORTS,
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
    require_n_accounts_with_optionals, require_owned_by, require_signer,
};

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

/// Delegate one or more accounts to one delegation cluster.
///
/// Accounts:
/// 0: `[signer, writable]` delegation-state rent payer
/// 1: `[]`                 original owner program
/// 2: `[]`                 DelegationCluster PDA
/// 3: `[]`                 system program, required by system CPI
/// 4: `[writable]`         cluster protocol fee vault
/// 5: `[writable]`         cluster SurplusVault PDA
///
/// The following account triplet is repeated for each delegated account:
/// - `[signer, writable]` delegated account, signed by its owner program
/// - `[]`                 owner-selected source buffer
/// - `[writable]`         DelegationState PDA
///
/// In the normal owner-program CPI flow, each delegated PDA needs one signer-seed
/// group passed to `invoke_signed`. Solana accepts at most 16 PDA signer-seed
/// groups per CPI, so one such invocation can delegate at most 16 PDA accounts.
/// Transaction signers whose signer privilege is forwarded into the CPI do not
/// consume these groups, so this is not an on-chain Delegate entry limit. Other
/// transaction limits may reduce the practical batch size.
#[inline(never)]
pub fn process_delegate(
    accounts: &[AccountView],
    data: &[u8],
) -> ProgramResult {
    let (
        [payer, original_owner, delegation_cluster, _system_program, protocol_fee_vault, surplus_vault],
        account_triplets,
    ) = require_n_accounts_with_optionals!(accounts, 6);

    require_signer!(payer);

    require!(data.is_empty(), ProgramError::InvalidInstructionData);
    require!(
        !account_triplets.is_empty(),
        ProgramError::InvalidInstructionData
    );
    require_eq!(
        account_triplets.len() % 3,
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
            crate::fast::ID.as_ref(),
            PDA_MARKER,
        ],
        false,
    )?;
    require_owned_by!(delegation_cluster, &crate::fast::ID);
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
    let direct_cluster = delegation_cluster_state.challenge_config().is_none();
    require!(protocol_fee_vault.is_writable(), ProgramError::Immutable);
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
    // - delegate-buffer PDA derivation, bump, owner, and writability: the
    //   authorized owner can choose arbitrary account bytes before delegation,
    //   so authenticating where those same bytes were staged grants no extra
    //   security. Delegate only reads the buffer and retains the exact-length
    //   check required by `copy_from_slice`.
    //
    // The delegated account must still be a signer owned by DLP, and the
    // canonical DelegationState is still derived and validated below. Any check
    // not listed here must not be assumed safe to omit.
    for account_triplet in account_triplets.chunks_exact(3) {
        let [delegated_account, delegate_buffer, delegation_state] =
            account_triplet
        else {
            return Err(ProgramError::InvalidInstructionData);
        };

        require_signer!(delegated_account);
        require_owned_by!(delegated_account, &crate::fast::ID);

        let delegation_state_bump = dpi::requires::require_uninitialized_pda(
            delegation_state,
            &[DELEGATION_STATE_SEED, delegated_account.address().as_ref()],
            &crate::fast::ID,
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
            &crate::fast::ID,
            DelegationState::DATA_LEN,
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
        let surplus_lamports = if direct_cluster {
            delegated_account_lamports
                .checked_sub(required_rent)
                .ok_or(DlpError::Overflow)?
        } else {
            // Fraud-proof finalization still uses its existing settlement
            // model. It will adopt this vault when #249 migrates that path to
            // DelegationState.
            0
        };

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
        state
            .delegated_lamports_mut()
            .set(delegated_account_lamports);
        state.rent_reserve_lamports_mut().set(required_rent);
        state.last_commit_seq_mut().set(0);
        *state.undelegation_requester_mut() =
            UndelegationRequester::None.value();
        state.resize_args_mut().set(None)?;

        require_eq!(
            delegate_buffer.data_len(),
            delegated_account.data_len(),
            ProgramError::InvalidAccountData
        );
        if !delegate_buffer.is_data_empty() {
            delegated_account
                .try_borrow_mut()?
                .copy_from_slice(delegate_buffer.try_borrow()?.as_ref());
        }

        delegated_account.lamports_decrement_by(surplus_lamports)?;
        surplus_vault.lamports_increment_by(surplus_lamports)?;
    }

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
