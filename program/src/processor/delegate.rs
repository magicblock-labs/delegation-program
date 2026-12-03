use delegation_program_interface as dpi;
use dpi::{
    error::DlpError,
    legacy::pda::DELEGATE_BUFFER_TAG,
    pda::{DELEGATION_CLUSTER_SEED, DELEGATION_STATE_SEED},
    DelegateArgs, DelegationCluster, DelegationState, UndelegationRequester,
    DELEGATION_FEE_LAMPORTS,
};
use pinocchio::{
    address::{address_eq, Address, PDA_MARKER},
    cpi::{Seed, Signer},
    error::ProgramError,
    sysvars::{clock::Clock, rent::Rent, Sysvar},
    AccountView, ProgramResult,
};
use pinocchio_system::instructions as system;
use wheels::{
    layout::Decodable, require, require_eq, require_eq_keys, require_ge,
    require_le, require_n_accounts_with_optionals, require_owned_by,
    require_signer,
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
/// The following account triplet is repeated for each encoded entry:
/// - `[signer, writable]` delegated account, signed by its owner program
/// - `[writable]`         owner-program delegate buffer PDA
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

    let args = DelegateArgs::decode(data)?;
    let entries = args.entries();
    require!(!entries.is_empty(), ProgramError::InvalidInstructionData);
    require_eq!(
        account_triplets.len(),
        entries.len() * 3,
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
    drop(delegation_cluster_data);
    validate_surplus_vault(surplus_vault, delegation_cluster, true)?;

    let delegation_fees = DELEGATION_FEE_LAMPORTS
        .checked_mul(entries.len() as u64)
        .ok_or(DlpError::Overflow)?;

    let rent = Rent::get()?;
    let delegation_state_rent =
        rent.try_minimum_balance(DelegationState::DATA_LEN)?;
    let empty_account_rent = rent.try_minimum_balance(0)?;
    let delegation_slot = Clock::get()?.slot;

    for (entry, account_triplet) in
        entries.iter().zip(account_triplets.chunks_exact(3))
    {
        let [delegated_account, delegate_buffer, delegation_state] =
            account_triplet
        else {
            return Err(ProgramError::InvalidInstructionData);
        };

        require_signer!(delegated_account);
        require_owned_by!(delegated_account, &crate::fast::ID);
        validate_delegated_account(delegated_account, original_owner, &entry)?;

        let delegate_buffer_bump = [entry.delegate_buffer_bump()];
        require_pda_hash(
            delegate_buffer,
            &[
                DELEGATE_BUFFER_TAG,
                delegated_account.address().as_ref(),
                &delegate_buffer_bump,
                original_owner.address().as_ref(),
                PDA_MARKER,
            ],
            true,
        )?;

        let delegation_state_bump = dpi::requires::require_uninitialized_pda(
            delegation_state,
            &[DELEGATION_STATE_SEED, delegated_account.address().as_ref()],
            &crate::fast::ID,
            true,
            StandardCtx::new("delegation state"),
        )?;
        let delegation_state_bump_seed = [delegation_state_bump];

        let delegated_account_lamports = delegated_account.lamports();
        let required_rent =
            rent.try_minimum_balance(delegated_account.data_len())?;
        let rent_reserve_lamports = if delegated_account_lamports == 0
            && delegated_account.is_data_empty()
        {
            0
        } else {
            require_ge!(
                delegated_account_lamports,
                required_rent,
                DlpError::InsufficientRent
            );
            required_rent
        };
        let surplus_lamports = if direct_cluster {
            delegated_account_lamports
                .checked_sub(rent_reserve_lamports)
                .ok_or(DlpError::Overflow)?
        } else {
            // Fraud-proof finalization still uses its existing settlement
            // model. It will adopt this vault when #249 migrates that path to
            // DelegationState.
            0
        };

        create_pda_with_rent_exempt_lamports(
            delegation_state,
            &crate::fast::ID,
            DelegationState::DATA_LEN,
            delegation_state_rent,
            &[Signer::from(&[
                Seed::from(DELEGATION_STATE_SEED),
                Seed::from(delegated_account.address().as_ref()),
                Seed::from(&delegation_state_bump_seed),
            ])],
            payer,
        )?;

        let mut state = DelegationState::decode_mut(delegation_state)?;
        *state.discriminator_mut() = DelegationState::DISCRIMINATOR;
        *state.bump_mut() = delegation_state_bump;
        *state.delegated_account_mut() = *delegated_account.address();
        *state.delegation_cluster_mut() = *delegation_cluster.address();
        *state.original_owner_mut() = *original_owner.address();
        *state.rent_payer_mut() = *payer.address();
        state.delegation_slot_mut().set(delegation_slot);
        state
            .delegated_lamports_mut()
            .set(delegated_account_lamports);
        state.rent_reserve_lamports_mut().set(rent_reserve_lamports);
        state.last_commit_seq_mut().set(0);
        *state.undelegation_requester_mut() =
            UndelegationRequester::None.value();

        if !delegate_buffer.is_data_empty() {
            require_eq!(
                delegate_buffer.data_len(),
                delegated_account.data_len(),
                ProgramError::InvalidAccountData
            );
            delegated_account
                .try_borrow_mut()?
                .copy_from_slice(delegate_buffer.try_borrow()?.as_ref());
        }

        // Preserve the original zero-lamport state in DelegationState, then
        // fund an empty account enough to keep it alive on the base layer.
        if delegated_account_lamports == 0 && delegated_account.is_data_empty()
        {
            system::Transfer {
                from: payer,
                to: delegated_account,
                lamports: empty_account_rent,
            }
            .invoke()?;
        }
        require_ge!(
            delegated_account.lamports(),
            required_rent,
            DlpError::InsufficientRent
        );
        delegated_account.lamports_decrement_by(surplus_lamports)?;
        surplus_vault.lamports_increment_by(surplus_lamports)?;
    }

    // One delegation session starts for each entry. Aggregate their fees into
    // one transfer after every entry succeeds; transaction atomicity rolls the
    // transfer back together with the delegation if a later operation fails.
    system::Transfer {
        from: payer,
        to: protocol_fee_vault,
        lamports: delegation_fees,
    }
    .invoke()?;

    Ok(())
}

fn validate_delegated_account(
    delegated_account: &AccountView,
    original_owner: &AccountView,
    args: &dpi::DelegateAccountArgsView<'_>,
) -> ProgramResult {
    let seeds = args.seeds();
    require_le!(
        seeds.len(),
        DelegationState::MAX_SEEDS,
        DlpError::TooManySeeds
    );

    if is_on_curve_fast(delegated_account.address()) {
        require_eq_keys!(
            original_owner.address(),
            &pinocchio_system::ID,
            ProgramError::IncorrectProgramId
        );
        require_eq!(seeds.len(), 0, ProgramError::InvalidInstructionData);
        require_eq!(
            args.delegated_account_bump(),
            0,
            ProgramError::InvalidInstructionData
        );
        return Ok(());
    }

    require!(!seeds.is_empty(), ProgramError::InvalidInstructionData);

    let mut pda_hash_input: [&[u8]; DelegationState::MAX_SEEDS + 3] =
        [&[]; DelegationState::MAX_SEEDS + 3];
    for (index, seed) in seeds.iter().enumerate() {
        require_le!(
            seed.value().len(),
            DelegationState::MAX_SEED_LEN,
            ProgramError::MaxSeedLengthExceeded
        );
        pda_hash_input[index] = seed.value();
    }
    let delegated_account_bump = [args.delegated_account_bump()];
    pda_hash_input[seeds.len()] = &delegated_account_bump;

    let owner = if address_eq(original_owner.address(), &pinocchio_system::ID) {
        &crate::fast::ID
    } else {
        original_owner.address()
    };
    pda_hash_input[seeds.len() + 1] = owner.as_ref();
    pda_hash_input[seeds.len() + 2] = PDA_MARKER;
    require_pda_hash(
        delegated_account,
        &pda_hash_input[..seeds.len() + 3],
        false,
    )?;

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
