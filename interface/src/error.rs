use num_enum::{IntoPrimitive, TryFromPrimitive};
use strum::IntoStaticStr;
use thiserror::Error;

use crate::solana_program::program_error::ProgramError;

pub const INVALID_ESCROW_PDA: &str = "invalid escrow pda in CallHandler";
pub const INVALID_ESCROW_OWNER: &str =
    "escrow can not be delegated in CallHandler";

#[derive(
    Debug,
    Error,
    Clone,
    Copy,
    PartialEq,
    Eq,
    IntoPrimitive,
    TryFromPrimitive,
    IntoStaticStr,
)]
#[repr(u32)]
pub enum DlpError {
    #[error("Invalid Authority")]
    InvalidAuthority = 0,

    #[error("Account cannot be undelegated, no undelegation requester")]
    NotUndelegatable = 1,

    #[error("Unauthorized Operation")]
    Unauthorized = 2,

    #[error("Invalid Authority for the current target program")]
    InvalidAuthorityForProgram = 3,

    #[error("Delegated account does not match the expected account")]
    InvalidDelegatedAccount = 4,

    #[error("Delegated account is not in a valid state")]
    InvalidDelegatedState = 5,

    #[error("Reimbursement account does not match the expected account")]
    InvalidReimbursementAccount = 6,

    #[error("Invalid account data after CPI")]
    InvalidAccountDataAfterCPI = 7,

    #[error("Invalid callback payer balance after CPI")]
    InvalidValidatorBalanceAfterCPI = 8,

    #[error("Invalid reimbursement address for delegation rent")]
    InvalidReimbursementAddressForDelegationRent = 9,

    #[error("Authority is invalid for the delegated account program owner")]
    InvalidWhitelistProgramConfig = 10,

    #[error("Account already undelegated")]
    AlreadyUndelegated = 11,

    #[error("Commit is out of order")]
    NonceOutOfOrder = 12,

    #[error("Computation overflow detected")]
    Overflow = 13,

    #[error("Too many seeds")]
    TooManySeeds = 14,

    #[error("Invalid length of diff passed to DiffSet::try_new")]
    InvalidDiff = 15,

    #[error("Diff is not properly aligned")]
    InvalidDiffAlignment = 16,

    #[error("MergeDiff precondition did not meet")]
    MergeDiffError = 17,

    #[error("Commit state PDA invalid seeds")]
    CommitStateInvalidSeeds = 18,

    #[error("Commit state PDA invalid account owner")]
    CommitStateInvalidAccountOwner = 19,

    #[error("Commit state PDA is already initialized")]
    CommitStateAlreadyInitialized = 20,

    #[error("Commit state PDA immutable")]
    CommitStateImmutable = 21,

    #[error("Commit record PDA invalid seeds")]
    CommitRecordInvalidSeeds = 22,

    #[error("Commit record PDA invalid account owner")]
    CommitRecordInvalidAccountOwner = 23,

    #[error("Commit record PDA is already initialized")]
    CommitRecordAlreadyInitialized = 24,

    #[error("Commit record PDA immutable")]
    CommitRecordImmutable = 25,

    #[error("Delegation record PDA invalid seeds")]
    DelegationRecordInvalidSeeds = 26,

    #[error("Delegation record PDA invalid account owner")]
    DelegationRecordInvalidAccountOwner = 27,

    #[error("Delegation record PDA is already initialized")]
    DelegationRecordAlreadyInitialized = 28,

    #[error("Delegation record PDA immutable")]
    DelegationRecordImmutable = 29,

    #[error("Delegation metadata PDA invalid seeds")]
    DelegationMetadataInvalidSeeds = 30,

    #[error("Delegation metadata PDA invalid account owner")]
    DelegationMetadataInvalidAccountOwner = 31,

    #[error("Delegation metadata PDA is already initialized")]
    DelegationMetadataAlreadyInitialized = 32,

    #[error("Delegation metadata PDA immutable")]
    DelegationMetadataImmutable = 33,

    #[error("Undelegate buffer PDA invalid seeds")]
    UndelegateBufferInvalidSeeds = 34,

    #[error("Undelegate buffer PDA invalid account owner")]
    UndelegateBufferInvalidAccountOwner = 35,

    #[error("Undelegate buffer PDA is already initialized")]
    UndelegateBufferAlreadyInitialized = 36,

    #[error("Undelegate buffer PDA immutable")]
    UndelegateBufferImmutable = 37,

    #[error("Invalid data length for deserialization")]
    InvalidDataLength = 38,

    #[error("Invalid discriminator for delegation record")]
    InvalidDiscriminator = 39,

    #[error("Invalid delegation record deserialization")]
    InvalidDelegationRecordData = 40,

    #[error("Too many account keys passed to the instruction")]
    TooManyAccountKeys = 41,

    #[error("Account cannot be delegated to the system program")]
    DelegationToSystemProgramNotAllowed = 42,

    #[error(
        "The account lamports is too small to make the account rent-exempt"
    )]
    InsufficientRent = 43,

    #[error("Undelegation request PDA invalid seeds")]
    UndelegationRequestInvalidSeeds = 44,

    #[error("Undelegation request PDA invalid account owner")]
    UndelegationRequestInvalidAccountOwner = 45,

    #[error("Undelegation request PDA is already initialized")]
    UndelegationRequestAlreadyInitialized = 46,

    #[error("Undelegation request PDA immutable")]
    UndelegationRequestImmutable = 47,

    #[error("Invalid undelegation request")]
    InvalidUndelegationRequest = 48,

    #[error("Request undelegation is only supported for off-curve delegated accounts")]
    RequestUndelegationOnCurveAccount = 49,

    #[error("Undelegation request timeout is below the minimum")]
    UndelegationRequestTimeoutTooShort = 50,

    #[error("Undelegation request has not expired")]
    UndelegationRequestNotExpired = 51,

    #[error("Invalid pending commit state for request-timeout undelegation")]
    InvalidPendingCommitState = 52,

    #[error("Commit id did not match undelegation request checkpoint")]
    RollbackCommitIdMismatch = 53,

    #[error("Undelegation request accounts are required")]
    MissingUndelegationRequest = 54,

    #[error("Owner program requested undelegation")]
    OwnerRequestedUndelegation = 55,

    #[error("Callback payer must remain a data-less system account after CPI")]
    InvalidValidatorAccountAfterCPI = 56,

    #[error("Account data is too large for one-step undelegation")]
    AccountDataTooLargeForUndelegation = 57,

    #[error("Invalid PayloadBuffer rent payer")]
    InvalidPayloadBufferRentPayer = 58,

    #[error("PayloadBuffer is still required by a live commitment")]
    PayloadBufferInUse = 59,

    #[error("Cluster surplus vault cannot cover the requested balance")]
    InsufficientSurplusVaultBalance = 60,

    #[error("Operator stake withdrawal awaits commitment lock accounting")]
    OperatorStakeWithdrawalUnavailable = 61,

    #[error("An infallible error is encountered possibly due to logic error")]
    InfallibleError = 100,
}

impl From<DlpError> for ProgramError {
    fn from(e: DlpError) -> Self {
        ProgramError::Custom(e as u32)
    }
}

impl pinocchio::error::ToStr for DlpError {
    fn to_str(&self) -> &'static str {
        self.into()
    }
}
