use delegation_program::solana_program;
use delegation_program_interface as dpi;
use dpi::{
    consts::RETURN_DELEGATED_ACCOUNT_DISCRIMINATOR,
    instruction::{undelegate, write_buffer},
    pda::{
        delegation_cluster_pda, delegation_state_pda,
        delegation_state_pda_from_bump, payload_buffer_pda, surplus_vault_pda,
        SURPLUS_VAULT_SEED,
    },
    DelegationCluster, DelegationState, SurplusVault, UndelegationRequester,
    WriteBufferArgs,
};
use solana_program::{
    account_info::{next_account_info, AccountInfo},
    entrypoint::ProgramResult,
    native_token::LAMPORTS_PER_SOL,
    program_error::ProgramError,
    pubkey::Pubkey,
    rent::Rent,
};
use solana_program_test::{
    processor, BanksClient, BanksClientError, ProgramTest,
};
use solana_sdk::{
    account::Account,
    instruction::InstructionError,
    signature::{Keypair, Signer},
    transaction::{Transaction, TransactionError},
};
use solana_sdk_ids::system_program;
use wheels::layout::Encodable;

mod fixtures;

const OWNER_PROGRAM_ID: Pubkey =
    solana_sdk::pubkey!("8qbHbw2BbbTHBW1sbeqakYXV7xPC7rULpRvbi3L6jUjL");
const TRUNCATING_OWNER_ID: Pubkey = Pubkey::new_from_array([3; 32]);
const ACCOUNT_DATA: &[u8] = b"finalized account state";
const ACCOUNT_SEED: &[u8] = b"undelegate-account-test";
const ACCOUNT_LAMPORTS: u64 = LAMPORTS_PER_SOL;
const DIRECT_BASE_TOP_UP: u64 = 10_000;

struct UndelegateTestContext {
    banks: BanksClient,
    payer: Keypair,
    current_validator: Keypair,
    buffer_rent_payer: Keypair,
    delegated_account: Pubkey,
    delegation_state: Pubkey,
    delegation_cluster: Pubkey,
    delegation_rent_payer: Pubkey,
    original_owner: Pubkey,
    settlement_lamports: u64,
    state_rent: u64,
}

#[tokio::test]
async fn test_undelegate_assigns_account_without_recreating_it() {
    let context = setup_undelegate_test(
        ACCOUNT_DATA.to_vec(),
        OWNER_PROGRAM_ID,
        UndelegationRequester::Validator,
        true,
    )
    .await;
    let validator_lamports_before = context
        .banks
        .get_account(context.current_validator.pubkey())
        .await
        .unwrap()
        .unwrap()
        .lamports;
    let rent_payer_lamports_before = context
        .banks
        .get_account(context.delegation_rent_payer)
        .await
        .unwrap()
        .unwrap()
        .lamports;

    submit_undelegate(&context, &context.current_validator)
        .await
        .unwrap();

    let delegated_account = context
        .banks
        .get_account(context.delegated_account)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(delegated_account.owner, OWNER_PROGRAM_ID);
    assert_eq!(delegated_account.data, ACCOUNT_DATA);
    assert_eq!(delegated_account.lamports, ACCOUNT_LAMPORTS);
    assert!(context
        .banks
        .get_account(context.delegation_state)
        .await
        .unwrap()
        .is_none());
    assert_eq!(
        context
            .banks
            .get_account(context.current_validator.pubkey())
            .await
            .unwrap()
            .unwrap()
            .lamports,
        validator_lamports_before
    );
    assert_eq!(
        context
            .banks
            .get_account(context.delegation_rent_payer)
            .await
            .unwrap()
            .unwrap()
            .lamports,
        rent_payer_lamports_before + context.state_rent
    );
}

