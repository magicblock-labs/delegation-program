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
    /// Writes account-state payload bytes into a state buffer.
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
    /// Commits and immediately applies inline state for a Direct cluster.
    CommitFinalize = 113,
    /// Commits and applies state from a finalized buffer for a Direct cluster.
    CommitFinalizeFromBuffer = 114,
    /// Grows a delegated account by one step before a large direct finalization.
    PrepareCommitFinalize = 115,
    /// Returns a delegated account to its original owner.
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
