use delegation_program::solana_program;
use delegation_program_interface as dpi;
use dpi::{
    diff::compute_diff,
    instruction::{
        commit_many_inline, commit_many_staged, write_buffer, CommitManyEntry,
    },
    pda::{
        delegation_cluster_pda, delegation_state_pda, payload_buffer_pda,
        surplus_vault_pda, SURPLUS_VAULT_SEED,
    },
    CommitPayloadKind, DelegationCluster, DelegationState, SurplusVault,
    UndelegationRequester, WriteBufferArgs,
};
use solana_program::{
    native_token::LAMPORTS_PER_SOL, pubkey::Pubkey, rent::Rent,
};
use solana_program_test::{BanksClient, ProgramTest};
use solana_sdk::{
    account::Account,
    instruction::{Instruction, InstructionError},
    signature::{Keypair, Signer},
    transaction::{Transaction, TransactionError},
};
use solana_sdk_ids::system_program;
use wheels::layout::{Decodable, Encodable};

struct DelegatedEntry {
    account: Pubkey,
    state: Pubkey,
    initial_data: Vec<u8>,
}

struct CommitManyTestContext {
    banks: BanksClient,
    payer: Keypair,
    validator: Keypair,
    cluster: Pubkey,
    entries: Vec<DelegatedEntry>,
}

#[tokio::test]
async fn test_commit_many_inline_applies_full_data_and_diff() {
    let context = setup_test(2).await;
    let first_data = vec![11; context.entries[0].initial_data.len()];
    let second_data = vec![22; context.entries[1].initial_data.len()];
    let second_diff =
        compute_diff(&context.entries[1].initial_data, &second_data).to_vec();
    let entries = [
        CommitManyEntry {
            delegated_account: context.entries[0].account,
            commit_seq: 1,
            allow_undelegation: false,
            payload_kind: CommitPayloadKind::FullData,
            payload: &first_data,
        },
        CommitManyEntry {
            delegated_account: context.entries[1].account,
            commit_seq: 1,
            allow_undelegation: true,
            payload_kind: CommitPayloadKind::Diff,
            payload: &second_diff,
        },
    ];

    submit(
        &context,
        vec![commit_many_inline(
            context.validator.pubkey(),
            context.cluster,
            &entries,
        )
        .unwrap()],
    )
    .await;

    assert_entry(&context, 0, &first_data, 1, false).await;
    assert_entry(&context, 1, &second_data, 1, true).await;
}

#[tokio::test]
async fn test_commit_many_staged_applies_shared_payload_buffer() {
    let context = setup_test(2).await;
    let first_data = vec![33; context.entries[0].initial_data.len()];
    let second_data = vec![44; context.entries[1].initial_data.len()];
    let entries = [
        CommitManyEntry {
            delegated_account: context.entries[0].account,
            commit_seq: 1,
            allow_undelegation: false,
            payload_kind: CommitPayloadKind::FullData,
            payload: &first_data,
        },
        CommitManyEntry {
            delegated_account: context.entries[1].account,
            commit_seq: 1,
            allow_undelegation: false,
            payload_kind: CommitPayloadKind::FullData,
            payload: &second_data,
        },
    ];
    let buffer_id = [7; 32];
    let payload_buffer =
        payload_buffer_pda(&context.validator.pubkey(), &buffer_id);
    let commit = commit_many_staged(
        context.validator.pubkey(),
        context.cluster,
        payload_buffer,
        1,
        &entries,
    )
    .unwrap();

    submit(
        &context,
        vec![write_buffer(
            context.payer.pubkey(),
            context.validator.pubkey(),
            WriteBufferArgs {
                buffer_id,
                generation: 1,
                total_len: commit.payload.len() as u32,
                offset: 0,
                chunk: commit.payload,
            },
        )],
    )
    .await;
    submit(&context, vec![commit.instruction]).await;

    assert_entry(&context, 0, &first_data, 1, false).await;
    assert_entry(&context, 1, &second_data, 1, false).await;
}

#[tokio::test]
async fn test_commit_many_rejects_invalid_cluster_accounts() {
    let context = setup_test(1).await;
    let entry = &context.entries[0];
    let entries = [CommitManyEntry {
        delegated_account: entry.account,
        commit_seq: 1,
        allow_undelegation: false,
        payload_kind: CommitPayloadKind::FullData,
        payload: &entry.initial_data,
    }];
    let validator = context.validator.pubkey();
    for (cluster, expected_error) in [
        (validator, InstructionError::InvalidAccountOwner),
        (
            surplus_vault_pda(&context.cluster),
            InstructionError::Custom(
                wheels::DataLayoutError::InvalidDataLength as u32,
            ),
        ),
    ] {
        let instruction =
            commit_many_inline(validator, cluster, &entries).unwrap();
        let transaction = Transaction::new_signed_with_payer(
            &[instruction],
            Some(&context.payer.pubkey()),
            &[&context.payer, &context.validator],
            context.banks.get_latest_blockhash().await.unwrap(),
        );
        let error = context
            .banks
            .process_transaction(transaction)
            .await
            .unwrap_err();
        assert_eq!(
            error.unwrap(),
            TransactionError::InstructionError(0, expected_error)
        );
    }
}

