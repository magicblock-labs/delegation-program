//! Processors shared by Direct and fraud-proof delegation lifecycles.

mod delegate_inline;
mod delegate_staged;
mod resize_delegated_account;
mod undelegate;

pub use delegate_inline::*;
pub use delegate_staged::*;
pub use resize_delegated_account::*;
pub use undelegate::*;
