use delegation_program::solana_program;
use delegation_program_interface as dpi;
use dpi::{
    instruction::{commit_inline, undelegate},
    pda::{
        delegation_cluster_pda, delegation_state_pda, surplus_vault_pda,
        DELEGATION_CLUSTER_SEED, DELEGATION_STATE_SEED, SURPLUS_VAULT_SEED,
    },
    CommitInlineArgs, CommitPayloadKind, DelegationCluster, DelegationState,
    SurplusVault, UndelegateArgs, UndelegationRequester,
};
use solana_program::{
    native_token::LAMPORTS_PER_SOL, pubkey::Pubkey, rent::Rent,
};
use solana_program_test::{BanksClient, BanksClientError, ProgramTest};
use solana_sdk::{
    account::Account,
    instruction::InstructionError,
    signature::{Keypair, Signer},
    transaction::{Transaction, TransactionError},
};
use solana_sdk_ids::system_program;
use wheels::layout::Encodable;

const TRANSFER_LAMPORTS: u64 = LAMPORTS_PER_SOL;

struct PooledTransferTestContext {
    banks: BanksClient,
    payer: Keypair,
    validator: Keypair,
    delegation_cluster: Pubkey,
    surplus_vault: Pubkey,
    rent_payer: Pubkey,
    accounts: [Pubkey; 3],
}

#[tokio::test]
async fn test_out_of_order_commits_release_pooled_surplus_once() {
    let context = setup_pooled_transfer_test().await;
    let account_rent = Rent::default().minimum_balance(0);
    let vault_lamports = context
        .banks
        .get_balance(context.surplus_vault)
        .await
        .unwrap();
    let validator_lamports = context
        .banks
        .get_balance(context.validator.pubkey())
        .await
        .unwrap();

    // Model A -> B -> C in the ER. C's final credit reaches base first, while
    // B remains delegated and commits both its earlier credit and later debit.
    submit_commit(&context, context.accounts[2], 1, true)
        .await
        .unwrap();
    submit_commit(&context, context.accounts[1], 1, false)
        .await
        .unwrap();
    submit_commit(&context, context.accounts[1], 2, false)
        .await
        .unwrap();
    submit_commit(&context, context.accounts[0], 1, false)
        .await
        .unwrap();

    for delegated_account in context.accounts {
        assert_eq!(
            context.banks.get_balance(delegated_account).await.unwrap(),
            account_rent
        );
    }
    assert_eq!(
        context
            .banks
            .get_balance(context.surplus_vault)
            .await
            .unwrap(),
        vault_lamports
    );
    assert_eq!(
        context
            .banks
            .get_balance(context.validator.pubkey())
            .await
            .unwrap(),
        validator_lamports
    );

    {
        let stale_commit = commit_inline(
            context.validator.pubkey(),
            context.delegation_cluster,
            context.accounts[1],
            CommitInlineArgs {
                commit_seq: 1,
                allow_undelegation: false,
                payload_kind: CommitPayloadKind::FullData.value(),
                payload: vec![],
            },
        )
        .unwrap();
        // Keep the stale commit unchanged and at index zero. This transfer
        // makes the transaction signature unique and never executes because
        // the stale commit fails first.
        let marker = solana_system_interface::instruction::transfer(
            &context.payer.pubkey(),
            &context.validator.pubkey(),
            1,
        );
        let transaction = Transaction::new_signed_with_payer(
            &[stale_commit, marker],
            Some(&context.payer.pubkey()),
            &[&context.payer, &context.validator],
            context.banks.get_latest_blockhash().await.unwrap(),
        );

        assert_custom_error(
            context
                .banks
                .process_transaction(transaction)
                .await
                .unwrap_err(),
            dpi::error::DlpError::NonceOutOfOrder,
        );
    }

    submit_undelegate(
        &context,
        context.accounts[2],
        account_rent + TRANSFER_LAMPORTS,
    )
    .await
    .unwrap();
    assert_eq!(
        context
            .banks
            .get_balance(context.accounts[2])
            .await
            .unwrap(),
        account_rent + TRANSFER_LAMPORTS
    );
    assert_eq!(
        context
            .banks
            .get_balance(context.surplus_vault)
            .await
            .unwrap(),
        vault_lamports - TRANSFER_LAMPORTS
    );
    assert!(context
        .banks
        .get_account(delegation_state_pda(&context.accounts[2]))
        .await
        .unwrap()
        .is_none());
    assert!(submit_repeated_undelegate(
        &context,
        context.accounts[2],
        account_rent + TRANSFER_LAMPORTS,
    )
    .await
    .is_err());
}

async fn submit_commit(
    context: &PooledTransferTestContext,
    delegated_account: Pubkey,
    commit_seq: u32,
    allow_undelegation: bool,
) -> Result<(), BanksClientError> {
    let instruction = commit_inline(
        context.validator.pubkey(),
        context.delegation_cluster,
        delegated_account,
        CommitInlineArgs {
            commit_seq,
            allow_undelegation,
            payload_kind: CommitPayloadKind::FullData.value(),
            payload: vec![],
        },
    )
    .unwrap();
    let transaction = Transaction::new_signed_with_payer(
        &[instruction],
        Some(&context.payer.pubkey()),
        &[&context.payer, &context.validator],
        context.banks.get_latest_blockhash().await.unwrap(),
    );
    context.banks.process_transaction(transaction).await
}

