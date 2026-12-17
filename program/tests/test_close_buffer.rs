use delegation_program::solana_program;
use delegation_program_interface as dpi;
use dpi::{
    instruction::{close_buffer, write_buffer as write_buffer_instruction},
    pda::payload_buffer_pda,
    PayloadBuffer, WriteBufferArgs,
};
use solana_program::{native_token::LAMPORTS_PER_SOL, pubkey::Pubkey};
use solana_program_test::{BanksClient, BanksClientError, ProgramTest};
use solana_sdk::{
    account::Account,
    instruction::{Instruction, InstructionError},
    signature::{Keypair, Signer},
    transaction::{Transaction, TransactionError},
};
use solana_sdk_ids::system_program;
use wheels::layout::Decodable;

struct CloseBufferTestContext {
    banks: BanksClient,
    transaction_payer: Keypair,
    buffer_payer: Keypair,
    authority: Keypair,
    delegated_account: Pubkey,
    generation: u64,
}

#[tokio::test]
async fn test_close_buffer_returns_rent_and_allows_retry() {
    let context = setup_test().await;
    assert_ne!(context.buffer_payer.pubkey(), context.authority.pubkey());

    let payer_balance_before = context
        .banks
        .get_balance(context.buffer_payer.pubkey())
        .await
        .unwrap();
    write_buffer(&context, true).await.unwrap();

    let payload_buffer = payload_buffer_pda(
        &context.authority.pubkey(),
        &context.delegated_account.to_bytes(),
    );
    let payload_buffer_account = context
        .banks
        .get_account(payload_buffer)
        .await
        .unwrap()
        .unwrap();
    let state = PayloadBuffer::decode(&payload_buffer_account.data).unwrap();
    assert_eq!(*state.rent_payer(), context.buffer_payer.pubkey());
    assert_eq!(
        context
            .banks
            .get_balance(context.buffer_payer.pubkey())
            .await
            .unwrap(),
        payer_balance_before - payload_buffer_account.lamports
    );

    submit_close(&context, close_instruction(&context))
        .await
        .unwrap();
    assert!(context
        .banks
        .get_account(payload_buffer)
        .await
        .unwrap()
        .is_none());
    assert_eq!(
        context
            .banks
            .get_balance(context.buffer_payer.pubkey())
            .await
            .unwrap(),
        payer_balance_before
    );

    submit_close(&context, close_instruction(&context))
        .await
        .unwrap();
}

#[tokio::test]
async fn test_close_buffer_handles_stale_and_future_generations() {
    let mut context = setup_test().await;
    write_buffer(&context, true).await.unwrap();
    let stale_close = close_instruction(&context);

    context.generation += 1;
    let error = submit_close(&context, close_instruction(&context))
        .await
        .unwrap_err();
    assert_eq!(
        error.unwrap(),
        TransactionError::InstructionError(
            0,
            InstructionError::InvalidInstructionData
        )
    );
    write_buffer(&context, false).await.unwrap();
    let buffer = payload_buffer_pda(
        &context.authority.pubkey(),
        &context.delegated_account.to_bytes(),
    );
    let before = context.banks.get_account(buffer).await.unwrap().unwrap();
    submit_close(&context, stale_close).await.unwrap();
    assert_eq!(
        context.banks.get_account(buffer).await.unwrap(),
        Some(before)
    );
}

#[tokio::test]
async fn test_close_buffer_closes_partial_upload() {
    let context = setup_test().await;
    write_buffer(&context, false).await.unwrap();

    submit_close(&context, close_instruction(&context))
        .await
        .unwrap();

    assert!(context
        .banks
        .get_account(payload_buffer_pda(
            &context.authority.pubkey(),
            &context.delegated_account.to_bytes(),
        ))
        .await
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn test_close_buffer_validates_authority_and_rent_recipient() {
    {
        let context = setup_test().await;
        write_buffer(&context, true).await.unwrap();
        let mut instruction = close_instruction(&context);
        instruction.accounts[0].pubkey = context.buffer_payer.pubkey();

        assert!(submit_close_with_signers(
            &context,
            instruction,
            &[&context.transaction_payer, &context.buffer_payer],
        )
        .await
        .is_err());
    }

    {
        let context = setup_test().await;
        write_buffer(&context, true).await.unwrap();
        let mut instruction = close_instruction(&context);
        instruction.accounts[2].pubkey = Pubkey::new_unique();

        assert_custom_error(
            submit_close(&context, instruction).await.unwrap_err(),
            dpi::error::DlpError::InvalidPayloadBufferRentPayer,
        );
    }
}

fn close_instruction(context: &CloseBufferTestContext) -> Instruction {
    close_buffer(
        context.authority.pubkey(),
        context.delegated_account.to_bytes(),
        context.buffer_payer.pubkey(),
        context.generation,
    )
    .unwrap()
}

async fn write_buffer(
    context: &CloseBufferTestContext,
    finalized: bool,
) -> Result<(), BanksClientError> {
    let chunk = if finalized { vec![1, 2] } else { vec![1] };
    let instruction = write_buffer_instruction(
        context.buffer_payer.pubkey(),
        context.authority.pubkey(),
        WriteBufferArgs {
            buffer_id: context.delegated_account.to_bytes(),
            generation: context.generation,
            total_len: 2,
            offset: 0,
            chunk,
        },
    );
    let transaction = Transaction::new_signed_with_payer(
        &[instruction],
        Some(&context.transaction_payer.pubkey()),
        &[
            &context.transaction_payer,
            &context.buffer_payer,
            &context.authority,
        ],
        context.banks.get_latest_blockhash().await.unwrap(),
    );

    context.banks.process_transaction(transaction).await
}

async fn submit_close(
    context: &CloseBufferTestContext,
    instruction: Instruction,
) -> Result<(), BanksClientError> {
    submit_close_with_signers(
        context,
        instruction,
        &[&context.transaction_payer, &context.authority],
    )
    .await
}

async fn submit_close_with_signers(
    context: &CloseBufferTestContext,
    instruction: Instruction,
    signers: &[&Keypair],
) -> Result<(), BanksClientError> {
    let transaction = Transaction::new_signed_with_payer(
        &[instruction],
        Some(&context.transaction_payer.pubkey()),
        signers,
        context.banks.get_latest_blockhash().await.unwrap(),
    );

    context.banks.process_transaction(transaction).await
}

async fn setup_test() -> CloseBufferTestContext {
    let mut program_test = ProgramTest::default();
    program_test.prefer_bpf(true);
    program_test.add_program("delegation_program", dpi::ID, None);

    let buffer_payer = Keypair::new();
    let authority = Keypair::new();
    let delegated_account = Pubkey::new_unique();
    let generation = 7;
    for pubkey in [buffer_payer.pubkey(), authority.pubkey()] {
        program_test.add_account(
            pubkey,
            Account {
                lamports: 10 * LAMPORTS_PER_SOL,
                data: vec![],
                owner: system_program::id(),
                executable: false,
                rent_epoch: 0,
            },
        );
    }
    program_test.add_account(
        delegated_account,
        Account {
            lamports: LAMPORTS_PER_SOL,
            data: vec![],
            owner: dpi::id(),
            executable: false,
            rent_epoch: 0,
        },
    );

    let (banks, transaction_payer, _) = program_test.start().await;
    CloseBufferTestContext {
        banks,
        transaction_payer,
        buffer_payer,
        authority,
        delegated_account,
        generation,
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
