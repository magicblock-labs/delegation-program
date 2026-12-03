use wheels::fixed_offset_layout;

use crate::compat::Pubkey;

/// PDA: `["surplus-vault", delegation_cluster]`.
///
/// Holds spendable lamports for every account delegated to one cluster. Its
/// own rent-exempt balance is not part of the cluster's spendable liquidity.
///
/// # Design rationale
///
/// A separate vault is not required for accounting correctness: the
/// DelegationCluster account could hold the same pooled liquidity. The vault
/// exists to maximize account-lock parallelism. `CommitFinalize*` reads the
/// cluster but does not access the vault, while `PrepareCommitFinalize`,
/// `Delegate`, and `Undelegate` can mutate liquidity through the vault without
/// taking a write lock on the cluster. Folding this balance into the cluster
/// would prevent those instructions from executing alongside ordinary commits.
/// Liquidity-mutating instructions still serialize with each other through the
/// vault.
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
