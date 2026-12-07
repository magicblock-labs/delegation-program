use solana_program::{
    instruction::{AccountMeta, Instruction},
    pubkey::Pubkey,
};
use solana_sdk_ids::system_program;

use crate::{
    compat::{Compatize, Modernize},
    legacy::{
        discriminator::DlpDiscriminator, pda::ephemeral_balance_pda_from_payer,
    },
};

/// Creates instruction to close an ephemeral balance account
/// See [crate::processor::process_close_ephemeral_balance] for docs.
pub fn close_ephemeral_balance(payer: Pubkey, index: u8) -> Instruction {
    let payer_compat = payer.compatize();
    let ephemeral_balance_pda =
        ephemeral_balance_pda_from_payer(&payer_compat, index).modernize();
    Instruction {
        program_id: crate::legacy::id().modernize(),
        accounts: vec![
            AccountMeta::new(payer, true),
            AccountMeta::new(ephemeral_balance_pda, false),
            AccountMeta::new_readonly(system_program::id(), false),
        ],
        data: [
            DlpDiscriminator::CloseEphemeralBalance.to_vec(),
            vec![index],
        ]
        .concat(),
    }
}
