use solana_program::{
    instruction::{AccountMeta, Instruction},
    pubkey::Pubkey,
};
use solana_sdk_ids::system_program;

use crate::{
    compat::{Compatize, Modernize},
    legacy::{
        discriminator::DlpDiscriminator,
        pda::{
            magic_fee_vault_pda_from_validator,
            validator_fees_vault_pda_from_validator,
        },
    },
};

/// Initialize a magic fee vault PDA for a validator.
/// See [crate::processor::process_init_magic_fee_vault] for docs.
pub fn init_magic_fee_vault(
    payer: Pubkey,
    validator_identity: Pubkey,
) -> Instruction {
    let validator_identity_compat = validator_identity.compatize();
    let validator_fees_vault =
        validator_fees_vault_pda_from_validator(&validator_identity_compat)
            .modernize();
    let magic_fee_vault =
        magic_fee_vault_pda_from_validator(&validator_identity_compat)
            .modernize();
    Instruction {
        program_id: crate::legacy::id().modernize(),
        accounts: vec![
            AccountMeta::new(payer, true),
            AccountMeta::new_readonly(validator_identity, true),
            AccountMeta::new_readonly(validator_fees_vault, false),
            AccountMeta::new(magic_fee_vault, false),
            AccountMeta::new_readonly(system_program::id(), false),
        ],
        data: DlpDiscriminator::InitMagicFeeVault.to_vec(),
    }
}
