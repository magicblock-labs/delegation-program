mod fixtures;

#[path = "legacy/test_call_handler.rs"]
mod test_call_handler;

#[path = "legacy/test_call_handler_v2.rs"]
mod test_call_handler_v2;

#[path = "legacy/test_cleartext_with_insertable_encrypted.rs"]
mod test_cleartext_with_insertable_encrypted;

#[path = "legacy/test_close_validator_fees_vault.rs"]
mod test_close_validator_fees_vault;

#[path = "legacy/test_commit_fees_on_undelegation.rs"]
mod test_commit_fees_on_undelegation;

#[path = "legacy/test_commit_finalize.rs"]
mod test_commit_finalize;

#[path = "legacy/test_commit_finalize_from_buffer.rs"]
mod test_commit_finalize_from_buffer;

#[path = "legacy/test_commit_on_curve.rs"]
mod test_commit_on_curve;

#[path = "legacy/test_commit_state.rs"]
mod test_commit_state;

#[path = "legacy/test_commit_state_from_buffer.rs"]
mod test_commit_state_from_buffer;

#[path = "legacy/test_commit_state_with_program_config.rs"]
mod test_commit_state_with_program_config;

#[path = "legacy/test_commit_undelegate_zero_lamports_system_owned.rs"]
mod test_commit_undelegate_zero_lamports_system_owned;

#[path = "legacy/test_delegate.rs"]
mod test_delegate;

#[path = "legacy/test_delegate_magic_fee_vault.rs"]
mod test_delegate_magic_fee_vault;

#[path = "legacy/test_delegate_on_curve.rs"]
mod test_delegate_on_curve;

#[path = "legacy/test_delegate_with_actions.rs"]
mod test_delegate_with_actions;

#[path = "legacy/test_delegation_confined_accounts.rs"]
mod test_delegation_confined_accounts;

#[path = "legacy/test_finalize.rs"]
mod test_finalize;

#[path = "legacy/test_init_fees_vault.rs"]
mod test_init_fees_vault;

#[path = "legacy/test_init_magic_fee_vault.rs"]
mod test_init_magic_fee_vault;

#[path = "legacy/test_init_validator_fees_vault.rs"]
mod test_init_validator_fees_vault;

#[path = "legacy/test_lamports_settlement.rs"]
mod test_lamports_settlement;

#[path = "legacy/test_protocol_claim_fees.rs"]
mod test_protocol_claim_fees;

#[path = "legacy/test_request_undelegation.rs"]
mod test_request_undelegation;

#[path = "legacy/test_top_up.rs"]
mod test_top_up;

#[path = "legacy/test_undelegate.rs"]
mod test_undelegate;

#[path = "legacy/test_undelegate_rent_payer_dust.rs"]
mod test_undelegate_rent_payer_dust;

#[path = "legacy/test_undelegate_confined_account.rs"]
mod test_undelegate_confined_account;

#[path = "legacy/test_undelegate_on_curve.rs"]
mod test_undelegate_on_curve;

#[path = "legacy/test_undelegate_with_rollback_after_timeout.rs"]
mod test_undelegate_with_rollback_after_timeout;

#[path = "legacy/test_undelegate_without_commit.rs"]
mod test_undelegate_without_commit;

#[path = "legacy/test_validator_claim_fees.rs"]
mod test_validator_claim_fees;

#[path = "legacy/test_whitelist_validator_for_program.rs"]
mod test_whitelist_validator_for_program;
