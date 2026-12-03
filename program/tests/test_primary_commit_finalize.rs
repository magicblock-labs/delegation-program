use delegation_program::solana_program;
use delegation_program_interface as dpi;
use dpi::{
    diff::compute_diff,
    instruction_builder::commit_finalize,
    pda::{
        delegation_cluster_pda, delegation_state_pda, surplus_vault_pda,
        SURPLUS_VAULT_SEED,
    },
    CommitFinalizeArgs, CommitPayloadKind, DelegationCluster, DelegationState,
    SurplusVault, UndelegationRequester,
};
use solana_program::{
    native_token::LAMPORTS_PER_SOL, pubkey::Pubkey, rent::Rent,
};
use solana_program_test::{
    BanksClient, BanksClientError, BanksTransactionResultWithMetadata,
    ProgramTest,
};
use solana_sdk::{
    account::Account,
    instruction::InstructionError,
    signature::{Keypair, Signer},
    transaction::{Transaction, TransactionError},
};
use solana_sdk_ids::system_program;
use wheels::layout::{Decodable, Encodable};

const INITIAL_DATA: &[u8] = b"initial account data...........";
const FULL_DATA: &[u8] = b"complete committed account data";
const INITIAL_LAMPORTS: u64 = LAMPORTS_PER_SOL;

struct CommitFinalizeTestContext {
    banks: BanksClient,
    payer: Keypair,
    current_validator: Keypair,
    delegated_account: Pubkey,
    delegation_state: Pubkey,
    forged_delegation_state: Pubkey,
    delegation_cluster: Pubkey,
}

#[tokio::test]
async fn test_commit_finalize_applies_full_data_and_diff() {
    let context =
        setup_commit_finalize_test(false, UndelegationRequester::None).await;

    submit_commit(
        &context,
        &context.current_validator,
        CommitFinalizeArgs {
            commit_seq: 1,
            delegated_lamports: INITIAL_LAMPORTS + 500,
            allow_undelegation: false,
            payload_kind: CommitPayloadKind::FullData.value(),
            payload: FULL_DATA.to_vec(),
        },
    )
    .await
    .unwrap();

    {
        let account = context
            .banks
            .get_account(context.delegated_account)
            .await
            .unwrap()
            .unwrap();
        let state_account = context
            .banks
            .get_account(context.delegation_state)
            .await
            .unwrap()
            .unwrap();
        let state = DelegationState::decode(&state_account.data).unwrap();

        assert_eq!(account.data, FULL_DATA);
        assert_eq!(
            account.lamports,
            Rent::default().minimum_balance(INITIAL_DATA.len())
        );
        assert_eq!(state.last_commit_seq(), 1);
        assert_eq!(state.delegated_lamports(), INITIAL_LAMPORTS + 500);
        assert_eq!(
            state.undelegation_requester(),
            UndelegationRequester::None.value()
        );
    }

    let changed_data = b"complete changed account data!!";
    submit_commit(
        &context,
        &context.current_validator,
        CommitFinalizeArgs {
            commit_seq: 2,
            delegated_lamports: INITIAL_LAMPORTS + 300,
            allow_undelegation: true,
            payload_kind: CommitPayloadKind::Diff.value(),
            payload: compute_diff(FULL_DATA, changed_data).to_vec(),
        },
    )
    .await
    .unwrap();

    let account = context
        .banks
        .get_account(context.delegated_account)
        .await
        .unwrap()
        .unwrap();
    let state_account = context
        .banks
        .get_account(context.delegation_state)
        .await
        .unwrap()
        .unwrap();
    let state = DelegationState::decode(&state_account.data).unwrap();

    assert_eq!(account.data, changed_data);
    assert_eq!(
        account.lamports,
        Rent::default().minimum_balance(INITIAL_DATA.len())
    );
    assert_eq!(state.last_commit_seq(), 2);
    assert_eq!(state.delegated_lamports(), INITIAL_LAMPORTS + 300);
    assert_eq!(
        state.undelegation_requester(),
        UndelegationRequester::Validator.value()
    );
}

