use solana_program::{
    instruction::{AccountMeta, Instruction},
    pubkey::Pubkey,
};
use wheels::layout::Encodable;

use crate::{
    challenge_pda, pending_commitment_pda, CloseTerminalAccountsArgs,
    TerminalAccountKind,
};

/// Refunds a closed record's rent to the original operator or challenger.
pub fn close_terminal_accounts(
    rent_recipient: Pubkey,
    args: CloseTerminalAccountsArgs,
) -> Instruction {
    let pending = pending_commitment_pda(&args.account, args.commit_seq);
    let mut accounts = vec![AccountMeta::new(rent_recipient, false)];
    match args.kind {
        TerminalAccountKind::PendingCommitment => {
            accounts.push(AccountMeta::new(pending, false));
        }
        TerminalAccountKind::Challenge => {
            let challenge =
                challenge_pda(&args.account, args.commit_seq, &rent_recipient);
            accounts.push(AccountMeta::new(challenge, false));
            accounts.push(AccountMeta::new_readonly(pending, false));
        }
    }
    Instruction {
        program_id: crate::ID,
        accounts,
        data: [
            dpi::Instruction::CloseTerminalAccounts.to_vec(),
            args.encode().unwrap(),
        ]
        .concat(),
    }
}
