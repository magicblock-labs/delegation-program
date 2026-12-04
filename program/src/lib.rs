#![allow(unexpected_cfgs)]

extern crate delegation_program_interface as dpi;
pub use ::solana_program;

pub type RequireError = dpi::error::DlpError;

#[allow(unused_imports)]
pub(crate) use dpi::{compact, error, requires};

#[cfg(feature = "diff")]
mod diff;
pub use dpi::{id, ID};
#[cfg(feature = "logging")]
use solana_program::msg;
#[allow(unused_imports)]
pub(crate) use wheels::{
    require, require_eq, require_eq_keys, require_ge, require_gt, require_le,
    require_lt, require_n_accounts, require_n_accounts_with_optionals,
    require_owned_by, require_signer, require_some,
};
#[cfg(feature = "processor")]
use {
    dpi::legacy::discriminator::DlpDiscriminator,
    solana_program::{
        account_info::AccountInfo, entrypoint::ProgramResult,
        program_error::ProgramError, pubkey::Pubkey,
    },
};

#[cfg(feature = "processor")]
mod legacy;

#[cfg(feature = "processor")]
mod processor;

#[cfg(feature = "diff")]
#[allow(unused_imports)]
pub(crate) use diff::*;

#[cfg(feature = "log-cost")]
mod cu;

#[cfg(all(feature = "entrypoint", not(feature = "no-entrypoint")))]
mod entrypoint;

#[cfg(any(feature = "processor", feature = "pinocchio-rt"))]
pub(crate) mod fast {
    pinocchio::address::declare_id!(
        "DELeGGvXpWV2fqJUhqcF5ZSYMS4JTLjteaAMARRSaeSh"
    );
}

#[cfg(feature = "solana-security-txt")]
solana_security_txt::security_txt! {
    name: "MagicBlock Delegation Program",
    project_url: "https://magicblock.xyz",
    contacts: "email:dev@magicblock.gg,twitter:@magicblock",
    policy: "https://github.com/magicblock-labs/delegation-program/blob/master/LICENSE.md",
    preferred_languages: "en",
    source_code: "https://github.com/magicblock-labs/delegation-program"
}

#[cfg(feature = "processor")]
pub fn fast_process_instruction(
    program_id: &pinocchio::Address,
    accounts: &[pinocchio::AccountView],
    data: &[u8],
) -> Option<pinocchio::ProgramResult> {
    let Some((&tag, v2_data)) = data.split_first() else {
        return Some(Err(
            pinocchio::error::ProgramError::InvalidInstructionData,
        ));
    };

    // return: 55 CU

    if tag == dpi::DlpV2Instruction::CommitFinalize as u8 {
        // return: 75 CU

        //if data.len() < 100000 {
        //    return Some(Ok(()));
        //}
        return Some(processor::process_commit_finalize(accounts, v2_data));
    } else if tag == dpi::DlpV2Instruction::CommitFinalizeFromBuffer as u8 {
        return Some(processor::process_commit_finalize_from_buffer(
            accounts, v2_data,
        ));
    } else if tag == dpi::DlpV2Instruction::WriteStateBuffer as u8 {
        return Some(processor::process_write_state_buffer(accounts, v2_data));
    } else if let Ok(ix) = dpi::DlpV2Instruction::try_from(tag) {
        return Some(processor::process_instruction(accounts, v2_data, ix));
    }

    if data.len() < 8 {
        return Some(Err(
            pinocchio::error::ProgramError::InvalidInstructionData,
        ));
    }

    let (_, data) = data.split_at(8);

    let discriminator = match DlpDiscriminator::try_from(tag) {
        Ok(discriminator) => discriminator,
        Err(_) => {
            pinocchio_log::log!("Failed to read and parse discriminator");
            return Some(Err(
                pinocchio::error::ProgramError::InvalidInstructionData,
            ));
        }
    };

    #[cfg(feature = "logging")]
    msg!("Processing instruction: {:?}", discriminator);

    process_v1_fast_instruction(discriminator, program_id, accounts, data)
}

