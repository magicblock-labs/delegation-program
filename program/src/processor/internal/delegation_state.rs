use core::ops::{Deref, DerefMut};

use dpi::{DelegationState, DelegationStateViewMut};
use pinocchio::{error::ProgramError, AccountView};
use wheels::layout::{Decodable, LayoutWriteGuard};

/// Borrows just the fixed-size header, including in an extended Challenge state.
pub(crate) fn delegation_state_header_mut(
    data: &mut [u8],
) -> Result<
    DelegationStateViewMut<'_, AccountView, impl LayoutWriteGuard + '_>,
    ProgramError,
> {
    let bytes = data
        .get_mut(..DelegationState::DATA_LEN)
        .ok_or(ProgramError::InvalidAccountData)?;
    <DelegationState as Decodable>::decode(bytes)?;
    // SAFETY: the exclusive slice contains exactly one validated header.
    Ok(unsafe {
        DelegationState::decode_mut_from_guard_unchecked(Header(bytes))
    })
}

struct Header<'a>(&'a mut [u8]);

impl Deref for Header<'_> {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        self.0
    }
}

impl DerefMut for Header<'_> {
    fn deref_mut(&mut self) -> &mut [u8] {
        self.0
    }
}

impl LayoutWriteGuard for Header<'_> {
    fn resize(&mut self, _: usize) -> Result<(), ProgramError> {
        Err(ProgramError::InvalidRealloc)
    }
}
