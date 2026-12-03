use wheels::fixed_offset_layout;

use crate::compat::Pubkey;

/// PDA: `["surplus-vault", delegation_cluster]`.
///
/// Holds spendable lamports for every account delegated to one cluster. Its
/// own rent-exempt balance is not part of the cluster's spendable liquidity.
#[derive(Clone, Debug, PartialEq, Eq)]
#[fixed_offset_layout(buffer_offset = any)]
pub struct SurplusVault {
    /// Account type marker.
    pub discriminator: [u8; 8],

    /// Canonical PDA bump for this account.
    pub bump: u8,

    /// Cluster whose delegated-account surplus is pooled in this vault.
    pub delegation_cluster: Pubkey,
}

impl SurplusVault {
    pub const DISCRIMINATOR: [u8; 8] = *b"v2srvlt0";
}
