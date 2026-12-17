use delegation_program::solana_program;
use delegation_program_interface as dpi;
use dpi::{
    diff::compute_diff,
    instruction::{
        close_buffer, commit_inline, commit_staged, resize_delegated_account,
        resize_delegated_account_instructions, write_buffer,
    },
    pda::{
        delegation_cluster_pda, delegation_state_pda, payload_buffer_pda,
        surplus_vault_pda, SURPLUS_VAULT_SEED,
    },
    CommitInlineArgs, CommitPayloadKind, CommitStagedArgs, DelegationCluster,
    DelegationState, PayloadBuffer, SurplusVault, UndelegationRequester,
    WriteBufferArgs,
};
use solana_program::{
    native_token::LAMPORTS_PER_SOL, pubkey::Pubkey, rent::Rent,
};
use solana_program_test::{BanksClient, BanksClientError, ProgramTest};
use solana_sdk::{
    account::Account,
    instruction::{Instruction, InstructionError},
    signature::{Keypair, Signer},
    transaction::{Transaction, TransactionError},
};
use solana_sdk_ids::system_program;
use wheels::layout::{Decodable, Encodable};

const INITIAL_LAMPORTS: u64 = LAMPORTS_PER_SOL;

struct CommitStagedTestContext {
    banks: BanksClient,
    payer: Keypair,
    current_validator: Keypair,
    delegated_account: Pubkey,
    delegation_state: Pubkey,
    delegation_cluster: Pubkey,
}

