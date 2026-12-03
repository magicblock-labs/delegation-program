use wheels::fixed_offset_layout;

use crate::compat::Pubkey;

/// PDA: `["delegation-state", delegated_account]`.
/// Created by `Delegate`; closed when the account is undelegated.
#[derive(Clone, Debug, PartialEq, Eq)]
#[fixed_offset_layout(buffer_offset = any)]
pub struct DelegationState {
    /// Account type marker.
    pub discriminator: [u8; 8],

    /// Canonical PDA bump for this account.
    pub bump: u8,

    /// Account controlled by this delegation state.
    pub delegated_account: Pubkey,

    /// Stable cluster authority for this delegation.
    pub delegation_cluster: Pubkey,

    /// Program that owned the account before delegation.
    pub original_owner: Pubkey,

    /// Account that paid to create this delegation state.
    pub rent_payer: Pubkey,

    /// Slot in which this delegation was created.
    pub delegation_slot: u64,

    /// Lamports that are part of the delegated account state.
    ///
    /// This starts as the account balance when delegation completes and is
    /// updated by each finalized commit. It includes any funding performed
    /// before delegation completes, including the rent DLP adds to an empty,
    /// zero-lamport account. DLP keeps enough lamports in the delegated account
    /// to cover rent and pools the remaining balance in the cluster SurplusVault.
    ///
    /// Direct base-layer top-ups made after delegation are not included. Those
    /// lamports are not considered delegated and remain on the base account.
    pub delegated_lamports: u64,

    /// Current minimum rent for the delegated account's data length.
    ///
    /// For example, if the required rent grows from 10 to 15 lamports,
    /// PrepareCommitFinalize moves 5 lamports from the SurplusVault and changes
    /// this field from 10 to 15. If the account later shrinks and needs only 8
    /// lamports, PrepareCommitFinalize returns 7 lamports to the SurplusVault
    /// and changes this field from 15 to 8.
    ///
    /// Although this value can be computed from the data length, it is cached so
    /// the commit hot path does not fetch the Rent sysvar, which currently costs
    /// roughly 110 CU.
    pub rent_reserve_lamports: u64,

    /// Latest finalized commit sequence number applied to the delegated account.
    pub last_commit_seq: u32,

    /// Who requested undelegation, stored as `UndelegationRequester::value()`.
    pub undelegation_requester: u8,
}

impl DelegationState {
    pub const DISCRIMINATOR: [u8; 8] = *b"v2delst0";
    pub const MAX_SEEDS: usize = 8;
    pub const MAX_SEED_LEN: usize = 32;

    /// Delegated lamports available above the account's rent reserve.
    ///
    /// A valid delegation state always has at least its cached rent reserve.
    pub const fn surplus_lamports(&self) -> u64 {
        self.delegated_lamports - self.rent_reserve_lamports
    }
}

impl DelegationStateView<'_> {
    /// Delegated lamports available above the account's rent reserve.
    ///
    /// A valid delegation state always has at least its cached rent reserve.
    pub fn surplus_lamports(&self) -> u64 {
        self.delegated_lamports() - self.rent_reserve_lamports()
    }
}

/// Identifies who requested that a delegated account be undelegated.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UndelegationRequester {
    None = 0,
    Validator = 1,
    OwnerProgram = 2,
}

impl UndelegationRequester {
    pub const fn value(self) -> u8 {
        self as u8
    }
}
