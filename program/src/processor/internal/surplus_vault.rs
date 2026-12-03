use delegation_program_interface as dpi;
use dpi::{DelegationClusterView, SurplusVault};
use pinocchio::{error::ProgramError, AccountView, ProgramResult};
use wheels::{
    layout::Decodable, require, require_eq, require_eq_keys, require_owned_by,
};

/// Validates the typed surplus vault bound to one delegation cluster.
pub(crate) fn validate_surplus_vault(
    surplus_vault: &AccountView,
    delegation_cluster: &DelegationClusterView<'_>,
    writable: bool,
) -> ProgramResult {
    require_eq_keys!(
        delegation_cluster.surplus_vault(),
        surplus_vault.address(),
        ProgramError::InvalidAccountData
    );
    require_owned_by!(surplus_vault, &crate::fast::ID);
    if writable {
        require!(surplus_vault.is_writable(), ProgramError::Immutable);
    }

    let data = surplus_vault.try_borrow()?;
    let vault = SurplusVault::decode(data.as_ref())?;
    require_eq!(
        &vault.discriminator(),
        &SurplusVault::DISCRIMINATOR,
        ProgramError::InvalidAccountData
    );
    Ok(())
}
