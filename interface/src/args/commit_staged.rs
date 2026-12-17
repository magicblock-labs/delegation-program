use wheels::fixed_offset_layout;

#[derive(Clone, Debug, PartialEq, Eq)]
#[fixed_offset_layout(buffer_offset = any)]
pub struct CommitStagedArgs {
    /// Next commit sequence number for this delegated account.
    pub commit_seq: u32,

    /// PayloadBuffer generation containing this commit's bytes.
    pub payload_generation: u64,

    /// Whether the validator requests undelegation after this commit.
    pub allow_undelegation: bool,

    /// Stored as `CommitPayloadKind::value()`.
    pub payload_kind: u8,
}
