use delegation_program::solana_program;
use delegation_program_interface as dpi;
use dpi::{
    instruction::{
        commit_inline, delegate_inline, delegate_many_inline,
        delegate_many_staged, delegate_staged, MAX_INLINE_DELEGATE_PAYLOAD_LEN,
    },
    legacy::pda::{fees_vault_pda, DELEGATE_BUFFER_TAG},
    pda::{delegation_state_pda, surplus_vault_pda, DELEGATION_STATE_SEED},
    CommitInlineArgs, CommitPayloadKind, DelegationState,
    UndelegationRequester, DELEGATION_FEE_LAMPORTS,
};
use solana_program::{
    account_info::AccountInfo,
    entrypoint::ProgramResult,
    instruction::{AccountMeta, Instruction},
    native_token::LAMPORTS_PER_SOL,
    program::invoke_signed,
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
use wheels::layout::Decodable;

#[allow(dead_code)]
mod fixtures;

use crate::fixtures::cluster::{
    direct_cluster_args, initialize_delegation_cluster,
};

const OWNER_PROGRAM_ID: Pubkey =
    solana_sdk::pubkey!("4vJ9JU1bJJE96FWSJKvHsmmFADCg4gpZQff4EVRtnYHk");
const DELEGATED_ACCOUNT_SEED: &[u8] = b"first-delegated";
const SECOND_DELEGATED_ACCOUNT_SEED: &[u8] = b"second-delegated";
const DELEGATE_BUFFER_DATA: &[u8] = b"delegate buffer data";
const SECOND_DELEGATE_BUFFER_DATA: &[u8] = b"another buffer value";
const DELEGATED_ACCOUNT_SURPLUS: u64 = 1_000;
const SECOND_DELEGATED_ACCOUNT_SURPLUS: u64 = 0;

struct DelegateTestAccount {
    address: Pubkey,
    source_buffer: Pubkey,
    buffer_data: &'static [u8],
    opening_lamports: u64,
}

struct DelegateTestContext {
    banks: BanksClient,
    payer: Keypair,
    accounts: Vec<DelegateTestAccount>,
    batch_source_buffer: Pubkey,
    short_source_buffer: Pubkey,
    trailing_source_buffer: Pubkey,
    delegation_cluster: Pubkey,
    protocol_fee_vault: Pubkey,
    surplus_vault: Pubkey,
}

#[tokio::test]
async fn test_delegate_creates_cluster_bound_delegation_state() {
    let context = setup_delegate_test().await;
    let delegated = &context.accounts[0];
    let delegation_state =
        delegation_state_pda(&delegated.address.to_bytes().into());
    let (_, expected_state_bump) = Pubkey::find_program_address(
        &[DELEGATION_STATE_SEED, delegated.address.as_ref()],
        &dpi::id(),
    );
    let fee_vault_lamports = context
        .banks
        .get_balance(context.protocol_fee_vault)
        .await
        .unwrap();
    let surplus_vault_lamports = context
        .banks
        .get_balance(context.surplus_vault)
        .await
        .unwrap();

    let result = submit_delegate(&context, delegated.address).await;
    assert!(result.is_ok());

    let delegated_account = context
        .banks
        .get_account(delegated.address)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(delegated_account.owner, dpi::id());
    assert_eq!(delegated_account.data, delegated.buffer_data);

    let state_account = context
        .banks
        .get_account(delegation_state)
        .await
        .unwrap()
        .unwrap();
    let state = DelegationState::decode(&state_account.data).unwrap();
    assert_eq!(state.discriminator(), DelegationState::DISCRIMINATOR);
    assert_eq!(state.bump(), expected_state_bump);
    assert_eq!(*state.delegated_account(), delegated.address);
    assert_eq!(*state.delegation_cluster(), context.delegation_cluster);
    assert_eq!(*state.original_owner(), OWNER_PROGRAM_ID);
    assert_eq!(*state.rent_payer(), context.payer.pubkey());
    let rent_reserve =
        Rent::default().minimum_balance(delegated.buffer_data.len());
    assert_eq!(delegated_account.lamports, rent_reserve);
    assert_eq!(state.delegated_lamports(), delegated.opening_lamports);
    assert_eq!(state.finalized_lamports(), None);
    assert_eq!(state.rent_reserve_lamports(), rent_reserve);
    assert_eq!(state.last_commit_seq(), 0);
    assert_eq!(
        state.undelegation_requester(),
        UndelegationRequester::None.value()
    );
    assert_eq!(
        state_account.lamports,
        Rent::default().minimum_balance(state_account.data.len())
    );
    assert_eq!(
        context
            .banks
            .get_balance(context.protocol_fee_vault)
            .await
            .unwrap(),
        fee_vault_lamports + DELEGATION_FEE_LAMPORTS
    );
    assert_eq!(
        context
            .banks
            .get_balance(context.surplus_vault)
            .await
            .unwrap(),
        surplus_vault_lamports + DELEGATED_ACCOUNT_SURPLUS
    );
}

#[tokio::test]
async fn test_direct_commits_use_the_state_created_by_delegate() {
    let validator = Keypair::new();
    let context = setup_delegate_for_validator(validator.pubkey()).await;
    let delegated = &context.accounts[0];
    submit_delegate(&context, delegated.address).await.unwrap();

    // Exercise the adapter boundary. No fabricated DelegationState is used.
    for seq in 1..=3 {
        let ix = commit_inline(
            validator.pubkey(),
            context.delegation_cluster,
            delegated.address,
            CommitInlineArgs {
                commit_seq: seq,
                allow_undelegation: seq == 2,
                payload_kind: CommitPayloadKind::FullData.value(),
                payload: vec![seq as u8; delegated.buffer_data.len()],
            },
        )
        .unwrap();
        let tx = Transaction::new_signed_with_payer(
            &[ix],
            Some(&context.payer.pubkey()),
            &[&context.payer, &validator],
            context.banks.get_latest_blockhash().await.unwrap(),
        );
        let result = context.banks.process_transaction(tx).await;
        if seq < 3 {
            result.unwrap();
        } else {
            assert!(matches!(
                result,
                Err(BanksClientError::TransactionError(
                    TransactionError::InstructionError(
                        0, InstructionError::Custom(code)
                    )
                )) if code == dpi::error::DlpError::AlreadyUndelegated as u32
            ));
        }
    }

    let state_account = context
        .banks
        .get_account(delegation_state_pda(&delegated.address))
        .await
        .unwrap()
        .unwrap();
    let state = DelegationState::decode(&state_account.data).unwrap();
    assert_eq!(state.last_commit_seq(), 2);
    assert_eq!(
        state.undelegation_requester(),
        UndelegationRequester::Validator.value()
    );
    assert_eq!(state.delegated_lamports(), delegated.opening_lamports);
    let account = context
        .banks
        .get_account(delegated.address)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(account.data, vec![2; delegated.buffer_data.len()]);
    assert_eq!(account.lamports, state.rent_reserve_lamports());
}

#[tokio::test]
async fn test_delegate_rejects_noncanonical_delegation_state() {
    let context = setup_delegate_test().await;
    let delegated = &context.accounts[0];
    let (_, canonical_bump) = Pubkey::find_program_address(
        &[DELEGATION_STATE_SEED, delegated.address.as_ref()],
        &dpi::id(),
    );
    let noncanonical_state = (0..canonical_bump)
        .rev()
        .find_map(|bump| {
            Pubkey::create_program_address(
                &[DELEGATION_STATE_SEED, delegated.address.as_ref(), &[bump]],
                &dpi::id(),
            )
            .ok()
        })
        .expect("another valid DelegationState bump");

    let mut instruction = delegate_staged(
        context.payer.pubkey(),
        OWNER_PROGRAM_ID,
        context.delegation_cluster,
        delegated.source_buffer,
        delegated.address,
    )
    .unwrap();
    instruction.accounts[8].pubkey = noncanonical_state;

    let result = submit_instruction(&context, instruction).await;
    assert!(
        matches!(
            &result,
            Err(BanksClientError::TransactionError(
                TransactionError::InstructionError(
                    0,
                    InstructionError::InvalidSeeds
                )
            ))
        ),
        "unexpected result: {result:?}"
    );
    assert!(context
        .banks
        .get_account(noncanonical_state)
        .await
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn test_delegate_delegates_multiple_accounts_atomically() {
    let context = setup_delegate_test().await;
    let fee_vault_lamports = context
        .banks
        .get_balance(context.protocol_fee_vault)
        .await
        .unwrap();
    let surplus_vault_lamports = context
        .banks
        .get_balance(context.surplus_vault)
        .await
        .unwrap();
    let payload: Vec<_> = context
        .accounts
        .iter()
        .flat_map(|account| account.buffer_data.iter().copied())
        .collect();
    let instruction = delegate_many_inline(
        context.payer.pubkey(),
        OWNER_PROGRAM_ID,
        context.delegation_cluster,
        context
            .accounts
            .iter()
            .map(|account| account.address)
            .collect(),
        &payload,
    )
    .unwrap();

    assert!(submit_instruction(&context, instruction).await.is_ok());

    for expected in &context.accounts {
        let delegated_account = context
            .banks
            .get_account(expected.address)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(delegated_account.data, expected.buffer_data);

        let state_account = context
            .banks
            .get_account(delegation_state_pda(
                &expected.address.to_bytes().into(),
            ))
            .await
            .unwrap()
            .unwrap();
        let state = DelegationState::decode(&state_account.data).unwrap();
        assert_eq!(*state.delegated_account(), expected.address);
        assert_eq!(*state.delegation_cluster(), context.delegation_cluster);
        assert_eq!(*state.original_owner(), OWNER_PROGRAM_ID);
        assert_eq!(*state.rent_payer(), context.payer.pubkey());
        let rent_reserve =
            Rent::default().minimum_balance(expected.buffer_data.len());
        assert_eq!(delegated_account.lamports, rent_reserve);
        assert_eq!(state.delegated_lamports(), expected.opening_lamports);
        assert_eq!(state.rent_reserve_lamports(), rent_reserve);
    }
    assert_eq!(
        context
            .banks
            .get_balance(context.protocol_fee_vault)
            .await
            .unwrap(),
        fee_vault_lamports
            + DELEGATION_FEE_LAMPORTS * context.accounts.len() as u64
    );
    assert_eq!(
        context
            .banks
            .get_balance(context.surplus_vault)
            .await
            .unwrap(),
        surplus_vault_lamports
            + DELEGATED_ACCOUNT_SURPLUS
            + SECOND_DELEGATED_ACCOUNT_SURPLUS
    );
}

#[tokio::test]
async fn test_delegate_rolls_back_batch_when_one_entry_is_invalid() {
    let context = setup_delegate_test().await;
    let fee_vault_lamports = context
        .banks
        .get_balance(context.protocol_fee_vault)
        .await
        .unwrap();
    let surplus_vault_lamports = context
        .banks
        .get_balance(context.surplus_vault)
        .await
        .unwrap();
    let mut instruction = delegate_many_staged(
        context.payer.pubkey(),
        OWNER_PROGRAM_ID,
        context.delegation_cluster,
        context.batch_source_buffer,
        context
            .accounts
            .iter()
            .map(|account| account.address)
            .collect(),
    )
    .unwrap();
    // Replace the second canonical DelegationState with an unrelated account
    // so the first entry succeeds before the second entry fails.
    instruction.accounts[10].pubkey = context.accounts[0].address;

    let result = submit_instruction(&context, instruction).await;
    assert!(
        matches!(
            &result,
            Err(BanksClientError::TransactionError(
                TransactionError::InstructionError(
                    0,
                    InstructionError::InvalidSeeds
                )
            ))
        ),
        "unexpected result: {result:?}"
    );

    for account in &context.accounts {
        assert!(context
            .banks
            .get_account(delegation_state_pda(
                &account.address.to_bytes().into()
            ))
            .await
            .unwrap()
            .is_none());
    }
    assert_eq!(
        context
            .banks
            .get_balance(context.protocol_fee_vault)
            .await
            .unwrap(),
        fee_vault_lamports
    );
    assert_eq!(
        context
            .banks
            .get_balance(context.surplus_vault)
            .await
            .unwrap(),
        surplus_vault_lamports
    );
}

#[tokio::test]
async fn test_delegate_accepts_owner_selected_source_buffer() {
    let context = setup_delegate_test().await;
    let delegated = &context.accounts[0];
    let source = &context.accounts[1];
    let instruction = delegate_staged(
        context.payer.pubkey(),
        OWNER_PROGRAM_ID,
        context.delegation_cluster,
        source.source_buffer,
        delegated.address,
    )
    .unwrap();

    assert!(submit_instruction(&context, instruction).await.is_ok());
    let delegated_account = context
        .banks
        .get_account(delegated.address)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(delegated_account.data, source.buffer_data);
}

#[tokio::test]
async fn test_delegate_rejects_wrong_protocol_fee_vault() {
    let context = setup_delegate_test().await;
    let delegated = &context.accounts[0];
    let fee_vault_lamports = context
        .banks
        .get_balance(context.protocol_fee_vault)
        .await
        .unwrap();
    let mut instruction = delegate_staged(
        context.payer.pubkey(),
        OWNER_PROGRAM_ID,
        context.delegation_cluster,
        delegated.source_buffer,
        delegated.address,
    )
    .unwrap();
    instruction.accounts[3].pubkey = context.accounts[1].address;

    let result = submit_instruction(&context, instruction).await;
    assert!(
        matches!(
            &result,
            Err(BanksClientError::TransactionError(
                TransactionError::InstructionError(
                    0,
                    InstructionError::InvalidAccountData
                )
            ))
        ),
        "unexpected result: {result:?}"
    );
    assert_eq!(
        context
            .banks
            .get_balance(context.protocol_fee_vault)
            .await
            .unwrap(),
        fee_vault_lamports
    );
}

#[tokio::test]
async fn test_delegate_rejects_empty_batch() {
    let context = setup_delegate_test().await;
    let instruction = Instruction {
        program_id: dpi::id(),
        accounts: vec![
            AccountMeta::new(context.payer.pubkey(), true),
            AccountMeta::new_readonly(OWNER_PROGRAM_ID, false),
            AccountMeta::new_readonly(context.delegation_cluster, false),
            AccountMeta::new(context.protocol_fee_vault, false),
            AccountMeta::new(
                surplus_vault_pda(&context.delegation_cluster),
                false,
            ),
            AccountMeta::new_readonly(context.batch_source_buffer, false),
            AccountMeta::new_readonly(system_program::id(), false),
        ],
        data: dpi::Instruction::DelegateStaged.to_vec(),
    };

    let result = submit_instruction(&context, instruction).await;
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
}

#[tokio::test]
async fn test_delegate_rejects_incomplete_account_pair() {
    let context = setup_delegate_test().await;
    let delegated = &context.accounts[0];
    let mut instruction = delegate_staged(
        context.payer.pubkey(),
        OWNER_PROGRAM_ID,
        context.delegation_cluster,
        delegated.source_buffer,
        delegated.address,
    )
    .unwrap();
    instruction.accounts.pop();

    let result = submit_instruction(&context, instruction).await;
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
}

#[tokio::test]
async fn test_delegate_requires_complete_source_buffer_consumption() {
    let context = setup_delegate_test().await;

    for source_buffer in
        [context.short_source_buffer, context.trailing_source_buffer]
    {
        let instruction = delegate_many_staged(
            context.payer.pubkey(),
            OWNER_PROGRAM_ID,
            context.delegation_cluster,
            source_buffer,
            context
                .accounts
                .iter()
                .map(|account| account.address)
                .collect(),
        )
        .unwrap();

        let result = submit_instruction(&context, instruction).await;
        assert!(
            matches!(
                &result,
                Err(BanksClientError::TransactionError(
                    TransactionError::InstructionError(
                        0,
                        InstructionError::InvalidAccountData
                    )
                ))
            ),
            "unexpected result: {result:?}"
        );
    }
}

#[tokio::test]
async fn test_delegate_inline_requires_complete_payload_consumption() {
    let context = setup_delegate_test().await;
    let payload: Vec<_> = context
        .accounts
        .iter()
        .flat_map(|account| account.buffer_data.iter().copied())
        .collect();
    let mut trailing_payload = payload.clone();
    trailing_payload.push(0);

    for malformed_payload in
        [payload[..payload.len() - 1].to_vec(), trailing_payload]
    {
        let instruction = delegate_many_inline(
            context.payer.pubkey(),
            OWNER_PROGRAM_ID,
            context.delegation_cluster,
            context
                .accounts
                .iter()
                .map(|account| account.address)
                .collect(),
            &malformed_payload,
        )
        .unwrap();

        let result = submit_instruction(&context, instruction).await;
        assert!(
            matches!(
                &result,
                Err(BanksClientError::TransactionError(
                    TransactionError::InstructionError(
                        0,
                        InstructionError::InvalidAccountData
                    )
                ))
            ),
            "unexpected result: {result:?}"
        );
    }
}

#[test]
fn test_delegate_inline_rejects_payload_above_instruction_limit() {
    assert!(delegate_inline(
        Pubkey::new_unique(),
        Pubkey::new_unique(),
        Pubkey::new_unique(),
        Pubkey::new_unique(),
        &vec![0; MAX_INLINE_DELEGATE_PAYLOAD_LEN + 1],
    )
    .is_err());
}

#[tokio::test]
async fn test_delegate_funds_empty_zero_lamport_account_before_recording_state()
{
    let mut program_test = ProgramTest::default();
    program_test.prefer_bpf(true);
    program_test.add_program("delegation_program", dpi::ID, None);

    let delegated_account = Keypair::new();
    let config_authority = Keypair::new();
    let opening_lamports = LAMPORTS_PER_SOL;
    program_test.add_account(
        delegated_account.pubkey(),
        Account {
            lamports: opening_lamports,
            data: vec![],
            owner: system_program::id(),
            executable: false,
            rent_epoch: 0,
        },
    );
    program_test.add_account(
        config_authority.pubkey(),
        Account {
            lamports: LAMPORTS_PER_SOL,
            data: vec![],
            owner: system_program::id(),
            executable: false,
            rent_epoch: 0,
        },
    );
    program_test.add_account(
        fees_vault_pda(),
        Account {
            lamports: Rent::default().minimum_balance(8),
            data: vec![0; 8],
            owner: dpi::id(),
            executable: false,
            rent_epoch: 0,
        },
    );

    let (banks, payer, blockhash) = program_test.start().await;
    let delegation_cluster = initialize_delegation_cluster(
        &banks,
        &payer,
        &config_authority,
        blockhash,
        direct_cluster_args(Pubkey::new_unique()),
    )
    .await;
    let delegation_state =
        delegation_state_pda(&delegated_account.pubkey().to_bytes().into());
    let empty_account_rent = Rent::default().minimum_balance(0);
    let instructions = [
        solana_system_interface::instruction::transfer(
            &delegated_account.pubkey(),
            &payer.pubkey(),
            opening_lamports,
        ),
        solana_system_interface::instruction::assign(
            &delegated_account.pubkey(),
            &dpi::id(),
        ),
        delegate_inline(
            payer.pubkey(),
            system_program::id(),
            delegation_cluster,
            delegated_account.pubkey(),
            &[],
        )
        .unwrap(),
    ];
    let transaction = Transaction::new_signed_with_payer(
        &instructions,
        Some(&payer.pubkey()),
        &[&payer, &delegated_account],
        banks.get_latest_blockhash().await.unwrap(),
    );
    banks.process_transaction(transaction).await.unwrap();

    let delegated_account = banks
        .get_account(delegated_account.pubkey())
        .await
        .unwrap()
        .unwrap();
    let state_account =
        banks.get_account(delegation_state).await.unwrap().unwrap();
    let state = DelegationState::decode(&state_account.data).unwrap();

    assert_eq!(delegated_account.lamports, empty_account_rent);
    assert_eq!(state.delegated_lamports(), empty_account_rent);
    assert_eq!(state.rent_reserve_lamports(), empty_account_rent);
}

async fn setup_delegate_test() -> DelegateTestContext {
    setup_delegate_for_validator(Pubkey::new_unique()).await
}

async fn setup_delegate_for_validator(
    validator: Pubkey,
) -> DelegateTestContext {
    let mut program_test = ProgramTest::default();
    program_test.prefer_bpf(true);
    program_test.add_program("delegation_program", dpi::ID, None);
    program_test.prefer_bpf(false);
    program_test.add_program(
        "delegate-owner",
        OWNER_PROGRAM_ID,
        processor!(owner_program_processor),
    );
    program_test.prefer_bpf(true);

    let config_authority = Keypair::new();
    let protocol_fee_vault = fees_vault_pda();
    program_test.add_account(
        protocol_fee_vault,
        Account {
            lamports: Rent::default().minimum_balance(8),
            data: vec![0; 8],
            owner: dpi::id(),
            executable: false,
            rent_epoch: 0,
        },
    );
    let mut delegated_accounts = Vec::new();
    for (seed, buffer_data, surplus) in [
        (
            DELEGATED_ACCOUNT_SEED,
            DELEGATE_BUFFER_DATA,
            DELEGATED_ACCOUNT_SURPLUS,
        ),
        (
            SECOND_DELEGATED_ACCOUNT_SEED,
            SECOND_DELEGATE_BUFFER_DATA,
            SECOND_DELEGATED_ACCOUNT_SURPLUS,
        ),
    ] {
        let address =
            Pubkey::find_program_address(&[seed], &OWNER_PROGRAM_ID).0;
        let delegate_buffer = Pubkey::find_program_address(
            &[DELEGATE_BUFFER_TAG, address.as_ref()],
            &OWNER_PROGRAM_ID,
        )
        .0;

        program_test.add_account(
            address,
            Account {
                lamports: Rent::default().minimum_balance(buffer_data.len())
                    + surplus,
                data: vec![0; buffer_data.len()],
                owner: dpi::id(),
                executable: false,
                rent_epoch: 0,
            },
        );
        program_test.add_account(
            delegate_buffer,
            Account {
                lamports: Rent::default().minimum_balance(buffer_data.len()),
                data: buffer_data.to_vec(),
                owner: OWNER_PROGRAM_ID,
                executable: false,
                rent_epoch: 0,
            },
        );
        delegated_accounts.push(DelegateTestAccount {
            address,
            source_buffer: delegate_buffer,
            buffer_data,
            opening_lamports: Rent::default()
                .minimum_balance(buffer_data.len())
                + surplus,
        });
    }
    let batch_data: Vec<_> = delegated_accounts
        .iter()
        .flat_map(|account| account.buffer_data.iter().copied())
        .collect();
    let batch_source_buffer = Pubkey::new_unique();
    let short_source_buffer = Pubkey::new_unique();
    let trailing_source_buffer = Pubkey::new_unique();
    for (address, data) in [
        (batch_source_buffer, batch_data.clone()),
        (
            short_source_buffer,
            batch_data[..batch_data.len() - 1].to_vec(),
        ),
        (
            trailing_source_buffer,
            batch_data.iter().copied().chain([0]).collect(),
        ),
    ] {
        program_test.add_account(
            address,
            Account {
                lamports: Rent::default().minimum_balance(data.len()),
                data,
                owner: OWNER_PROGRAM_ID,
                executable: false,
                rent_epoch: 0,
            },
        );
    }
    program_test.add_account(
        config_authority.pubkey(),
        Account {
            lamports: LAMPORTS_PER_SOL,
            data: vec![],
            owner: system_program::id(),
            executable: false,
            rent_epoch: 0,
        },
    );

    let (banks, payer, blockhash) = program_test.start().await;
    let delegation_cluster = initialize_delegation_cluster(
        &banks,
        &payer,
        &config_authority,
        blockhash,
        direct_cluster_args(validator),
    )
    .await;
    let surplus_vault = surplus_vault_pda(&delegation_cluster);

    DelegateTestContext {
        banks,
        payer,
        accounts: delegated_accounts,
        batch_source_buffer,
        short_source_buffer,
        trailing_source_buffer,
        delegation_cluster,
        protocol_fee_vault,
        surplus_vault,
    }
}

async fn submit_delegate(
    context: &DelegateTestContext,
    delegated_account: Pubkey,
) -> Result<(), solana_program_test::BanksClientError> {
    submit_instruction(
        context,
        delegate_staged(
            context.payer.pubkey(),
            OWNER_PROGRAM_ID,
            context.delegation_cluster,
            context
                .accounts
                .iter()
                .find(|account| account.address == delegated_account)
                .unwrap()
                .source_buffer,
            delegated_account,
        )
        .unwrap(),
    )
    .await
}

async fn submit_instruction(
    context: &DelegateTestContext,
    inner: Instruction,
) -> Result<(), solana_program_test::BanksClientError> {
    let fixed_account_count = delegate_fixed_account_count(&inner.data)
        .expect("Delegate instruction tag");
    let mut accounts = inner.accounts;
    for index in (fixed_account_count..accounts.len()).step_by(2) {
        accounts[index].is_signer = false;
    }
    accounts.push(AccountMeta::new_readonly(dpi::id(), false));
    let outer = Instruction {
        program_id: OWNER_PROGRAM_ID,
        accounts,
        data: inner.data,
    };
    let transaction = Transaction::new_signed_with_payer(
        &[outer],
        Some(&context.payer.pubkey()),
        &[&context.payer],
        context.banks.get_latest_blockhash().await.unwrap(),
    );

    context.banks.process_transaction(transaction).await
}

fn owner_program_processor(
    program_id: &Pubkey,
    accounts: &[AccountInfo],
    data: &[u8],
) -> ProgramResult {
    let Some((dlp_program, instruction_accounts)) = accounts.split_last()
    else {
        return Err(ProgramError::NotEnoughAccountKeys);
    };
    let fixed_account_count = delegate_fixed_account_count(data)?;
    if instruction_accounts.len() < fixed_account_count {
        return Err(ProgramError::NotEnoughAccountKeys);
    }
    let original_owner = &instruction_accounts[1];
    let account_pairs = &instruction_accounts[fixed_account_count..];
    if original_owner.key != program_id || dlp_program.key != &dpi::id() {
        return Err(ProgramError::IncorrectProgramId);
    }

    let mut metas = Vec::with_capacity(instruction_accounts.len());
    for (index, account) in instruction_accounts.iter().enumerate() {
        let is_signer = index == 0
            || (index >= fixed_account_count
                && (index - fixed_account_count) % 2 == 0);
        metas.push(if account.is_writable {
            AccountMeta::new(*account.key, is_signer)
        } else {
            AccountMeta::new_readonly(*account.key, is_signer)
        });
    }
    let instruction = Instruction {
        program_id: dpi::id(),
        accounts: metas,
        data: data.to_vec(),
    };

    let first_bump =
        [
            Pubkey::find_program_address(&[DELEGATED_ACCOUNT_SEED], program_id)
                .1,
        ];
    let second_bump = [Pubkey::find_program_address(
        &[SECOND_DELEGATED_ACCOUNT_SEED],
        program_id,
    )
    .1];
    let first_signer = [DELEGATED_ACCOUNT_SEED, first_bump.as_slice()];
    let second_signer = [SECOND_DELEGATED_ACCOUNT_SEED, second_bump.as_slice()];
    let first_account =
        Pubkey::create_program_address(&first_signer, program_id)?;
    let second_account =
        Pubkey::create_program_address(&second_signer, program_id)?;
    let mut signers: Vec<&[&[u8]]> = Vec::new();
    for account_pair in account_pairs.chunks(2) {
        let Some(delegated_account) = account_pair.first() else {
            continue;
        };
        if delegated_account.key == &first_account {
            signers.push(&first_signer);
        } else if delegated_account.key == &second_account {
            signers.push(&second_signer);
        } else {
            return Err(ProgramError::InvalidSeeds);
        }
    }

    invoke_signed(&instruction, accounts, &signers)
}

fn delegate_fixed_account_count(data: &[u8]) -> Result<usize, ProgramError> {
    match data.first().copied() {
        Some(tag) if tag == dpi::Instruction::DelegateInline as u8 => Ok(6),
        Some(tag) if tag == dpi::Instruction::DelegateStaged as u8 => Ok(7),
        _ => Err(ProgramError::InvalidInstructionData),
    }
}
