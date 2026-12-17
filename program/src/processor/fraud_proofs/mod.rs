//! Processors for fraud-proof instructions.

mod approve_commitment;
mod challenger_reveal;
mod close_terminal_accounts;
mod delegation_state;
mod finalize_commitment;
mod propose_commitment;
mod raise_challenge;
mod resolve_dispute;

pub use approve_commitment::*;
pub use challenger_reveal::*;
pub use close_terminal_accounts::*;
use delegation_state::validate_fraud_proof_delegation;
pub use finalize_commitment::*;
pub use propose_commitment::*;
pub use raise_challenge::*;
pub use resolve_dispute::*;
