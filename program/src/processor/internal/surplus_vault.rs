use delegation_program_interface as dpi;
use dpi::{pda::SURPLUS_VAULT_SEED, SurplusVault};
use pinocchio::{
    address::{address_eq, PDA_MARKER},
    error::ProgramError,
    AccountView, ProgramResult,
};
use wheels::{layout::Decodable, require_eq, require_eq_keys};

/// Validates the typed surplus vault bound to one delegation cluster.
pub(crate) fn validate_surplus_vault(
    surplus_vault: &AccountView,
    delegation_cluster: &AccountView,
    writable: bool,
) -> ProgramResult {
    let data = surplus_vault.try_borrow()?;
    let vault = SurplusVault::decode(data.as_ref())?;
    require_eq!(
        &vault.discriminator(),
        &SurplusVault::DISCRIMINATOR,
        ProgramError::InvalidAccountData
    );
    require_eq_keys!(
        vault.delegation_cluster(),
        delegation_cluster.address(),
        ProgramError::InvalidAccountData
    );
    let bump = [vault.bump()];
    dpi::require_initialized_pda_fast!(
        surplus_vault,
        &[
            SURPLUS_VAULT_SEED,
            delegation_cluster.address().as_ref(),
            &bump,
            crate::fast::ID.as_ref(),
            PDA_MARKER,
        ],
        writable
    );
    Ok(())
}
