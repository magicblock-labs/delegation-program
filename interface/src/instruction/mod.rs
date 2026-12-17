use num_enum::TryFromPrimitive;
use strum::IntoStaticStr;

#[repr(u8)]
#[derive(Clone, Copy, Debug, Eq, PartialEq, TryFromPrimitive, IntoStaticStr)]
#[rustfmt::skip]
pub enum Instruction {
    /// Creates one delegation cluster and its optional verifier registry.
    InitDelegationCluster = 100,
    /// Registers one operator and deposits its initial stake.
    RegisterOperator = 101,
    /// Registers one verifier and deposits its initial stake.
    RegisterVerifier = 102,
    /// Updates the set of verifiers that can be selected.
    UpdateVerifierRegistry = 103,
    /// Updates one cluster's challenge policy for future commitments.
    UpdateDelegationCluster = 104,
    /// Proposes a new account-state commitment.
    ProposeCommitment = 105,
    /// Records approval from the selected verifier for a commitment.
    ApproveCommitment = 106,
    /// Writes account-state payload bytes for Direct or fraud-proof consumption.
    ///
    /// TODO (snawaz/optimization): we can split this into two instructions such that
    /// InitPayloadBuffer takes more arguments and AppendPayloadBuffer takes as less as
    /// possible.
    WriteBuffer = 107,
    /// Applies an approved commitment to the delegated account.
    FinalizeCommitment = 108,
    /// Raises a hash-only challenge against a pending commitment.
    RaiseChallenge = 109,
    /// Reveals challenger state for a challenge.
    ChallengerReveal = 110,
    /// Applies resolver decision for a challenge.
    ResolveDispute = 111,
    /// Delegates accounts using up to 10,239 payload bytes carried in CPI
    /// instruction data.
    DelegateInline = 112,
    /// Applies prepared inline state through the parallel Direct-cluster hot path.
    CommitInline = 113,
    /// Applies a prepared PayloadBuffer through the parallel Direct-cluster hot path.
    CommitStaged = 114,
    /// Handles resize and rent changes outside the parallel commit hot path.
    ResizeDelegatedAccount = 115,
    /// Returns a Direct or fraud-proof delegated account to its original owner.
    Undelegate = 116,
    /// Closes a payload buffer and returns its rent to the stored payer.
    CloseBuffer = 117,
    /// Delegates accounts using payload bytes staged in a source account.
    DelegateStaged = 118,
    /// Reserved for applying multiple inline account-state updates.
    CommitManyInline = 119,
    /// Reserved for applying multiple staged account-state updates.
    CommitManyStaged = 120,
    /// Closes a terminal fraud-proof record and refunds its rent payer.
    CloseTerminalAccounts = 121,
    /// Marks a Challenge-cluster actor's bond as exiting.
    RequestStakeWithdrawal = 122,
    /// Claims eligible stake after the actor's exit delay.
    WithdrawStake = 123,
    /// Ends an unrevealed challenge after its deadline.
    MarkChallengerRevealTimeout = 124,
    /// Handles a closed, under-approved Challenge window.
    ExtendChallengeWindow = 125,
}

impl Instruction {
    pub fn to_vec(self) -> Vec<u8> {
        vec![self as u8]
    }

    pub fn name(&self) -> &'static str {
        self.into()
    }
}

#[cfg(feature = "instruction")]
mod buffer;
#[cfg(feature = "instruction")]
mod cluster;
#[cfg(feature = "instruction")]
mod delegation;
#[cfg(feature = "instruction")]
mod direct;
#[cfg(feature = "instruction")]
mod fraud_proofs;

#[cfg(feature = "instruction")]
pub use {buffer::*, cluster::*, delegation::*, direct::*, fraud_proofs::*};
