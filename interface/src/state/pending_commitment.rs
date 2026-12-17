use solana_address::Address;
use wheels::fixed_offset_layout;

pub const PENDING_COMMITMENT_STATUS_ACTIVE: u8 = 1;
pub const PENDING_COMMITMENT_STATUS_AWAITING_OPERATOR_RESPONSE: u8 = 2;
pub const PENDING_COMMITMENT_STATUS_AWAITING_CHALLENGER_REVEAL: u8 = 3;
pub const PENDING_COMMITMENT_STATUS_AWAITING_DISPUTE_RESOLUTION: u8 = 4;
pub const PENDING_COMMITMENT_STATUS_RESOLVED_OPERATOR: u8 = 5;
pub const PENDING_COMMITMENT_STATUS_RESOLVED_CHALLENGER: u8 = 6;
pub const PENDING_COMMITMENT_STATUS_FINALIZED: u8 = 7;
pub const PENDING_COMMITMENT_STATUS_EXPIRED: u8 = 8;
pub const PENDING_COMMITMENT_STATUS_CANCELLED: u8 = 9;

pub const RESOLVED_STATE_SOURCE_OPERATOR_COMMITMENT: u8 = 1;
pub const RESOLVED_STATE_SOURCE_CHALLENGER_REVEAL: u8 = 2;

/// PDA: `["pending-commitment", account, commit_seq]`.
/// Created by `ProposeCommitment`.
/// Closed by `CloseTerminalAccounts` after finalize, cancel, or expiry.
///
/// One account per delegated account and commit sequence number.
#[derive(Clone, Debug, PartialEq, Eq)]
#[fixed_offset_layout(buffer_offset = any)]
pub struct PendingCommitment {
    /// Account type marker.
    pub discriminator: [u8; 8],

    /// Current state-machine state for this commitment.
    pub status: u8,

    /// Delegation cluster under which this commitment was proposed.
    pub delegation_cluster: Address,

    /// Operator identity that posted the commitment.
    pub operator_identity: Address,

    /// OperatorBond checked when the commitment was posted.
    pub operator_bond: Address,

    /// Delegated account whose base-layer state will be finalized.
    pub account_pubkey: Address,

    /// Monotonically increasing sequence number for this account's commitments.
    pub commit_seq: u32,

    /// Delegation record tying this account to the ER context.
    pub delegation_record: Address,

    /// Hash of replay/data-availability pointer bytes.
    pub da_pointer_hash: [u8; 32],

    /// Hash of lamports, owner, and data_hash.
    pub account_state_hash: [u8; 32],

    /// Hash of full account data.
    pub data_hash: [u8; 32],

    /// Operator PayloadBuffer retained until this commitment no longer needs it.
    pub operator_payload_buffer: Address,

    /// Exact PayloadBuffer generation containing the operator state.
    pub operator_payload_generation: u64,

    /// Lamports committed by the operator.
    pub lamports: u64,

    /// Owner committed by the operator.
    pub owner: Address,

    /// Whether finalization should make the account undelegatable.
    pub allow_undelegation: bool,

    /// Keeps the following fixed-width fields eight-byte aligned.
    pub _pad_after_allow_undelegation: [u8; 7],

    /// Hash binding operator, account, commit sequence number, delegation, DA,
    /// and state.
    pub state_commitment_hash: [u8; 32],

    /// Registry account used when this commitment was posted.
    pub verifier_registry: Address,

    /// Monotonic id for this approval/challenge window.
    pub challenge_window_id: u64,

    /// Slot when the commitment was posted.
    pub posted_slot: u64,

    /// Slot when verifier selection and the challenge window started.
    pub activation_slot: u64,

    /// Slot when approval/challenge window closes.
    pub challenge_window_end_slot: u64,

    /// Number of unique selected verifiers that approved.
    pub approval_count: u16,

    /// Threshold copied from DelegationCluster when the commitment is proposed.
    pub approval_threshold: u16,

    /// Resolver copied when the commitment is proposed.
    pub resolver: Address,

    /// Minimum challenge stake copied when the commitment is proposed.
    pub min_challenger_stake: u64,

    /// Reveal timeout copied when the commitment is proposed.
    pub challenger_reveal_timeout_slots: u64,

    /// Matching-state penalty copied when the commitment is proposed.
    pub match_penalty_bps: u16,

    /// Active Challenge account, if any.
    pub active_challenge: Option<Address>,

    /// Which opened state finalization must use after dispute resolution.
    pub resolved_state_source: Option<u8>,

    /// ER slot that produced this commitment, when available.
    pub er_slot: Option<u64>,

    /// Aligns selected verifier elements after the Vec length prefix.
    pub _pad_before_selected_verifiers: [u8; 9],

    /// Verifiers selected by round-robin for this commitment.
    #[extendable = 2]
    pub selected_verifiers: Vec<SelectedVerifier>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[fixed_offset_layout(buffer_offset = any)]
pub struct SelectedVerifier {
    /// Selected verifier identity.
    pub verifier_identity: Address,

    /// Whether this verifier has approved this commitment.
    pub approved: bool,

    /// Keeps each Vec element aligned for fixed-layout decoding.
    pub _pad_after_approved: [u8; 7],
}

impl PendingCommitment {
    pub const DISCRIMINATOR: [u8; 8] = *b"v2pend00";
}
