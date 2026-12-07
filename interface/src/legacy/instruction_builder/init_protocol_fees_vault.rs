use solana_program::{
    instruction::{AccountMeta, Instruction},
    pubkey::Pubkey,
};
use solana_sdk_ids::system_program;

use crate::{
    compat::Modernize,
    legacy::{discriminator::DlpDiscriminator, pda::fees_vault_pda},
};

/// Initialize the fees vault PDA.
/// See [crate::processor::process_init_protocol_fees_vault] for docs.
pub fn init_protocol_fees_vault(payer: Pubkey) -> Instruction {
    let fees_vault_pda = fees_vault_pda().modernize();
    Instruction {
        program_id: crate::legacy::id().modernize(),
        accounts: vec![
            AccountMeta::new(payer, true),
            AccountMeta::new(fees_vault_pda, false),
            AccountMeta::new_readonly(system_program::id(), false),
        ],
        data: DlpDiscriminator::InitProtocolFeesVault.to_vec(),
    }
}