#[tokio::test]
async fn test_undelegate_empty_system_account_without_callback() {
    let finalized_lamports = ACCOUNT_LAMPORTS - 1_000;
    let context = setup_undelegate_test_with_balances(
        vec![],
        system_program::id(),
        UndelegationRequester::Validator,
        false,
        ACCOUNT_LAMPORTS,
        0,
        Some(finalized_lamports),
    )
    .await;

    submit_undelegate(&context, &context.current_validator)
        .await
        .unwrap();

    let delegated_account = context
        .banks
        .get_account(context.delegated_account)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(delegated_account.owner, system_program::id());
    assert!(delegated_account.data.is_empty());
    assert_eq!(delegated_account.lamports, finalized_lamports);
}

#[tokio::test]
async fn test_undelegate_preserves_direct_base_top_up() {
    let context = setup_undelegate_test_with_balances(
        ACCOUNT_DATA.to_vec(),
        OWNER_PROGRAM_ID,
        UndelegationRequester::Validator,
        false,
        ACCOUNT_LAMPORTS,
        DIRECT_BASE_TOP_UP,
        None,
    )
    .await;

    submit_undelegate(&context, &context.current_validator)
        .await
        .unwrap();

    assert_eq!(
        context
            .banks
            .get_account(context.delegated_account)
            .await
            .unwrap()
            .unwrap()
            .lamports,
        ACCOUNT_LAMPORTS + DIRECT_BASE_TOP_UP
    );
}

#[tokio::test]
async fn test_undelegate_zero_surplus_round_trip() {
    let account_rent = Rent::default().minimum_balance(ACCOUNT_DATA.len());
    let context = setup_undelegate_test_with_balances(
        ACCOUNT_DATA.to_vec(),
        OWNER_PROGRAM_ID,
        UndelegationRequester::Validator,
        false,
        account_rent,
        0,
        None,
    )
    .await;
    let surplus_vault = surplus_vault_pda(&context.delegation_cluster);
    let vault_lamports =
        context.banks.get_balance(surplus_vault).await.unwrap();

    submit_undelegate(&context, &context.current_validator)
        .await
        .unwrap();

    assert_eq!(
        context
            .banks
            .get_balance(context.delegated_account)
            .await
            .unwrap(),
        account_rent
    );
    assert_eq!(
        context.banks.get_balance(surplus_vault).await.unwrap(),
        vault_lamports
    );
}

