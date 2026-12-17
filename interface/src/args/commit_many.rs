use wheels::fixed_offset_layout;

/// Fixed header preceding one payload in a CommitMany record stream.
#[derive(Clone, Debug, PartialEq, Eq)]
#[fixed_offset_layout(buffer_offset = any)]
pub struct CommitManyEntryHeader {
    /// Next commit sequence number for this delegated account.
    pub commit_seq: u32,

    /// Whether the validator requests undelegation after this commit.
    pub allow_undelegation: bool,

    /// Stored as `CommitPayloadKind::value()`.
    pub payload_kind: u8,

    /// Number of payload bytes immediately following this header.
    pub payload_len: u32,
}

/// Arguments for a staged batch commit.
#[derive(Clone, Debug, PartialEq, Eq)]
#[fixed_offset_layout(buffer_offset = any)]
pub struct CommitManyStagedArgs {
    /// PayloadBuffer generation containing the encoded commit records.
    pub payload_generation: u64,
}
