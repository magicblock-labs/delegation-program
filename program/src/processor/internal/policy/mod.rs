//! Account-independent decisions shared by the processors and the Verus crate.
//! The adapters do all account access, including authentication before decoding.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

pub(crate) mod commit;
pub(crate) mod delegate;

// Keep the executable core independent of the runtime and its error types.
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub(crate) enum Reject {
    MissingSignature,
    InvalidOwner,
    InvalidData,
    InvalidInstruction,
    Immutable,
    InvalidAuthority,
    Overflow,
    InsufficientRent,
    OutOfOrder,
    AlreadyUndelegated,
    OwnerRequested,
    InvalidState,
}

#[cfg(not(verus_keep_ghost))]
impl From<Reject> for pinocchio::error::ProgramError {
    #[cold]
    #[inline(never)]
    fn from(error: Reject) -> Self {
        use delegation_program_interface::error::DlpError;
        match error {
            Reject::MissingSignature => Self::MissingRequiredSignature,
            Reject::InvalidOwner => Self::InvalidAccountOwner,
            Reject::InvalidData => Self::InvalidAccountData,
            Reject::InvalidInstruction => Self::InvalidInstructionData,
            Reject::Immutable => Self::Immutable,
            Reject::InvalidAuthority => DlpError::InvalidAuthority.into(),
            Reject::Overflow => DlpError::Overflow.into(),
            Reject::InsufficientRent => DlpError::InsufficientRent.into(),
            Reject::OutOfOrder => DlpError::NonceOutOfOrder.into(),
            Reject::AlreadyUndelegated => DlpError::AlreadyUndelegated.into(),
            Reject::OwnerRequested => {
                DlpError::OwnerRequestedUndelegation.into()
            }
            Reject::InvalidState => DlpError::InvalidDelegatedState.into(),
        }
    }
}

// Bind the proof's wire values to the interface at program compile time.
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub(crate) const ACTIVE: u8 = 0;
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub(crate) const VALIDATOR: u8 = 1;
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub(crate) const OWNER: u8 = 2;

#[cfg(not(verus_keep_ghost))]
const _: () = {
    use delegation_program_interface::UndelegationRequester;
    assert!(ACTIVE == UndelegationRequester::None.value());
    assert!(VALIDATOR == UndelegationRequester::Validator.value());
    assert!(OWNER == UndelegationRequester::OwnerProgram.value());
};

#[cfg_attr(verus_keep_ghost, verus_verify)]
pub(crate) struct Cursor {
    pub seq: u32,
    pub requester: u8,
}

/// Replace the complete payload once the decision established equal lengths.
/// Diffs use a separate applicator outside this proof.
#[cfg_attr(verus_keep_ghost, verus_spec(
    requires old(destination).len() == payload.len(),
    ensures final(destination)@ == payload@,
))]
#[inline(always)]
pub(crate) fn copy_payload(destination: &mut [u8], payload: &[u8]) {
    destination.copy_from_slice(payload);
}
