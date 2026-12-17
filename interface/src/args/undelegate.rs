use wheels::fixed_offset_layout;

#[derive(Clone, Debug, PartialEq, Eq)]
#[fixed_offset_layout(buffer_offset = any)]
pub struct UndelegateArgs {
    /// Final delegated-account balance for Direct clusters. Challenge clusters
    /// settle the balance stored by finalization.
    pub settlement_lamports: u64,

    /// Finalized full-state payload generation used when the account is too
    /// large for the one-step temporary copy made by `Undelegate`.
    pub payload_generation: Option<u64>,
}
