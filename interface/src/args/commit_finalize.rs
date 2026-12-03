use wheels::variable_offset_layout;

#[derive(Clone, Debug, PartialEq, Eq)]
#[variable_offset_layout(buffer_offset = any)]
pub struct CommitFinalizeArgs {
    /// Next commit sequence number for this delegated account.
    pub commit_seq: u32,

    /// Delegated account balance on the ER after this commit.
    pub delegated_lamports: u64,

    /// Whether the validator requests undelegation after this commit.
    pub allow_undelegation: bool,

    /// Stored as `CommitPayloadKind::value()`.
    pub payload_kind: u8,

    /// Complete account data or an encoded diff, according to `payload_kind`.
    #[remainder]
    pub payload: Vec<u8>,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommitPayloadKind {
    FullData = 0,
    Diff = 1,
}

impl CommitPayloadKind {
    pub const fn value(self) -> u8 {
        self as u8
    }
}
