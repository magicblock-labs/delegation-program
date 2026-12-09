use solana_address::Address;
use wheels::fixed_offset_layout;

#[derive(Clone, Debug, PartialEq, Eq)]
#[fixed_offset_layout(buffer_offset = any)]
pub struct CloseBufferArgs {
    /// Caller-controlled identity used to derive the buffer PDA.
    pub buffer_id: Address,

    /// Canonical PayloadBuffer PDA bump. Set by the instruction builder.
    pub payload_buffer_bump: u8,
}