#[tokio::test]
async fn test_commit_finalize_steady_state_perf() {
    let context =
        setup_commit_finalize_test(false, UndelegationRequester::None).await;
    let committed_data = vec![1; INITIAL_DATA.len()];
    let instruction = commit_finalize(
        context.current_validator.pubkey(),
        context.delegation_cluster,
        context.delegated_account,
        CommitFinalizeArgs {
            commit_seq: 1,
            delegated_lamports: INITIAL_LAMPORTS,
            allow_undelegation: false,
            payload_kind: CommitPayloadKind::FullData.value(),
            payload: committed_data.clone(),
        },
    )
    .unwrap();
    let transaction = Transaction::new_signed_with_payer(
        &[instruction],
        Some(&context.payer.pubkey()),
        &[&context.payer, &context.current_validator],
        context.banks.get_latest_blockhash().await.unwrap(),
    );

    let BanksTransactionResultWithMetadata { result, metadata } = context
        .banks
        .process_transaction_with_metadata(transaction)
        .await
        .unwrap();
    result.unwrap();
    assertables::assert_le!(metadata.unwrap().compute_units_consumed, 1_275);

    assert_eq!(
        context
            .banks
            .get_account(context.delegated_account)
            .await
            .unwrap()
            .unwrap()
            .data,
        committed_data
    );
}

#[tokio::test]
async fn test_commit_finalize_rejects_cluster_not_bound_to_state() {
    let context =
        setup_commit_finalize_test(false, UndelegationRequester::None).await;
    let mut instruction = commit_finalize(
        context.current_validator.pubkey(),
        context.delegation_cluster,
        context.delegated_account,
        full_data_args(1),
    )
    .unwrap();
    instruction
        .accounts
        .iter_mut()
        .find(|account| account.pubkey == context.delegation_cluster)
        .unwrap()
        .pubkey = context.delegated_account;
    let transaction = Transaction::new_signed_with_payer(
        &[instruction],
        Some(&context.payer.pubkey()),
        &[&context.payer, &context.current_validator],
        context.banks.get_latest_blockhash().await.unwrap(),
    );
    let error = context
        .banks
        .process_transaction(transaction)
        .await
        .unwrap_err();

    assert!(
        matches!(
            error,
            BanksClientError::TransactionError(
                TransactionError::InstructionError(
                    0,
                    InstructionError::InvalidAccountData,
                ),
            )
        ),
        "unexpected error: {error:?}"
    );
}

#[tokio::test]
async fn test_commit_finalize_rejects_noncanonical_state_with_valid_bindings() {
    let context =
        setup_commit_finalize_test(false, UndelegationRequester::None).await;
    let mut instruction = commit_finalize(
        context.current_validator.pubkey(),
        context.delegation_cluster,
        context.delegated_account,
        full_data_args(1),
    )
    .unwrap();
    instruction
        .accounts
        .iter_mut()
        .find(|account| account.pubkey == context.delegation_state)
        .unwrap()
        .pubkey = context.forged_delegation_state;
    let transaction = Transaction::new_signed_with_payer(
        &[instruction],
        Some(&context.payer.pubkey()),
        &[&context.payer, &context.current_validator],
        context.banks.get_latest_blockhash().await.unwrap(),
    );
    let error = context
        .banks
        .process_transaction(transaction)
        .await
        .unwrap_err();

    assert!(
        matches!(
            error,
            BanksClientError::TransactionError(
                TransactionError::InstructionError(
                    0,
                    InstructionError::InvalidSeeds,
                ),
            )
        ),
        "unexpected error: {error:?}"
    );
}

#[tokio::test]
async fn test_commit_finalize_rejects_out_of_order_commit() {
    let context =
        setup_commit_finalize_test(false, UndelegationRequester::None).await;
    let result =
        submit_commit(&context, &context.current_validator, full_data_args(2))
            .await;

    assert_custom_error(
        result.unwrap_err(),
        dpi::error::DlpError::NonceOutOfOrder,
    );
}

#[tokio::test]
async fn test_commit_finalize_requires_rent_to_be_prepared_before_growth() {
    let context =
        setup_commit_finalize_test(false, UndelegationRequester::None).await;
    let result = submit_commit(
        &context,
        &context.current_validator,
        CommitFinalizeArgs {
            commit_seq: 1,
            delegated_lamports: INITIAL_LAMPORTS,
            allow_undelegation: false,
            payload_kind: CommitPayloadKind::FullData.value(),
            payload: vec![1; INITIAL_DATA.len() + 1],
        },
    )
    .await;

    assert_custom_error(
        result.unwrap_err(),
        dpi::error::DlpError::InsufficientRent,
    );
}

