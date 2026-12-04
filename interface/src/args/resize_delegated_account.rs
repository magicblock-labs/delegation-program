use wheels::variable_offset_layout;

#[derive(Clone, Debug, PartialEq, Eq)]
#[variable_offset_layout(buffer_offset = any)]
pub struct ResizeDelegatedAccountArgs {
    /// Next commit sequence number whose finalization needs this account size.
    pub commit_seq: u32,

    /// Final delegated-account data length.
    pub target_data_len: u32,
}
