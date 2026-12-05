use wheels::fixed_offset_layout;

#[derive(Clone, Debug, PartialEq, Eq)]
#[fixed_offset_layout(buffer_offset = any)]
pub struct UndelegateArgs {
    /// Final delegated-account balance to settle for a Direct cluster.
    pub settlement_lamports: u64,

    /// Finalized full-state buffer used when the account is too large for the
    /// one-step temporary copy made by `Undelegate`.
    pub state_buffer_commit_seq: Option<u32>,
}