#[cfg(feature = "processor")]
#[inline(never)]
fn process_v1_fast_instruction(
    discriminator: DlpDiscriminator,
    program_id: &pinocchio::Address,
    accounts: &[pinocchio::AccountView],
    data: &[u8],
) -> Option<pinocchio::ProgramResult> {
    match discriminator {
        DlpDiscriminator::Delegate => Some(
            legacy::processor::fast::process_delegate(program_id, accounts, data),
        ),
        DlpDiscriminator::DelegateWithAnyValidator => {
            Some(legacy::processor::fast::process_delegate_with_any_validator(
                program_id, accounts, data,
            ))
        }
        DlpDiscriminator::DelegateWithActions => {
            Some(legacy::processor::fast::process_delegate_with_actions(
                program_id, accounts, data,
            ))
        }
        DlpDiscriminator::CommitState => Some(
            legacy::processor::fast::process_commit_state(program_id, accounts, data),
        ),
        DlpDiscriminator::CommitStateFromBuffer => {
            Some(legacy::processor::fast::process_commit_state_from_buffer(
                program_id, accounts, data,
            ))
        }
        DlpDiscriminator::CommitDiff => Some(
            legacy::processor::fast::process_commit_diff(program_id, accounts, data),
        ),
        DlpDiscriminator::CommitDiffFromBuffer => {
            Some(legacy::processor::fast::process_commit_diff_from_buffer(
                program_id, accounts, data,
            ))
        }
        DlpDiscriminator::CommitFinalize => {
            Some(legacy::processor::fast::process_commit_finalize(
                program_id, accounts, data,
            ))
        }
        DlpDiscriminator::CommitFinalizeFromBuffer => {
            Some(legacy::processor::fast::process_commit_finalize_from_buffer(
                program_id, accounts, data,
            ))
        }
        DlpDiscriminator::Finalize => Some(
            legacy::processor::fast::process_finalize(program_id, accounts, data),
        ),
        DlpDiscriminator::Undelegate => Some(
            legacy::processor::fast::process_undelegate(program_id, accounts, data),
        ),
        DlpDiscriminator::UndelegateConfinedAccount => {
            Some(legacy::processor::fast::process_undelegate_confined_account(
                program_id, accounts, data,
            ))
        }
        DlpDiscriminator::RequestUndelegation => {
            Some(legacy::processor::fast::process_request_undelegation(
                program_id, accounts, data,
            ))
        }
        DlpDiscriminator::UndelegateWithRollbackAfterTimeout => Some(
            legacy::processor::fast::process_undelegate_with_rollback_after_timeout(
                program_id, accounts, data,
            ),
        ),
        _ => None,
    }
}

#[cfg(feature = "processor")]
pub fn slow_process_instruction(
    program_id: &Pubkey,
    accounts: &[AccountInfo],
    data: &[u8],
) -> ProgramResult {
    let Some((&tag, _)) = data.split_first() else {
        return Err(ProgramError::InvalidInstructionData);
    };

    if dpi::DlpV2Instruction::try_from(tag).is_ok() {
        return Err(ProgramError::InvalidInstructionData);
    }

    if data.len() < 8 {
        return Err(ProgramError::InvalidInstructionData);
    }

    let (_, data) = data.split_at(8);

    let ix = DlpDiscriminator::try_from(tag)
        .or(Err(ProgramError::InvalidInstructionData))?;

    match ix {
        DlpDiscriminator::InitMagicFeeVault => {
            legacy::processor::process_init_magic_fee_vault(
                program_id, accounts, data,
            )?
        }
        DlpDiscriminator::InitValidatorFeesVault => {
            legacy::processor::process_init_validator_fees_vault(
                program_id, accounts, data,
            )?
        }
        DlpDiscriminator::InitProtocolFeesVault => {
            legacy::processor::process_init_protocol_fees_vault(
                program_id, accounts, data,
            )?
        }
        DlpDiscriminator::ValidatorClaimFees => {
            legacy::processor::process_validator_claim_fees(
                program_id, accounts, data,
            )?
        }
        DlpDiscriminator::WhitelistValidatorForProgram => {
            legacy::processor::process_whitelist_validator_for_program(
                program_id, accounts, data,
            )?
        }
        DlpDiscriminator::TopUpEphemeralBalance => {
            legacy::processor::process_top_up_ephemeral_balance(
                program_id, accounts, data,
            )?
        }
        DlpDiscriminator::DelegateEphemeralBalance => {
            legacy::processor::process_delegate_ephemeral_balance(
                program_id, accounts, data,
            )?
        }
        DlpDiscriminator::DelegateMagicFeeVault => {
            legacy::processor::process_delegate_magic_fee_vault(
                program_id, accounts, data,
            )?
        }
        DlpDiscriminator::CloseEphemeralBalance => {
            legacy::processor::process_close_ephemeral_balance(
                program_id, accounts, data,
            )?
        }
        DlpDiscriminator::ProtocolClaimFees => {
            legacy::processor::process_protocol_claim_fees(
                program_id, accounts, data,
            )?
        }
        DlpDiscriminator::CloseValidatorFeesVault => {
            legacy::processor::process_close_validator_fees_vault(
                program_id, accounts, data,
            )?
        }
        DlpDiscriminator::CallHandler => {
            legacy::processor::process_call_handler(program_id, accounts, data)?
        }
        DlpDiscriminator::CallHandlerV2 => {
            legacy::processor::process_call_handler_v2(
                program_id, accounts, data,
            )?
        }
        _ => {
            #[cfg(feature = "logging")]
            msg!("PANIC: Instruction must be processed by fast_process_instruction");
            return Err(ProgramError::InvalidInstructionData);
        }
    }
    Ok(())
}