#[tokio::test]
async fn test_commit_staged_applies_large_chunked_payload() {
    let initial_data = b"initial data";
    let context = setup_test(initial_data).await;
    let target_len = 2 * pinocchio::account::MAX_PERMITTED_DATA_INCREASE + 17;
    let payload = (0..target_len)
        .map(|index| (index % u8::MAX as usize) as u8)
        .collect::<Vec<_>>();
    let surplus_vault = surplus_vault_pda(&context.delegation_cluster);
    let surplus_vault_lamports =
        context.banks.get_balance(surplus_vault).await.unwrap();
    let initial_rent = Rent::default().minimum_balance(initial_data.len());
    let target_rent = Rent::default().minimum_balance(target_len);

    upload_payload(&context, 1, &payload).await;

    let mut instructions = resize_delegated_account_instructions(
        context.current_validator.pubkey(),
        context.delegation_cluster,
        context.delegated_account,
        1,
        initial_data.len(),
        target_len as u32,
    )
    .unwrap();
    assert_eq!(instructions.len(), 3);
    instructions.push(finalize_instruction(
        &context,
        1,
        CommitPayloadKind::FullData,
    ));
    submit_instructions(&context, instructions).await.unwrap();

    let delegated_account = context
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
    let buffer_account = context
        .banks
        .get_account(payload_buffer_pda(
            &context.current_validator.pubkey(),
            &context.delegated_account.to_bytes(),
        ))
        .await
        .unwrap()
        .unwrap();

    assert_eq!(delegated_account.data, payload);
    assert_eq!(delegated_account.lamports, target_rent);
    assert_eq!(state.last_commit_seq(), 1);
    assert_eq!(state.delegated_lamports(), INITIAL_LAMPORTS);
    assert_eq!(state.rent_reserve_lamports(), target_rent);
    assert!(state.resize_args().is_none());
    assert_eq!(
        context.banks.get_balance(surplus_vault).await.unwrap(),
        surplus_vault_lamports - (target_rent - initial_rent)
    );
    assert!(PayloadBuffer::decode(&buffer_account.data)
        .unwrap()
        .finalized());

    submit_instructions(
        &context,
        vec![close_buffer(
            context.current_validator.pubkey(),
            context.delegated_account.to_bytes(),
            context.payer.pubkey(),
            1,
        )
        .unwrap()],
    )
    .await
    .unwrap();
    assert!(context
        .banks
        .get_account(payload_buffer_pda(
            &context.current_validator.pubkey(),
            &context.delegated_account.to_bytes(),
        ))
        .await
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn test_resize_delegated_account_synchronizes_each_growth_step() {
    let initial_data = b"initial data";
    let context = setup_test(initial_data).await;
    let growth_step = pinocchio::account::MAX_PERMITTED_DATA_INCREASE;
    let target_len = initial_data.len() + 2 * growth_step + 17;

    for (index, expected_len) in [
        initial_data.len() + growth_step,
        initial_data.len() + 2 * growth_step,
        target_len,
    ]
    .into_iter()
    .enumerate()
    {
        let resize = if index == 0 {
            resize_delegated_account(
                context.current_validator.pubkey(),
                context.delegation_cluster,
                context.delegated_account,
                Some(dpi::ResizeDelegatedAccountArgs {
                    commit_seq: 1,
                    target_data_len: target_len as u32,
                }),
            )
            .unwrap()
        } else {
            resize_delegated_account(
                context.current_validator.pubkey(),
                context.delegation_cluster,
                context.delegated_account,
                None,
            )
            .unwrap()
        };

        // Give each otherwise identical preparation transaction a unique
        // message so program-test executes every growth step.
        submit_instructions(
            &context,
            vec![
                solana_system_interface::instruction::transfer(
                    &context.payer.pubkey(),
                    &context.current_validator.pubkey(),
                    index as u64 + 1,
                ),
                resize,
            ],
        )
        .await
        .unwrap();

        let delegated_account = context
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
        let expected_rent = Rent::default().minimum_balance(expected_len);

        assert_eq!(delegated_account.data.len(), expected_len);
        assert_eq!(delegated_account.lamports, expected_rent);
        assert_eq!(state.rent_reserve_lamports(), expected_rent);
        let resize_args = state.resize_args().unwrap();
        assert_eq!(resize_args.commit_seq(), 1);
        assert_eq!(resize_args.target_data_len(), target_len as u32);
    }
}

#[tokio::test]
async fn test_resize_delegated_account_rejects_empty_first_step() {
    let initial_data = vec![7; 128];
    let context = setup_test(&initial_data).await;

    let result = submit_instructions(
        &context,
        vec![resize_delegated_account(
            context.current_validator.pubkey(),
            context.delegation_cluster,
            context.delegated_account,
            None,
        )
        .unwrap()],
    )
    .await;
    assert!(
        matches!(
            &result,
            Err(BanksClientError::TransactionError(
                TransactionError::InstructionError(
                    0,
                    InstructionError::InvalidInstructionData
                )
            ))
        ),
        "unexpected result: {result:?}"
    );

    let state_account = context
        .banks
        .get_account(context.delegation_state)
        .await
        .unwrap()
        .unwrap();
    assert!(DelegationState::decode(&state_account.data)
        .unwrap()
        .resize_args()
        .is_none());
}

#[tokio::test]
async fn test_commit_staged_rejects_intermediate_resize_length() {
    let initial_data = b"initial data";
    let context = setup_test(initial_data).await;
    let growth_step = pinocchio::account::MAX_PERMITTED_DATA_INCREASE;
    let intermediate_len = initial_data.len() + growth_step;
    let target_len = intermediate_len + growth_step + 17;
    let intermediate_state = vec![9; intermediate_len];

    upload_payload(&context, 1, &intermediate_state).await;
    submit_instructions(
        &context,
        vec![resize_delegated_account(
            context.current_validator.pubkey(),
            context.delegation_cluster,
            context.delegated_account,
            Some(dpi::ResizeDelegatedAccountArgs {
                commit_seq: 1,
                target_data_len: target_len as u32,
            }),
        )
        .unwrap()],
    )
    .await
    .unwrap();

    let result = submit_instructions(
        &context,
        vec![finalize_instruction(
            &context,
            1,
            CommitPayloadKind::FullData,
        )],
    )
    .await;
    assert!(
        matches!(
            &result,
            Err(BanksClientError::TransactionError(
                TransactionError::InstructionError(
                    0,
                    InstructionError::Custom(code)
                )
            )) if *code == dpi::error::DlpError::InvalidDelegatedState as u32
        ),
        "unexpected result: {result:?}"
    );

    let state_account = context
        .banks
        .get_account(context.delegation_state)
        .await
        .unwrap()
        .unwrap();
    let state = DelegationState::decode(&state_account.data).unwrap();
    let resize_args = state.resize_args().unwrap();
    assert_eq!(state.last_commit_seq(), 0);
    assert_eq!(resize_args.commit_seq(), 1);
    assert_eq!(resize_args.target_data_len(), target_len as u32);
}

#[tokio::test]
async fn test_resize_delegated_account_shrinks_and_preserves_direct_top_up() {
    let initial_data = vec![7; 128];
    let context = setup_test(&initial_data).await;
    let target_len = 16;
    let direct_top_up = 1_000;
    let initial_rent = Rent::default().minimum_balance(initial_data.len());
    let target_rent = Rent::default().minimum_balance(target_len);
    let surplus_vault = surplus_vault_pda(&context.delegation_cluster);
    let initial_vault_lamports =
        context.banks.get_balance(surplus_vault).await.unwrap();

    let top_up = solana_system_interface::instruction::transfer(
        &context.payer.pubkey(),
        &context.delegated_account,
        direct_top_up,
    );
    let resize = resize_delegated_account(
        context.current_validator.pubkey(),
        context.delegation_cluster,
        context.delegated_account,
        Some(dpi::ResizeDelegatedAccountArgs {
            commit_seq: 1,
            target_data_len: target_len as u32,
        }),
    )
    .unwrap();
    submit_instructions(&context, vec![top_up, resize])
        .await
        .unwrap();

    let delegated_account = context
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

    assert_eq!(delegated_account.data, initial_data[..target_len]);
    assert_eq!(delegated_account.lamports, target_rent + direct_top_up);
    assert_eq!(state.rent_reserve_lamports(), target_rent);
    assert_eq!(state.delegated_lamports(), INITIAL_LAMPORTS);
    let resize_args = state.resize_args().unwrap();
    assert_eq!(resize_args.commit_seq(), 1);
    assert_eq!(resize_args.target_data_len(), target_len as u32);
    assert_eq!(
        context.banks.get_balance(surplus_vault).await.unwrap(),
        initial_vault_lamports + initial_rent - target_rent
    );
}

#[tokio::test]
async fn test_resize_delegated_account_rejects_new_target_for_same_commit() {
    let initial_data = vec![7; 128];
    let context = setup_test(&initial_data).await;
    let target_len = 16;
    let target_rent = Rent::default().minimum_balance(target_len);
    let surplus_vault = surplus_vault_pda(&context.delegation_cluster);

    submit_instructions(
        &context,
        vec![resize_delegated_account(
            context.current_validator.pubkey(),
            context.delegation_cluster,
            context.delegated_account,
            Some(dpi::ResizeDelegatedAccountArgs {
                commit_seq: 1,
                target_data_len: target_len as u32,
            }),
        )
        .unwrap()],
    )
    .await
    .unwrap();
    let vault_lamports =
        context.banks.get_balance(surplus_vault).await.unwrap();

    let result = submit_instructions(
        &context,
        vec![resize_delegated_account(
            context.current_validator.pubkey(),
            context.delegation_cluster,
            context.delegated_account,
            Some(dpi::ResizeDelegatedAccountArgs {
                commit_seq: 1,
                target_data_len: initial_data.len() as u32,
            }),
        )
        .unwrap()],
    )
    .await;
    assert!(
        matches!(
            &result,
            Err(BanksClientError::TransactionError(
                TransactionError::InstructionError(
                    0,
                    InstructionError::InvalidInstructionData
                )
            ))
        ),
        "unexpected result: {result:?}"
    );

    let delegated_account = context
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

    assert_eq!(delegated_account.data, initial_data[..target_len]);
    assert_eq!(delegated_account.lamports, target_rent);
    assert_eq!(state.rent_reserve_lamports(), target_rent);
    let resize_args = state.resize_args().unwrap();
    assert_eq!(resize_args.commit_seq(), 1);
    assert_eq!(resize_args.target_data_len(), target_len as u32);
    assert_eq!(
        context.banks.get_balance(surplus_vault).await.unwrap(),
        vault_lamports
    );
}

#[tokio::test]
async fn test_resize_delegated_account_rejects_after_undelegation_commit() {
    let initial_data = vec![7; 128];
    let context = setup_test(&initial_data).await;
    let surplus_vault = surplus_vault_pda(&context.delegation_cluster);
    let initial_rent = Rent::default().minimum_balance(initial_data.len());
    let initial_vault_lamports =
        context.banks.get_balance(surplus_vault).await.unwrap();

    submit_instructions(
        &context,
        vec![commit_inline(
            context.current_validator.pubkey(),
            context.delegation_cluster,
            context.delegated_account,
            CommitInlineArgs {
                commit_seq: 1,
                allow_undelegation: true,
                payload_kind: CommitPayloadKind::FullData.value(),
                payload: initial_data.clone(),
            },
        )
        .unwrap()],
    )
    .await
    .unwrap();

    let result = submit_instructions(
        &context,
        vec![resize_delegated_account(
            context.current_validator.pubkey(),
            context.delegation_cluster,
            context.delegated_account,
            Some(dpi::ResizeDelegatedAccountArgs {
                commit_seq: 2,
                target_data_len: 16,
            }),
        )
        .unwrap()],
    )
    .await;
    assert!(
        matches!(
            &result,
            Err(BanksClientError::TransactionError(
                TransactionError::InstructionError(
                    0,
                    InstructionError::Custom(code)
                )
            )) if *code == dpi::error::DlpError::AlreadyUndelegated as u32
        ),
        "unexpected result: {result:?}"
    );

    let delegated_account = context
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

    assert_eq!(delegated_account.data, initial_data);
    assert_eq!(delegated_account.lamports, initial_rent);
    assert_eq!(state.last_commit_seq(), 1);
    assert_eq!(state.rent_reserve_lamports(), initial_rent);
    assert_eq!(
        state.undelegation_requester(),
        UndelegationRequester::Validator.value()
    );
    assert_eq!(
        context.banks.get_balance(surplus_vault).await.unwrap(),
        initial_vault_lamports
    );
}

#[tokio::test]
async fn test_commit_staged_applies_aligned_diff() {
    let initial_data = b"the original account state";
    let context = setup_test(initial_data).await;
    let changed_data = b"the changed account state!";
    let diff = compute_diff(initial_data, changed_data).to_vec();

    upload_payload(&context, 1, &diff).await;
    submit_instructions(
        &context,
        vec![finalize_instruction(&context, 1, CommitPayloadKind::Diff)],
    )
    .await
    .unwrap();

    let delegated_account = context
        .banks
        .get_account(context.delegated_account)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(delegated_account.data, changed_data);
}

#[tokio::test]
async fn test_commit_staged_rejects_incomplete_upload() {
    let context = setup_test(b"initial data").await;
    let payload = b"incomplete buffered state";
    let instruction = write_buffer(
        context.payer.pubkey(),
        context.current_validator.pubkey(),
        WriteBufferArgs {
            buffer_id: context.delegated_account.to_bytes(),
            generation: 1,
            total_len: payload.len() as u32,
            offset: 0,
            chunk: payload[..8].to_vec(),
        },
    );
    submit_instructions(&context, vec![instruction])
        .await
        .unwrap();

    assert!(submit_instructions(
        &context,
        vec![finalize_instruction(
            &context,
            1,
            CommitPayloadKind::FullData,
        )],
    )
    .await
    .is_err());

    let state_account = context
        .banks
        .get_account(context.delegation_state)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        DelegationState::decode(&state_account.data)
            .unwrap()
            .last_commit_seq(),
        0
    );
}

fn finalize_instruction(
    context: &CommitStagedTestContext,
    commit_seq: u32,
    payload_kind: CommitPayloadKind,
) -> Instruction {
    commit_staged(
        context.current_validator.pubkey(),
        context.delegation_cluster,
        context.delegated_account,
        payload_buffer_pda(
            &context.current_validator.pubkey(),
            &context.delegated_account.to_bytes(),
        ),
        CommitStagedArgs {
            commit_seq,
            payload_generation: commit_seq as u64,
            allow_undelegation: false,
            payload_kind: payload_kind.value(),
        },
    )
    .unwrap()
}

async fn upload_payload(
    context: &CommitStagedTestContext,
    commit_seq: u32,
    payload: &[u8],
) {
    let mut offset = 0;
    while offset < payload.len() {
        let end = (offset + 512).min(payload.len());
        let instruction = write_buffer(
            context.payer.pubkey(),
            context.current_validator.pubkey(),
            WriteBufferArgs {
                buffer_id: context.delegated_account.to_bytes(),
                generation: commit_seq as u64,
                total_len: payload.len() as u32,
                offset: offset as u32,
                chunk: payload[offset..end].to_vec(),
            },
        );
        let tx = Transaction::new_signed_with_payer(
            &[instruction],
            Some(&context.payer.pubkey()),
            &[&context.payer, &context.current_validator],
            context.banks.get_latest_blockhash().await.unwrap(),
        );
        context.banks.process_transaction(tx).await.unwrap();
        offset = end;
    }
}

async fn submit_instructions(
    context: &CommitStagedTestContext,
    instructions: Vec<Instruction>,
) -> Result<(), solana_program_test::BanksClientError> {
    let tx = Transaction::new_signed_with_payer(
        &instructions,
        Some(&context.payer.pubkey()),
        &[&context.payer, &context.current_validator],
        context.banks.get_latest_blockhash().await.unwrap(),
    );
    context.banks.process_transaction(tx).await
}

async fn setup_test(initial_data: &[u8]) -> CommitStagedTestContext {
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
            lamports: Rent::default().minimum_balance(initial_data.len()),
            data: initial_data.to_vec(),
            owner: dpi::id(),
            executable: false,
            rent_epoch: 0,
        },
    );

    let surplus_vault = surplus_vault_pda(&delegation_cluster);
    let cluster_data = DelegationCluster {
        discriminator: DelegationCluster::DISCRIMINATOR,
        bump: cluster_bump,
        cluster_id,
        config_authority: Pubkey::new_unique(),
        validator_rotation_authority: Pubkey::new_unique(),
        current_validator: current_validator.pubkey(),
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

    let (_, surplus_vault_bump) = Pubkey::find_program_address(
        &[SURPLUS_VAULT_SEED, delegation_cluster.as_ref()],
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
            lamports: 10 * LAMPORTS_PER_SOL,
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
            .minimum_balance(initial_data.len()),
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

    let (banks, payer, _) = program_test.start().await;
    CommitStagedTestContext {
        banks,
        payer,
        current_validator,
        delegated_account,
        delegation_state,
        delegation_cluster,
    }
}
