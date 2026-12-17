use solana_address::Address;
use wheels::variable_offset_layout;

#[derive(Clone, Debug, PartialEq, Eq)]
#[variable_offset_layout(buffer_offset = any)]
pub struct ChallengerRevealArgs {
    /// Challenger PayloadBuffer generation containing the revealed state.
    pub payload_generation: u64,

    /// Challenger-revealed account lamports.
    pub lamports: u64,

    /// Challenger-revealed account owner.
    pub owner: Address,

    /// Hash of the full challenger-uploaded account data.
    pub data_hash: [u8; 32],

    /// Salt used to open the challenge hash.
    pub salt: [u8; 32],
}
