/// Discriminator understood by owner programs during undelegation callbacks.
pub const EXTERNAL_UNDELEGATE_DISCRIMINATOR: [u8; 8] =
    [196, 28, 41, 206, 48, 37, 51, 167];

/// Discriminator for returning a v2 delegated account to its owner.
pub const RETURN_DELEGATED_ACCOUNT_DISCRIMINATOR: [u8; 8] =
    [165, 116, 103, 117, 21, 205, 210, 135];

/// Fixed fee charged when one account starts a delegation session.
pub const DELEGATION_FEE_LAMPORTS: u64 = 3_000_000;
