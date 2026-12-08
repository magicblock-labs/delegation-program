use solana_address::Address;
use wheels::variable_offset_layout;

#[derive(Clone, Debug, PartialEq, Eq)]
#[variable_offset_layout(buffer_offset = any)]
pub struct WriteBufferArgs {
    /// Caller-controlled identity used to derive the buffer PDA.
    pub buffer_id: Address,

    /// Generation being written. It must equal the current generation or be
    /// newer than it.
    pub generation: u64,

    pub total_len: u32,

    /// Must equal bytes already written, unless retrying an exact old chunk.
    pub offset: u32,

    #[remainder]
    pub chunk: Vec<u8>,
}
