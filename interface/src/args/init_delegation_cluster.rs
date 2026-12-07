use solana_address::Address;
use wheels::variable_offset_layout;

use crate::ChallengeConfig;

#[derive(Clone, Debug, PartialEq, Eq)]
#[variable_offset_layout(buffer_offset = any)]
pub struct InitDelegationClusterArgs {
    /// Validator initially authorized to act for the cluster.
    pub current_validator: Address,

    /// Signer allowed to rotate the cluster's validator.
    pub validator_rotation_authority: Address,

    /// Challenge policy, or `None` for direct finalization.
    pub challenge_config: Option<ChallengeConfig>,
}