#[tokio::test]
async fn test_commit_finalize_requires_size_to_be_prepared_before_shrink() {
    let context =
        setup_commit_finalize_test(false, UndelegationRequester::None).await;
    let result = submit_commit(
        &context,
        &context.current_validator,
        CommitFinalizeArgs {
            commit_seq: 1,
            delegated_lamports: INITIAL_LAMPORTS,
            allow_undelegation: false,
            payload_kind: CommitPayloadKind::FullData.value(),
            payload: vec![1; INITIAL_DATA.len() - 1],
        },
    )
    .await;

    assert_custom_error(
        result.unwrap_err(),
        dpi::error::DlpError::InsufficientRent,
    );
}

#[tokio::test]
async fn test_commit_finalize_rejects_delegated_balance_below_cached_rent() {
    let context =
        setup_commit_finalize_test(false, UndelegationRequester::None).await;
    let result = submit_commit(
        &context,
        &context.current_validator,
        CommitFinalizeArgs {
            commit_seq: 1,
            delegated_lamports: 0,
            allow_undelegation: false,
            payload_kind: CommitPayloadKind::FullData.value(),
            payload: INITIAL_DATA.to_vec(),
        },
    )
    .await;

    assert_custom_error(
        result.unwrap_err(),
        dpi::error::DlpError::InsufficientRent,
    );
}

#[tokio::test]
async fn test_commit_finalize_rejects_challenge_cluster() {
    let context =
        setup_commit_finalize_test(true, UndelegationRequester::None).await;

    assert!(submit_commit(
        &context,
        &context.current_validator,
        full_data_args(1),
    )
    .await
    .is_err());
}

#[tokio::test]
async fn test_commit_finalize_rejects_wrong_validator() {
    let context =
        setup_commit_finalize_test(false, UndelegationRequester::None).await;

    assert_custom_error(
        submit_commit(&context, &context.payer, full_data_args(1))
            .await
            .unwrap_err(),
        dpi::error::DlpError::InvalidAuthority,
    );
}

#[tokio::test]
async fn test_commit_finalize_requires_owner_undelegation_to_be_allowed() {
    let context =
        setup_commit_finalize_test(false, UndelegationRequester::OwnerProgram)
            .await;

    assert_custom_error(
        submit_commit(&context, &context.current_validator, full_data_args(1))
            .await
            .unwrap_err(),
        dpi::error::DlpError::OwnerRequestedUndelegation,
    );
}

fn full_data_args(commit_seq: u32) -> CommitFinalizeArgs {
    CommitFinalizeArgs {
        commit_seq,
        delegated_lamports: INITIAL_LAMPORTS,
        allow_undelegation: false,
        payload_kind: CommitPayloadKind::FullData.value(),
        payload: FULL_DATA.to_vec(),
    }
}

async fn submit_commit(
    context: &CommitFinalizeTestContext,
    validator: &Keypair,
    args: CommitFinalizeArgs,
) -> Result<(), BanksClientError> {
    let instruction = commit_finalize(
        validator.pubkey(),
        context.delegation_cluster,
        context.delegated_account,
        args,
    )
    .unwrap();
    let tx = Transaction::new_signed_with_payer(
        &[instruction],
        Some(&context.payer.pubkey()),
        &[&context.payer, validator],
        context.banks.get_latest_blockhash().await.unwrap(),
    );

    context.banks.process_transaction(tx).await
}