async fn assert_entry(
    context: &CommitManyTestContext,
    index: usize,
    expected_data: &[u8],
    expected_commit_seq: u32,
    undelegation_requested: bool,
) {
    let entry = &context.entries[index];
    let account = context
        .banks
        .get_account(entry.account)
        .await
        .unwrap()
        .unwrap();
    let state_account = context
        .banks
        .get_account(entry.state)
        .await
        .unwrap()
        .unwrap();
    let state = DelegationState::decode(&state_account.data).unwrap();

    assert_eq!(account.data, expected_data);
    assert_eq!(state.last_commit_seq(), expected_commit_seq);
    assert_eq!(
        state.undelegation_requester(),
        if undelegation_requested {
            UndelegationRequester::Validator.value()
        } else {
            UndelegationRequester::None.value()
        }
    );
}

async fn submit(
    context: &CommitManyTestContext,
    instructions: Vec<Instruction>,
) {
    let transaction = Transaction::new_signed_with_payer(
        &instructions,
        Some(&context.payer.pubkey()),
        &[&context.payer, &context.validator],
        context.banks.get_latest_blockhash().await.unwrap(),
    );
    context
        .banks
        .process_transaction(transaction)
        .await
        .unwrap();
}

async fn setup_test(entry_count: usize) -> CommitManyTestContext {
    let mut program_test = ProgramTest::default();
    program_test.prefer_bpf(true);
    program_test.add_program("delegation_program", dpi::ID, None);

    let validator = Keypair::new();
    let cluster_id = Pubkey::new_unique();
    let cluster = delegation_cluster_pda(&cluster_id);
    let (_, cluster_bump) = Pubkey::find_program_address(
        &[dpi::pda::DELEGATION_CLUSTER_SEED, cluster_id.as_ref()],
        &dpi::id(),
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

    let surplus_vault = surplus_vault_pda(&cluster);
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
        cluster,
        Account {
            lamports: Rent::default().minimum_balance(cluster_data.len()),
            data: cluster_data,
            owner: dpi::id(),
            executable: false,
            rent_epoch: 0,
        },
    );
    let (_, surplus_vault_bump) = Pubkey::find_program_address(
        &[SURPLUS_VAULT_SEED, cluster.as_ref()],
        &dpi::id(),
    );
    let surplus_vault_data = SurplusVault {
        discriminator: SurplusVault::DISCRIMINATOR,
        bump: surplus_vault_bump,
    }
    .encode()
    .unwrap();
    program_test.add_account(
        surplus_vault,
        Account {
            lamports: Rent::default().minimum_balance(surplus_vault_data.len()),
            data: surplus_vault_data,
            owner: dpi::id(),
            executable: false,
            rent_epoch: 0,
        },
    );

    let entries = (0..entry_count)
        .map(|index| {
            let account = Pubkey::new_unique();
            let state = delegation_state_pda(&account);
            let initial_data = format!("initial state {index:02}").into_bytes();
            let (_, state_bump) = Pubkey::find_program_address(
                &[dpi::pda::DELEGATION_STATE_SEED, account.as_ref()],
                &dpi::id(),
            );
            program_test.add_account(
                account,
                Account {
                    lamports: Rent::default()
                        .minimum_balance(initial_data.len()),
                    data: initial_data.clone(),
                    owner: dpi::id(),
                    executable: false,
                    rent_epoch: 0,
                },
            );
            let state_data = DelegationState {
                discriminator: DelegationState::DISCRIMINATOR,
                bump: state_bump,
                delegated_account: account,
                delegation_cluster: cluster,
                original_owner: Pubkey::new_unique(),
                rent_payer: Pubkey::new_unique(),
                delegation_slot: 0,
                delegated_lamports: LAMPORTS_PER_SOL,
                rent_reserve_lamports: Rent::default()
                    .minimum_balance(initial_data.len()),
                last_commit_seq: 0,
                undelegation_requester: UndelegationRequester::None.value(),
                finalized_lamports: None,
                resize_args: None,
            }
            .encode()
            .unwrap();
            program_test.add_account(
                state,
                Account {
                    lamports: Rent::default().minimum_balance(state_data.len()),
                    data: state_data,
                    owner: dpi::id(),
                    executable: false,
                    rent_epoch: 0,
                },
            );

            DelegatedEntry {
                account,
                state,
                initial_data,
            }
        })
        .collect();

    let (banks, payer, _) = program_test.start().await;
    CommitManyTestContext {
        banks,
        payer,
        validator,
        cluster,
        entries,
    }
}
