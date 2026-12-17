use wheels::fixed_offset_layout;

/// PDA: `["surplus-vault", delegation_cluster]`.
///
/// Holds spendable lamports for every account delegated to one cluster. Its
/// own rent-exempt balance is not part of the cluster's spendable liquidity.
/// The cluster stores this account's canonical address, so the vault does not
/// repeat the cluster key in account data.
///
/// # Design rationale
///
/// A separate vault is not required for accounting correctness: the
/// DelegationCluster account could hold the same pooled liquidity. The vault
/// exists to maximize account-lock parallelism. `CommitInline` and
/// `CommitStaged` read the
/// cluster but does not access the vault, while `ResizeDelegatedAccount`,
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

    /// Canonical PDA bump, retained for future instructions that may sign as the vault.
    pub bump: u8,
}

impl SurplusVault {
    pub const DISCRIMINATOR: [u8; 8] = *b"v2srvlt0";
}
