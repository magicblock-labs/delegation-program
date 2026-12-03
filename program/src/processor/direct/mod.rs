//! Processors for clusters that finalize without fraud proofs.
//!
//! # Parallel finalization invariant
//!
//! `CommitFinalize` and `CommitFinalizeFromBuffer` are steady-state hot paths.
//! They must keep cluster-wide accounts read-only or absent so commits for
//! different delegated accounts in the same cluster can execute in parallel.
//! Shared mutations such as resizing and rent movement belong in
//! `PrepareCommitFinalize`. Commits for the same delegated account still
//! serialize through that account and its `DelegationState`.
//!
//! `SurplusVault` is intentionally separate from `DelegationCluster`. This
//! separation further improves parallelism: `PrepareCommitFinalize`, `Delegate`,
//! and `Undelegate` can update shared liquidity without write-locking the cluster
//! and blocking otherwise independent steady-state commits.

mod commit_finalize;
mod commit_finalize_from_buffer;
mod prepare_commit_finalize;

pub use commit_finalize::*;
pub use commit_finalize_from_buffer::*;
pub use prepare_commit_finalize::*;
