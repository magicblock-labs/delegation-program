use num_enum::TryFromPrimitive;
use strum::IntoStaticStr;

#[repr(u8)]
#[derive(Clone, Copy, Debug, Eq, PartialEq, TryFromPrimitive, IntoStaticStr)]
#[rustfmt::skip]
pub enum DlpV2Instruction {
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
    /// Proposes a new v2 account-state commitment.
    ProposeCommitment = 105,
    /// Records approval from the selected verifier for a v2 commitment.
    ApproveCommitment = 106,
    /// Writes account-state payload bytes for Direct or fraud-proof consumption.
    ///
    /// TODO (snawaz/optimization): we can split this into two instructions such that
    /// InitStateBuffer takes more arguments and AppendStateBuffer takes as less as
    /// possible.
    WriteStateBuffer = 107,
    /// Applies an approved v2 commitment to the delegated account.
    FinalizeCommitment = 108,
    /// Raises a hash-only challenge against a v2 pending commitment.
    RaiseChallenge = 109,
    /// Reveals challenger state for a v2 challenge.
    ChallengerReveal = 110,
    /// Applies resolver decision for a v2 challenge.
    ResolveDispute = 111,
    /// Delegates one or more accounts to one delegation cluster.
    Delegate = 112,
    /// Applies prepared inline state through the parallel Direct-cluster hot path.
    CommitFinalize = 113,
    /// Applies a prepared StateBuffer through the parallel Direct-cluster hot path.
    CommitFinalizeFromBuffer = 114,
    /// Handles resize and rent changes outside the parallel commit hot path.
    ResizeDelegatedAccount = 115,
    /// Returns a Direct or fraud-proof delegated account to its original owner.
    Undelegate = 116,
    /// Closes a state buffer and returns its rent to the stored payer.
    CloseStateBuffer = 117,
}

impl DlpV2Instruction {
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
