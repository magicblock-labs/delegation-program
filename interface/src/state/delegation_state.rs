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

    /// Account lamports at delegation or after the latest finalization.
    pub lamports: u64,

    /// Portion of the logical balance retained on base to keep the delegated
    /// account rent-exempt. This excludes direct base-layer top-ups.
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
