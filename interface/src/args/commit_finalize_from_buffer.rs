use wheels::fixed_offset_layout;

#[derive(Clone, Debug, PartialEq, Eq)]
#[fixed_offset_layout(buffer_offset = any)]
pub struct CommitFinalizeFromBufferArgs {
    /// Next commit sequence number for this delegated account and its StateBuffer.
    pub commit_seq: u32,

    /// Whether the validator requests undelegation after this commit.
    pub allow_undelegation: bool,

    /// Stored as `CommitPayloadKind::value()`.
    pub payload_kind: u8,
}
