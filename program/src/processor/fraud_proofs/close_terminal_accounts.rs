use dpi::{
    challenge_pda, error::DlpError, pending_commitment_pda, Challenge,
    CloseTerminalAccountsArgs, PendingCommitment, TerminalAccountKind,
    CHALLENGE_STATUS_TERMINAL, PENDING_COMMITMENT_STATUS_CANCELLED,
    PENDING_COMMITMENT_STATUS_EXPIRED, PENDING_COMMITMENT_STATUS_FINALIZED,
};
use pinocchio::{error::ProgramError, AccountView, Address, ProgramResult};
use wheels::{
    layout::Decodable, require, require_eq_keys,
    require_n_accounts_with_optionals, require_owned_by,
};

use crate::{
    legacy::processor::fast::utils::pda::close_pda,
    requires::is_uninitialized_account,
};

/// Accounts: writable rent recipient, writable record, and (for a challenge)
/// its read-only parent commitment.
#[inline(never)]
pub fn process_close_terminal_accounts(
    accounts: &[AccountView],
    data: &[u8],
) -> ProgramResult {
    let args = CloseTerminalAccountsArgs::decode(data)?;
    let ([recipient, record], parents) =
        require_n_accounts_with_optionals!(accounts, 2);
    require!(
        recipient.is_writable() && record.is_writable(),
        ProgramError::Immutable
    );

    let payer = match (args.kind(), parents) {
        (TerminalAccountKind::PendingCommitment, []) => {
            let pending =
                pending_commitment_pda(args.account(), args.commit_seq());
            require_eq_keys!(
                record.address(),
                &pending,
                ProgramError::InvalidSeeds
            );
            terminal_commitment_operator(record)?
        }
        (TerminalAccountKind::Challenge, [parent]) => {
            require_owned_by!(record, &crate::ID);
            let bytes = record.try_borrow()?;
            let challenge = Challenge::decode(bytes.as_ref())?;
            require!(
                challenge.discriminator() == Challenge::DISCRIMINATOR
                    && challenge.status() == CHALLENGE_STATUS_TERMINAL,
                ProgramError::InvalidAccountData
            );
            let challenger = challenge.challenger_identity();
            let address =
                challenge_pda(args.account(), args.commit_seq(), challenger);
            require_eq_keys!(
                record.address(),
                &address,
                ProgramError::InvalidSeeds
            );
            require_eq_keys!(
                parent.address(),
                challenge.pending_commitment(),
                ProgramError::InvalidAccountData
            );
            // Finalization can still need a terminal challenge until its parent is terminal.
            if !is_uninitialized_account(parent) {
                terminal_commitment_operator(parent)?;
            }
            *challenger
        }
        _ => return Err(ProgramError::InvalidInstructionData),
    };
    require_eq_keys!(recipient.address(), &payer, DlpError::InvalidAuthority);
    close_pda(record, recipient)
}

fn terminal_commitment_operator(
    record: &AccountView,
) -> Result<Address, ProgramError> {
    require_owned_by!(record, &crate::ID);
    let bytes = record.try_borrow()?;
    let pending = PendingCommitment::decode(bytes.as_ref())?;
    require!(
        pending.discriminator() == PendingCommitment::DISCRIMINATOR
            && matches!(
                pending.status(),
                PENDING_COMMITMENT_STATUS_FINALIZED
                    | PENDING_COMMITMENT_STATUS_CANCELLED
                    | PENDING_COMMITMENT_STATUS_EXPIRED
            ),
        ProgramError::InvalidAccountData
    );
    Ok(*pending.operator_identity())
}
