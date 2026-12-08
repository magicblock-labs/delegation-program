use solana_address::Address;
use wheels::fixed_offset_layout;

use crate::error::DlpError;

/// Reusable opaque payload storage shared by Direct and fraud-proof flows.
///
/// PDA: `["payload-buffer", authority, buffer_id]`.
///
/// `WriteBuffer` assigns no meaning to the payload. Consumers decide whether
/// the bytes contain one state, several states, diffs, or another format.
/// Starting a newer generation resets the active payload while retaining the
/// account's allocated capacity. A protocol lock prevents reuse while a
/// fraud-proof account still depends on the current generation.
#[derive(Clone, Debug, PartialEq, Eq)]
#[fixed_offset_layout(buffer_offset = 0)]
pub struct PayloadBuffer {
    /// Account type marker.
    pub discriminator: [u8; 8],

    /// Canonical PDA bump for this buffer.
    pub bump: u8,

    /// Writer allowed to upload new generations and close this buffer.
    pub authority: Address,

    /// Account that funded this buffer and receives its reclaimed rent.
    pub rent_payer: Address,

    /// Caller-controlled identity used in the PDA derivation.
    pub buffer_id: Address,

    /// Current caller-controlled generation.
    ///
    /// A newer generation invalidates delayed writes and consumers from older
    /// uses of the same account.
    pub generation: u64,

    /// Protocol account that currently depends on this generation.
    ///
    /// Direct consumers leave this empty. Fraud-proof consumers set it to the
    /// PendingCommitment or Challenge that must retain the payload.
    pub locked_by: Option<Address>,

    /// Hash of the finalized payload. Zero until finalized.
    pub data_hash: [u8; 32],

    /// Expected final byte length of the payload.
    pub total_len: u32,

    /// Once true, this generation cannot change except exact duplicate retries.
    pub finalized: bool,

    /// Keeps `payload` four-byte aligned for zero-copy diff decoding.
    pub payload_alignment_padding: [u8; 1],

    /// Active payload bytes for commitment, challenge, or direct finalization.
    ///
    /// This is not a serialized Solana account. Depending on the flow, it can
    /// be the delegated account's complete `Account::data` bytes or an encoded
    /// diff of those bytes. `payload.len()` is the written prefix, while
    /// `payload.capacity()` is the allocated account-backed span and can be
    /// shorter than `total_len` until later writes grow the buffer account.
    #[extendable = 4]
    pub payload: Vec<u8>,
}

impl PayloadBuffer {
    pub const DISCRIMINATOR: [u8; 8] = *b"v2pbuf00";

    /// Maximum account data bytes a PayloadBuffer PDA may allocate.
    pub const MAX_ACCOUNT_DATA_LEN: usize = 10 * 1024 * 1024;

    /// Maximum account data bytes a PayloadBuffer PDA may grow in one write.
    pub const MAX_ACCOUNT_DATA_GROWTH_PER_WRITE: usize = 10_240;

    /// Byte length of the extendable payload length header.
    pub const PAYLOAD_LEN_HEADER_LEN: usize = 4;

    /// Byte length of the extendable payload capacity header.
    pub const PAYLOAD_CAPACITY_HEADER_LEN: usize = 4;

    /// Offset of the extendable payload length header.
    pub const PAYLOAD_LEN_HEADER_OFFSET: usize = Self::MIN_DATA_LEN
        - Self::PAYLOAD_LEN_HEADER_LEN
        - Self::PAYLOAD_CAPACITY_HEADER_LEN;

    /// Offset of the extendable payload capacity header.
    pub const PAYLOAD_CAPACITY_HEADER_OFFSET: usize =
        Self::PAYLOAD_LEN_HEADER_OFFSET + Self::PAYLOAD_LEN_HEADER_LEN;

    /// Offset where payload bytes begin in account data.
    pub const PAYLOAD_BYTES_OFFSET: usize = Self::MIN_DATA_LEN;

    /// Maximum payload bytes allocated when a PayloadBuffer PDA is created.
    pub const MAX_INITIAL_PAYLOAD_LEN: usize =
        Self::MAX_ACCOUNT_DATA_GROWTH_PER_WRITE - Self::PAYLOAD_BYTES_OFFSET;

    /// Maximum payload bytes accepted across all writes.
    pub const MAX_TOTAL_PAYLOAD_LEN: u32 =
        (Self::MAX_ACCOUNT_DATA_LEN - Self::PAYLOAD_BYTES_OFFSET) as u32;

    /// Returns the serialized data length needed for a payload capacity.
    pub fn data_len_from_payload_capacity(
        payload_capacity: usize,
    ) -> Result<usize, DlpError> {
        Self::PAYLOAD_BYTES_OFFSET
            .checked_add(payload_capacity)
            .ok_or(DlpError::Overflow)
    }
}
