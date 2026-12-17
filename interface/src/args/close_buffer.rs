use wheels::fixed_offset_layout;

#[derive(Clone, Debug, PartialEq, Eq)]
#[fixed_offset_layout(buffer_offset = any)]
pub struct CloseBufferArgs {
    /// Opaque caller-controlled identity used to derive the buffer PDA.
    pub buffer_id: [u8; 32],

    /// Canonical PayloadBuffer PDA bump. Set by the instruction builder.
    pub payload_buffer_bump: u8,

    /// Generation the authority intends to close.
    pub expected_generation: u64,
}