#[tokio::test]
async fn test_undelegate_reuses_state_for_maximum_account_data() {
    let account_data = vec![7; pinocchio::account::MAX_PERMITTED_DATA_INCREASE];
    let context = setup_undelegate_test(
        account_data.clone(),
        OWNER_PROGRAM_ID,
        UndelegationRequester::Validator,
        false,
    )
    .await;

    submit_undelegate(&context, &context.current_validator)
        .await
        .unwrap();

    let delegated_account = context
        .banks
        .get_account(context.delegated_account)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(delegated_account.owner, OWNER_PROGRAM_ID);
    assert_eq!(delegated_account.data, account_data);
    assert!(context
        .banks
        .get_account(context.delegation_state)
        .await
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn test_undelegate_rejects_unrequested_and_owner_requested_accounts() {
    for requester in [
        UndelegationRequester::None,
        UndelegationRequester::OwnerProgram,
    ] {
        let context = setup_undelegate_test(
            ACCOUNT_DATA.to_vec(),
            OWNER_PROGRAM_ID,
            requester,
            false,
        )
        .await;
        let error = submit_undelegate(&context, &context.current_validator)
            .await
            .unwrap_err();
        assert_custom_error(
            error,
            match requester {
                UndelegationRequester::None => {
                    dpi::error::DlpError::NotUndelegatable
                }
                UndelegationRequester::OwnerProgram => {
                    dpi::error::DlpError::OwnerRequestedUndelegation
                }
                UndelegationRequester::Validator => unreachable!(),
            },
        );
    }
}

#[tokio::test]
async fn test_undelegate_uses_finalized_payload_buffer_for_large_account() {
    let account_data =
        vec![1; 2 * pinocchio::account::MAX_PERMITTED_DATA_INCREASE + 17];
    let context = setup_undelegate_test(
        account_data.clone(),
        OWNER_PROGRAM_ID,
        UndelegationRequester::Validator,
        false,
    )
    .await;
    let validator_lamports_before = context
        .banks
        .get_balance(context.current_validator.pubkey())
        .await
        .unwrap();

    // Reuse a buffer that previously held more bytes. The owner callback must
    // copy only the active payload, not the retained capacity suffix.
    let oversized_payload = vec![2; account_data.len() + 1_024];
    upload_payload_buffer(&context, 1, &oversized_payload).await;
    upload_payload_buffer(&context, 2, &account_data).await;
    let payload_buffer = payload_buffer_pda(
        &context.current_validator.pubkey(),
        &context.delegated_account.to_bytes(),
    );
    let buffer_rent_payer_lamports = context
        .banks
        .get_balance(context.buffer_rent_payer.pubkey())
        .await
        .unwrap();

    submit_undelegate_with_payload_buffer(&context, 2)
        .await
        .unwrap();

    let delegated_account = context
        .banks
        .get_account(context.delegated_account)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(delegated_account.owner, OWNER_PROGRAM_ID);
    assert_eq!(delegated_account.data, account_data);
    assert!(context
        .banks
        .get_account(context.delegation_state)
        .await
        .unwrap()
        .is_none());
    assert!(context
        .banks
        .get_account(payload_buffer)
        .await
        .unwrap()
        .is_some());
    assert_eq!(
        context
            .banks
            .get_balance(context.current_validator.pubkey())
            .await
            .unwrap(),
        validator_lamports_before,
    );
    assert_eq!(
        context
            .banks
            .get_balance(context.buffer_rent_payer.pubkey())
            .await
            .unwrap(),
        buffer_rent_payer_lamports,
    );
}

#[tokio::test]
async fn test_undelegate_rejects_truncated_buffer_restore() {
    let context = setup_undelegate_test(
        ACCOUNT_DATA.to_vec(),
        TRUNCATING_OWNER_ID,
        UndelegationRequester::Validator,
        false,
    )
    .await;
    upload_payload_buffer(&context, 1, ACCOUNT_DATA).await;

    let error = submit_undelegate_with_payload_buffer(&context, 1)
        .await
        .unwrap_err();
    assert_custom_error(
        error,
        dpi::error::DlpError::InvalidAccountDataAfterCPI,
    );
}

#[tokio::test]
async fn test_undelegate_rejects_large_account_without_payload_buffer() {
    let context = setup_undelegate_test(
        vec![1; pinocchio::account::MAX_PERMITTED_DATA_INCREASE + 1],
        OWNER_PROGRAM_ID,
        UndelegationRequester::Validator,
        false,
    )
    .await;

    assert_custom_error(
        submit_undelegate(&context, &context.current_validator)
            .await
            .unwrap_err(),
        dpi::error::DlpError::AccountDataTooLargeForUndelegation,
    );
}

async fn upload_payload_buffer(
    context: &UndelegateTestContext,
    commit_seq: u32,
    payload: &[u8],
) {
    for (index, chunk) in payload.chunks(512).enumerate() {
        let instruction = write_buffer(
            context.buffer_rent_payer.pubkey(),
            context.current_validator.pubkey(),
            WriteBufferArgs {
                buffer_id: context.delegated_account.to_bytes(),
                generation: commit_seq as u64,
                total_len: payload.len() as u32,
                offset: (index * 512) as u32,
                chunk: chunk.to_vec(),
            },
        );
        let transaction = Transaction::new_signed_with_payer(
            &[instruction],
            Some(&context.payer.pubkey()),
            &[
                &context.payer,
                &context.current_validator,
                &context.buffer_rent_payer,
            ],
            context.banks.get_latest_blockhash().await.unwrap(),
        );
        context
            .banks
            .process_transaction(transaction)
            .await
            .unwrap();
    }
}

async fn submit_undelegate(
    context: &UndelegateTestContext,
    validator: &Keypair,
) -> Result<(), BanksClientError> {
    let instruction = undelegate(
        validator.pubkey(),
        context.delegated_account,
        context.original_owner,
        context.delegation_cluster,
        context.delegation_rent_payer,
        None,
        dpi::UndelegateArgs {
            settlement_lamports: context.settlement_lamports,
            payload_generation: None,
        },
    )
    .unwrap();
    let transaction = Transaction::new_signed_with_payer(
        &[instruction],
        Some(&context.payer.pubkey()),
        &[&context.payer, validator],
        context.banks.get_latest_blockhash().await.unwrap(),
    );

    context.banks.process_transaction(transaction).await
}

async fn submit_undelegate_with_payload_buffer(
    context: &UndelegateTestContext,
    payload_generation: u32,
) -> Result<(), BanksClientError> {
    let payload_buffer = payload_buffer_pda(
        &context.current_validator.pubkey(),
        &context.delegated_account.to_bytes(),
    );
    let instruction = undelegate(
        context.current_validator.pubkey(),
        context.delegated_account,
        context.original_owner,
        context.delegation_cluster,
        context.delegation_rent_payer,
        Some(payload_buffer),
        dpi::UndelegateArgs {
            settlement_lamports: context.settlement_lamports,
            payload_generation: Some(payload_generation as u64),
        },
    )
    .unwrap();
    let transaction = Transaction::new_signed_with_payer(
        &[instruction],
        Some(&context.payer.pubkey()),
        &[&context.payer, &context.current_validator],
        context.banks.get_latest_blockhash().await.unwrap(),
    );

    context.banks.process_transaction(transaction).await
}

async fn setup_undelegate_test(
    account_data: Vec<u8>,
    original_owner: Pubkey,
    requester: UndelegationRequester,
    paused: bool,
) -> UndelegateTestContext {
    setup_undelegate_test_with_balances(
        account_data,
        original_owner,
        requester,
        paused,
        ACCOUNT_LAMPORTS,
        0,
        None,
    )
    .await
}

async fn setup_undelegate_test_with_balances(
    account_data: Vec<u8>,
    original_owner: Pubkey,
    requester: UndelegationRequester,
    paused: bool,
    delegated_lamports: u64,
    direct_base_top_up: u64,
    finalized_lamports: Option<u64>,
) -> UndelegateTestContext {
    let mut program_test = ProgramTest::default();
    program_test.prefer_bpf(true);
    program_test.add_program("delegation_program", dpi::ID, None);
    program_test.prefer_bpf(false);
    for owner_id in [OWNER_PROGRAM_ID, TRUNCATING_OWNER_ID] {
        program_test.add_program(
            "undelegate-account-owner",
            owner_id,
            processor!(owner_program_processor),
        );
    }

    let current_validator = Keypair::new();
    let buffer_rent_payer = Keypair::new();
    let delegation_rent_payer = Pubkey::new_unique();
    let delegated_account = if original_owner == system_program::id() {
        Pubkey::new_unique()
    } else {
        Pubkey::find_program_address(&[ACCOUNT_SEED], &original_owner).0
    };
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
        buffer_rent_payer.pubkey(),
        Account {
            lamports: 10 * LAMPORTS_PER_SOL,
            data: vec![],
            owner: system_program::id(),
            executable: false,
            rent_epoch: 0,
        },
    );
    program_test.add_account(
        delegation_rent_payer,
        Account {
            lamports: LAMPORTS_PER_SOL,
            data: vec![],
            owner: system_program::id(),
            executable: false,
            rent_epoch: 0,
        },
    );
    let account_rent = Rent::default().minimum_balance(account_data.len());
    program_test.add_account(
        delegated_account,
        Account {
            lamports: account_rent + direct_base_top_up,
            data: account_data,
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
        paused,
        protocol_fee_vault: Pubkey::new_unique(),
        surplus_vault,
        challenge_config: finalized_lamports.and_then(|_| {
            fixtures::cluster::challenge_cluster_args(
                current_validator.pubkey(),
            )
            .challenge_config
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
            lamports: Rent::default().minimum_balance(surplus_vault_data.len())
                + delegated_lamports
                - account_rent,
            data: surplus_vault_data,
            owner: dpi::id(),
            executable: false,
            rent_epoch: 0,
        },
    );

    let state = DelegationState {
        discriminator: DelegationState::DISCRIMINATOR,
        bump: state_bump,
        delegated_account,
        delegation_cluster,
        original_owner,
        rent_payer: delegation_rent_payer,
        delegation_slot: 0,
        delegated_lamports,
        rent_reserve_lamports: account_rent,
        last_commit_seq: 1,
        undelegation_requester: requester.value(),
        resize_args: None,
    };
    let state_data = match finalized_lamports {
        Some(finalized_lamports) => dpi::FraudProofDelegationState {
            state,
            finalized_lamports,
        }
        .encode(),
        None => state.encode(),
    }
    .unwrap();
    let state_rent = Rent::default().minimum_balance(state_data.len());
    program_test.add_account(
        delegation_state,
        Account {
            lamports: state_rent,
            data: state_data,
            owner: dpi::id(),
            executable: false,
            rent_epoch: 0,
        },
    );

    let (banks, payer, _) = program_test.start().await;
    UndelegateTestContext {
        banks,
        payer,
        current_validator,
        buffer_rent_payer,
        delegated_account,
        delegation_state,
        delegation_cluster,
        delegation_rent_payer,
        original_owner,
        settlement_lamports: delegated_lamports,
        state_rent,
    }
}

fn owner_program_processor(
    program_id: &Pubkey,
    accounts: &[AccountInfo],
    data: &[u8],
) -> ProgramResult {
    let Some((&state_bump, source_range)) = data
        .strip_prefix(&RETURN_DELEGATED_ACCOUNT_DISCRIMINATOR)
        .and_then(|data| data.split_first())
    else {
        return Err(ProgramError::InvalidInstructionData);
    };
    if !matches!(source_range.len(), 0 | 8) {
        return Err(ProgramError::InvalidInstructionData);
    }

    let mut accounts = accounts.iter();
    let delegated_account = next_account_info(&mut accounts)?;
    let delegation_state = next_account_info(&mut accounts)?;
    if delegated_account.owner != program_id
        || !delegated_account.is_writable
        || delegation_state.owner != &dpi::id()
        || !delegation_state.is_signer
        || delegation_state.key
            != &delegation_state_pda_from_bump(
                delegated_account.key,
                state_bump,
            )
    {
        return Err(ProgramError::InvalidAccountData);
    }

    let source = if source_range.is_empty() {
        delegation_state
    } else {
        next_account_info(&mut accounts)?
    };
    let (source_offset, source_len) = if source_range.is_empty() {
        (0, source.data_len())
    } else {
        let (offset, len) = source_range.split_at(4);
        (
            u32::from_le_bytes(offset.try_into().unwrap()) as usize,
            u32::from_le_bytes(len.try_into().unwrap()) as usize,
        )
    };
    let source_end = source_offset
        .checked_add(source_len)
        .ok_or(ProgramError::InvalidAccountData)?;
    let source_data = source.try_borrow_data()?;
    let buffer_data = source_data
        .get(source_offset..source_end)
        .ok_or(ProgramError::InvalidAccountData)?;
    let mut delegated_data = delegated_account.try_borrow_mut_data()?;
    if delegated_data.len() != buffer_data.len() {
        return Err(ProgramError::InvalidAccountData);
    }
    delegated_data.copy_from_slice(&buffer_data);
    if program_id == &TRUNCATING_OWNER_ID {
        drop(delegated_data);
        delegated_account.resize(source_len.saturating_sub(1))?;
    }
    Ok(())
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
