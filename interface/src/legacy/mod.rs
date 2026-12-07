pub mod account_size_class;
pub mod args;
pub mod consts;
pub mod discriminator;
pub mod pda;
pub mod pod_view;
pub mod state;

crate::compat::declare_id!("DELeGGvXpWV2fqJUhqcF5ZSYMS4JTLjteaAMARRSaeSh");

pub use account_size_class::*;

#[cfg(feature = "cpi")]
pub mod cpi;

#[cfg(feature = "instruction")]
pub mod instruction_builder;