async fn setup_commit_finalize_test(
    challenge_enabled: bool,
    undelegation_requester: UndelegationRequester,
) -> CommitFinalizeTestContext {
    let mut program_test = ProgramTest::default();
    program_test.prefer_bpf(true);
    program_test.add_program("delegation_program", dpi::ID, None);

    let current_validator = Keypair::new();
    let delegated_account = Pubkey::new_unique();
    let original_owner = Pubkey::new_unique();
    let cluster_id = Pubkey::new_unique();
    let delegation_cluster = delegation_cluster_pda(&cluster_id);
    let (_, cluster_bump) = Pubkey::find_program_address(
        &[dpi::pda::DELEGATION_CLUSTER_SEED, cluster_id.as_ref()],
        &dpi::id(),
    );
    let delegation_state = delegation_state_pda(&delegated_account);
    let forged_delegation_state = Pubkey::new_unique();
    let (_, state_bump) = Pubkey::find_program_address(
        &[dpi::pda::DELEGATION_STATE_SEED, delegated_account.as_ref()],
        &dpi::id(),
    );

    program_test.add_account(
        current_validator.pubkey(),
        Account {
            lamports: 10 * LAMPORTS_PER_SOL,
            data: vec![],
            owner: system_program::id(),
            executable: false,
            rent_epoch: 0,
        },
    );
    program_test.add_account(
        delegated_account,
        Account {
            lamports: Rent::default().minimum_balance(INITIAL_DATA.len()),
            data: INITIAL_DATA.to_vec(),
            owner: dpi::id(),
            executable: false,
            rent_epoch: 0,
        },
    );

    let cluster_data = DelegationCluster {
        discriminator: DelegationCluster::DISCRIMINATOR,
        bump: cluster_bump,
        cluster_id,
        config_authority: Pubkey::new_unique(),
        validator_rotation_authority: Pubkey::new_unique(),
        current_validator: current_validator.pubkey(),
        paused: false,
        protocol_fee_vault: Pubkey::new_unique(),
        challenge_config: challenge_enabled.then(|| dpi::ChallengeConfig {
            resolver: Pubkey::new_unique(),
            min_operator_bond: 1,
            min_verifier_bond: 1,
            min_challenger_stake: 1,
            challenge_window_slots: 1,
            operator_response_timeout_slots: 1,
            challenger_reveal_timeout_slots: 1,
            payout_timelock_slots: 1,
            verifiers_per_commitment: 1,
            approval_threshold: 1,
            max_window_extensions: 1,
            match_penalty_bps: 1,
        }),
    }
    .encode()
    .unwrap();
    program_test.add_account(
        delegation_cluster,
        Account {
            lamports: Rent::default().minimum_balance(cluster_data.len()),
            data: cluster_data,
            owner: dpi::id(),
            executable: false,
            rent_epoch: 0,
        },
    );

    let surplus_vault = surplus_vault_pda(&delegation_cluster);
    let (_, surplus_vault_bump) = Pubkey::find_program_address(
        &[SURPLUS_VAULT_SEED, delegation_cluster.as_ref()],
        &dpi::id(),
    );
    let surplus_vault_data = SurplusVault {
        discriminator: SurplusVault::DISCRIMINATOR,
        bump: surplus_vault_bump,
        delegation_cluster,
    }
    .encode()
    .unwrap();
    program_test.add_account(
        surplus_vault,
        Account {
            lamports: Rent::default().minimum_balance(surplus_vault_data.len())
                + INITIAL_LAMPORTS
                - Rent::default().minimum_balance(INITIAL_DATA.len()),
            data: surplus_vault_data,
            owner: dpi::id(),
            executable: false,
            rent_epoch: 0,
        },
    );

    let state_data = DelegationState {
        discriminator: DelegationState::DISCRIMINATOR,
        bump: state_bump,
        delegated_account,
        delegation_cluster,
        original_owner,
        rent_payer: Pubkey::new_unique(),
        delegation_slot: 0,
        delegated_lamports: INITIAL_LAMPORTS,
        rent_reserve_lamports: Rent::default()
            .minimum_balance(INITIAL_DATA.len()),
        last_commit_seq: 0,
        undelegation_requester: undelegation_requester.value(),
    }
    .encode()
    .unwrap();
    let state_lamports = Rent::default().minimum_balance(state_data.len());
    program_test.add_account(
        forged_delegation_state,
        Account {
            lamports: state_lamports,
            data: state_data.clone(),
            owner: dpi::id(),
            executable: false,
            rent_epoch: 0,
        },
    );
    program_test.add_account(
        delegation_state,
        Account {
            lamports: state_lamports,
            data: state_data,
            owner: dpi::id(),
            executable: false,
            rent_epoch: 0,
        },
    );

    let (banks, payer, _) = program_test.start().await;
    CommitFinalizeTestContext {
        banks,
        payer,
        current_validator,
        delegated_account,
        delegation_state,
        forged_delegation_state,
        delegation_cluster,
    }
}

fn assert_custom_error(
    error: BanksClientError,
    expected: dpi::error::DlpError,
) {
    assert!(
        matches!(
            error,
            BanksClientError::TransactionError(
                TransactionError::InstructionError(
                    0,
                    InstructionError::Custom(code),
                ),
            ) if code == expected as u32
        ),
        "unexpected error: {error:?}"
    );
}
