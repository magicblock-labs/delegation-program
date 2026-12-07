use solana_program::{
    instruction::{AccountMeta, Instruction},
    pubkey::Pubkey,
};

use crate::{
    compat::Modernize,
    legacy::{
        consts::DELEGATION_PROGRAM_DATA_ID, discriminator::DlpDiscriminator,
        pda::fees_vault_pda,
    },
};

/// Claim the accrued fees from the protocol fees vault.
/// See [crate::processor::process_protocol_claim_fees] for docs.
pub fn protocol_claim_fees(admin: Pubkey) -> Instruction {
    let fees_vault_pda = fees_vault_pda().modernize();
    let delegation_program_data = DELEGATION_PROGRAM_DATA_ID.to_bytes().into();
    Instruction {
        program_id: crate::legacy::id().modernize(),
        accounts: vec![
            AccountMeta::new(admin, true),
            AccountMeta::new(fees_vault_pda, false),
            AccountMeta::new_readonly(delegation_program_data, false),
        ],
        data: DlpDiscriminator::ProtocolClaimFees.to_vec(),
    }
}
