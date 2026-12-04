use wheels::fixed_offset_layout;

/// Uses a fixed layout because DelegationState also stores this value in its
/// fixed-size `resize_args` option until the matching commit is finalized.
#[derive(Clone, Debug, PartialEq, Eq)]
#[fixed_offset_layout(buffer_offset = any)]
pub struct ResizeDelegatedAccountArgs {
    /// Next commit sequence number whose finalization needs this account size.
    pub commit_seq: u32,

    /// Final delegated-account data length.
    pub target_data_len: u32,
}
