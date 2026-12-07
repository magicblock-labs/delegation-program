use solana_program::{
    instruction::{AccountMeta, Instruction},
    pubkey::Pubkey,
};
use solana_sdk_ids::system_program;

use crate::{
    compat::{Compatize, Modernize},
    legacy::{
        consts::DELEGATION_PROGRAM_DATA_ID, discriminator::DlpDiscriminator,
        pda::validator_fees_vault_pda_from_validator,
    },
};

/// Initialize a validator fees vault PDA.
/// See [crate::processor::process_init_validator_fees_vault] for docs.
pub fn init_validator_fees_vault(
    payer: Pubkey,
    admin: Pubkey,
    validator_identity: Pubkey,
) -> Instruction {
    let validator_identity_compat = validator_identity.compatize();
    let validator_fees_vault_pda =
        validator_fees_vault_pda_from_validator(&validator_identity_compat)
            .modernize();
    let delegation_program_data = DELEGATION_PROGRAM_DATA_ID.to_bytes().into();
    Instruction {
        program_id: crate::legacy::id().modernize(),
        accounts: vec![
            AccountMeta::new(payer, true),
            AccountMeta::new(admin, true),
            AccountMeta::new_readonly(delegation_program_data, false),
            AccountMeta::new(validator_identity, false),
            AccountMeta::new(validator_fees_vault_pda, false),
            AccountMeta::new_readonly(system_program::id(), false),
        ],
        data: DlpDiscriminator::InitValidatorFeesVault.to_vec(),
    }
}
