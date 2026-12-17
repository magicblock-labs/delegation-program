use solana_address::Address;
use wheels::{fixed_offset_layout, layout::Decodable, DataLayoutError};

use crate::ResizeDelegatedAccountArgs;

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
    pub delegated_account: Address,

    /// Stable cluster authority for this delegation.
    pub delegation_cluster: Address,

    /// Program that owned the account before delegation.
    pub original_owner: Address,

    /// Account that paid to create this delegation state.
    pub rent_payer: Address,

    /// Slot in which this delegation was created.
    pub delegation_slot: u64,

    /// Opening balance exposed to the ER for this delegation.
    ///
    /// Delegate records this value before moving the account's surplus into
    /// the cluster's pooled SurplusVault. After that transfer, the base account
    /// retains only its rent reserve and the shared vault cannot identify each
    /// account's contribution. The validator therefore reads this immutable
    /// value to initialize or reconstruct the account on the ER.
    ///
    /// Direct undelegation receives the final ER balance as `settlement_lamports`.
    /// Challenge finalization records it separately in `FraudProofDelegationState`.
    pub delegated_lamports: u64,

    /// Current minimum rent for the delegated account's data length.
    ///
    /// For example, if the required rent grows from 10 to 15 lamports,
    /// ResizeDelegatedAccount moves 5 lamports from the SurplusVault and changes
    /// this field from 10 to 15. If the account later shrinks and needs only 8
    /// lamports, ResizeDelegatedAccount returns 7 lamports to the SurplusVault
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

    /// Resize operation awaiting its matching commit.
    ///
    /// The first resize step stores these arguments. Later steps carry no
    /// instruction arguments and continue from this value. The matching commit
    /// clears it only after applying the complete target state.
    pub resize_args: Option<ResizeDelegatedAccountArgs>,
}

impl DelegationState {
    pub const DISCRIMINATOR: [u8; 8] = *b"v2delst0";

    /// Reads the common state from either cluster's account layout.
    pub fn decode(
        data: &[u8],
    ) -> Result<DelegationStateView<'_>, DataLayoutError> {
        match data.len() {
            Self::DATA_LEN => <Self as Decodable>::decode(data),
            FraudProofDelegationState::DATA_LEN => {
                Ok(FraudProofDelegationState::decode(data)?.state())
            }
            _ => Err(DataLayoutError::InvalidDataLength),
        }
    }
}

/// A Challenge delegation also records the balance selected by finalization.
/// The common prefix keeps the opening balance available to the validator.
#[derive(Clone, Debug, PartialEq, Eq)]
#[fixed_offset_layout(buffer_offset = any)]
pub struct FraudProofDelegationState {
    pub state: DelegationState,
    pub finalized_lamports: u64,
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
