extern crate self as dpi;

pub use ::solana_program;

pub mod args;
pub mod compact;
pub mod compat;
pub mod consts;

#[cfg(feature = "diff")]
pub mod diff;

pub mod error;
pub mod instruction;
pub mod legacy;
pub mod pda;
pub mod requires;
pub mod state;

pub use args::*;
pub use consts::*;
pub use instruction::Instruction;
pub use pda::*;
pub use state::*;

#[cfg(feature = "encryption")]
pub mod decrypt;

#[cfg(feature = "encryption")]
pub mod encrypt;

#[cfg(feature = "encryption")]
pub mod encryption;

#[cfg(feature = "encryption")]
pub use decrypt::*;

solana_address::declare_id!("DELeGGvXpWV2fqJUhqcF5ZSYMS4JTLjteaAMARRSaeSh");
