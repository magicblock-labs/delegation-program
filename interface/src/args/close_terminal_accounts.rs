use solana_address::Address;
use wheels::{enum_layout, variable_offset_layout};

#[enum_layout(buffer_offset = any)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminalAccountKind {
    PendingCommitment,
    Challenge,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[variable_offset_layout(buffer_offset = any)]
pub struct CloseTerminalAccountsArgs {
    pub kind: TerminalAccountKind,
    /// Delegated account and sequence used to derive the record's PDA.
    pub account: Address,
    pub commit_seq: u32,
}
