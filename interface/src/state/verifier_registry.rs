use solana_address::Address;
use wheels::fixed_offset_layout;

/// PDA: `["verifier-registry", delegation_cluster]`.
/// Created by `InitDelegationCluster`; updated by `UpdateVerifierRegistry`.
/// Not normally closed.
#[derive(Clone, Debug, PartialEq, Eq)]
#[fixed_offset_layout(buffer_offset = any)]
pub struct VerifierRegistry {
    /// Account type marker.
    pub discriminator: [u8; 8],

    /// Canonical PDA bump for this account.
    pub bump: u8,

    /// Delegation cluster whose verifiers this registry contains.
    pub delegation_cluster: Address,

    /// Round-robin start cursor used by the next commitment selection.
    pub next_selection_index: u64,

    /// All registered verifiers DLP can select from.
    #[extendable = 2]
    pub entries: Vec<VerifierRegistryEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[fixed_offset_layout(buffer_offset = any)]
pub struct VerifierRegistryEntry {
    /// Verifier identity selectable by DLP.
    pub verifier_identity: Address,

    /// Bonded stake recorded when this entry was last updated.
    /// Future bond-changing instructions must keep this value synchronized.
    pub stake_lamports: u64,

    /// Selection weight. Keep as 1 until weighted selection is implemented.
    pub weight: u64,
}

impl VerifierRegistry {
    pub const DISCRIMINATOR: [u8; 8] = *b"v2vreg00";
}