async fn submit_undelegate(
    context: &PooledTransferTestContext,
    delegated_account: Pubkey,
    settlement_lamports: u64,
) -> Result<(), BanksClientError> {
    let instruction = undelegate(
        context.validator.pubkey(),
        delegated_account,
        system_program::id(),
        context.delegation_cluster,
        context.rent_payer,
        None,
        UndelegateArgs {
            settlement_lamports,
            payload_generation: None,
        },
    )
    .unwrap();
    let transaction = Transaction::new_signed_with_payer(
        &[instruction],
        Some(&context.payer.pubkey()),
        &[&context.payer, &context.validator],
        context.banks.get_latest_blockhash().await.unwrap(),
    );
    context.banks.process_transaction(transaction).await
}

async fn submit_repeated_undelegate(
    context: &PooledTransferTestContext,
    delegated_account: Pubkey,
    settlement_lamports: u64,
) -> Result<(), BanksClientError> {
    let undelegate = undelegate(
        context.validator.pubkey(),
        delegated_account,
        system_program::id(),
        context.delegation_cluster,
        context.rent_payer,
        None,
        UndelegateArgs {
            settlement_lamports,
            payload_generation: None,
        },
    )
    .unwrap();
    // Change the message so program-test does not treat this as the already
    // processed first transaction with the same recent blockhash.
    let marker = solana_system_interface::instruction::transfer(
        &context.payer.pubkey(),
        &context.rent_payer,
        1,
    );
    let transaction = Transaction::new_signed_with_payer(
        &[marker, undelegate],
        Some(&context.payer.pubkey()),
        &[&context.payer, &context.validator],
        context.banks.get_latest_blockhash().await.unwrap(),
    );
    context.banks.process_transaction(transaction).await
}

async fn setup_pooled_transfer_test() -> PooledTransferTestContext {
    let mut program_test = ProgramTest::default();
    program_test.prefer_bpf(true);
    program_test.add_program("delegation_program", dpi::ID, None);

    let validator = Keypair::new();
    let rent_payer = Pubkey::new_unique();
    let cluster_id = Pubkey::new_unique();
    let delegation_cluster = delegation_cluster_pda(&cluster_id);
    let (_, cluster_bump) = Pubkey::find_program_address(
        &[DELEGATION_CLUSTER_SEED, cluster_id.as_ref()],
        &dpi::id(),
    );
    let surplus_vault = surplus_vault_pda(&delegation_cluster);
    let cluster_data = DelegationCluster {
        discriminator: DelegationCluster::DISCRIMINATOR,
        bump: cluster_bump,
        cluster_id,
        config_authority: Pubkey::new_unique(),
        validator_rotation_authority: Pubkey::new_unique(),
        current_validator: validator.pubkey(),
        paused: false,
        protocol_fee_vault: Pubkey::new_unique(),
        surplus_vault,
        challenge_config: None,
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

    let (_, vault_bump) = Pubkey::find_program_address(
        &[SURPLUS_VAULT_SEED, delegation_cluster.as_ref()],
        &dpi::id(),
    );
    let vault_data = SurplusVault {
        discriminator: SurplusVault::DISCRIMINATOR,
        bump: vault_bump,
    }
    .encode()
    .unwrap();
    program_test.add_account(
        surplus_vault,
        Account {
            lamports: Rent::default().minimum_balance(vault_data.len())
                + TRANSFER_LAMPORTS,
            data: vault_data,
            owner: dpi::id(),
            executable: false,
            rent_epoch: 0,
        },
    );
    program_test.add_account(
        validator.pubkey(),
        Account {
            lamports: 10 * LAMPORTS_PER_SOL,
            data: vec![],
            owner: system_program::id(),
            executable: false,
            rent_epoch: 0,
        },
    );
    program_test.add_account(
        rent_payer,
        Account {
            lamports: LAMPORTS_PER_SOL,
            data: vec![],
            owner: system_program::id(),
            executable: false,
            rent_epoch: 0,
        },
    );

    let accounts = [
        Pubkey::new_unique(),
        Pubkey::new_unique(),
        Pubkey::new_unique(),
    ];
    let account_rent = Rent::default().minimum_balance(0);
    for (index, delegated_account) in accounts.iter().enumerate() {
        program_test.add_account(
            *delegated_account,
            Account {
                lamports: account_rent,
                data: vec![],
                owner: dpi::id(),
                executable: false,
                rent_epoch: 0,
            },
        );

        let delegation_state = delegation_state_pda(delegated_account);
        let (_, state_bump) = Pubkey::find_program_address(
            &[DELEGATION_STATE_SEED, delegated_account.as_ref()],
            &dpi::id(),
        );
        let state_data = DelegationState {
            discriminator: DelegationState::DISCRIMINATOR,
            bump: state_bump,
            delegated_account: *delegated_account,
            delegation_cluster,
            original_owner: system_program::id(),
            rent_payer,
            delegation_slot: 0,
            delegated_lamports: if index == 0 {
                account_rent + TRANSFER_LAMPORTS
            } else {
                account_rent
            },
            rent_reserve_lamports: account_rent,
            last_commit_seq: 0,
            undelegation_requester: UndelegationRequester::None.value(),
            finalized_lamports: None,
            resize_args: None,
        }
        .encode()
        .unwrap();
        program_test.add_account(
            delegation_state,
            Account {
                lamports: Rent::default().minimum_balance(state_data.len()),
                data: state_data,
                owner: dpi::id(),
                executable: false,
                rent_epoch: 0,
            },
        );
    }

    let (banks, payer, _) = program_test.start().await;
    PooledTransferTestContext {
        banks,
        payer,
        validator,
        delegation_cluster,
        surplus_vault,
        rent_payer,
        accounts,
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
