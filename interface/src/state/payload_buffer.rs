use solana_address::Address;
use solana_program::entrypoint::MAX_PERMITTED_DATA_INCREASE;
use solana_system_interface::MAX_PERMITTED_DATA_LENGTH;
use wheels::fixed_offset_layout;

use crate::error::DlpError;

/// Reusable opaque payload storage shared by Direct and fraud-proof flows.
///
/// PDA: `["payload-buffer", authority, buffer_id]`.
///
/// The authority and caller-selected `buffer_id` give this account a stable
/// identity. Its allocated capacity can therefore be reused for many logical
/// payloads instead of creating and funding a new account for every upload.
/// `buffer_id` is unique only within an authority's namespace: different
/// validators or challengers may use the same id and still derive different
/// buffer PDAs.
///
/// DLP treats `buffer_id` as opaque. Callers choose their own convention. For
/// example, they can use a delegated account's address bytes, combine a
/// `"committor"` prefix with a committor-managed `u64` slot id and zero
/// padding, or hash an application namespace together with a worker and slot
/// name. A stable id should identify reusable storage; `generation` identifies
/// each logical payload written into that storage.
///
/// `WriteBuffer` assigns no meaning to the payload. Consumers decide whether
/// the bytes contain one state, several states, diffs, or another format.
/// Each logical payload has a generation that binds its writes and consumers
/// to the same use of the buffer. Starting a newer generation resets the active
/// payload while retaining the allocated capacity. A protocol lock prevents
/// reuse while a fraud-proof account still depends on the current generation.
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

    /// Opaque caller-controlled identity within the authority's namespace.
    pub buffer_id: [u8; 32],

    /// Version of the logical payload currently stored in this reusable buffer.
    ///
    /// All chunks and exact retries for one logical payload use the same
    /// generation; it does not advance for every write. A newer generation
    /// must be greater than the current one and start at offset zero. It resets
    /// the active payload, hash, and finalized state while retaining the
    /// buffer's allocated capacity.
    ///
    /// The generation provides three guarantees:
    ///
    /// - delayed writes for an older payload cannot modify a newer payload;
    /// - consumers can require the exact reuse of the buffer they intend to
    ///   consume;
    /// - fraud-proof accounts can lock and retain the exact payload they
    ///   depend on until the protocol releases it.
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

    /// Maximum account data length permitted by Solana.
    pub const MAX_ACCOUNT_DATA_LEN: usize = MAX_PERMITTED_DATA_LENGTH as usize;

    /// Maximum account data growth permitted by Solana in one instruction.
    pub const MAX_ACCOUNT_DATA_GROWTH_PER_WRITE: usize =
        MAX_PERMITTED_DATA_INCREASE;

    /// Offset where payload bytes begin, after the length and capacity headers.
    pub const OFFSET_PAYLOAD_BYTES: usize = Self::OFFSET_PAYLOAD
        + Self::PAYLOAD_LEN_WIDTH
        + Self::PAYLOAD_CAPACITY_WIDTH;

    /// Maximum payload bytes allocated when a PayloadBuffer PDA is created.
    pub const MAX_INITIAL_PAYLOAD_LEN: usize =
        Self::MAX_ACCOUNT_DATA_GROWTH_PER_WRITE - Self::OFFSET_PAYLOAD_BYTES;

    /// Maximum payload bytes accepted across all writes.
    pub const MAX_TOTAL_PAYLOAD_LEN: u32 =
        (Self::MAX_ACCOUNT_DATA_LEN - Self::OFFSET_PAYLOAD_BYTES) as u32;

    /// Returns the total Solana account-data length required to provide the
    /// given payload capacity.
    ///
    /// This includes PayloadBuffer's fixed fields and payload headers. It is
    /// not the active `payload.len()`.
    pub fn account_data_len_for_payload_capacity(
        payload_capacity: usize,
    ) -> Result<usize, DlpError> {
        Self::OFFSET_PAYLOAD_BYTES
            .checked_add(payload_capacity)
            .ok_or(DlpError::Overflow)
    }
}
