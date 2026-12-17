//! Processors for fraud-proof instructions.

mod approve_commitment;
mod challenger_reveal;
mod close_terminal_accounts;
mod extend_challenge_window;
mod finalize_commitment;
mod mark_challenger_reveal_timeout;
mod propose_commitment;
mod raise_challenge;
mod request_stake_withdrawal;
mod resolve_dispute;
mod withdraw_stake;

pub use approve_commitment::*;
pub use challenger_reveal::*;
pub use close_terminal_accounts::*;
pub use extend_challenge_window::*;
pub use finalize_commitment::*;
pub use mark_challenger_reveal_timeout::*;
pub use propose_commitment::*;
pub use raise_challenge::*;
pub use request_stake_withdrawal::*;
pub use resolve_dispute::*;
pub use withdraw_stake::*;
