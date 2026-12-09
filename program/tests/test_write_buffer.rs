use delegation_program_interface as dpi;
use dpi::{
    instruction::write_buffer as write_buffer_instruction,
    pda::payload_buffer_pda, PayloadBuffer, WriteBufferArgs,
};
use solana_program::{hash::Hash, native_token::LAMPORTS_PER_SOL};
use solana_program_test::{
    BanksClient, BanksClientError, ProgramTestBanksClientExt,
};
use solana_sdk::{
    pubkey::Pubkey,
    rent::Rent,
    signature::{Keypair, Signer},
    transaction::Transaction,
};
use solana_system_interface::instruction as system_instruction;
use wheels::layout::Decodable;

mod fixtures;

use crate::fixtures::cluster::setup_program_test_env;

#[tokio::test]
async fn test_write_buffer_unregistered_authority_one_chunk_finalizes() {
    let mut env = setup_write_buffer_env().await;
    let commit_seq = 7;
    let data = vec![1, 2, 3, 4];

    write_buffer(
        &mut env.banks,
        &env.payer,
        &env.writer,
        env.delegated.pubkey().to_bytes(),
        WriteBufferArgs {
            buffer_id: env.delegated.pubkey().to_bytes(),
            generation: commit_seq as u64,
            total_len: data.len() as u32,
            offset: 0,
            chunk: data.clone(),
        },
    )
    .await
    .unwrap();

    let payload_buffer = payload_buffer_pda(
        &env.writer.pubkey(),
        &env.delegated.pubkey().to_bytes(),
    );
    let payload_buffer_account = env
        .banks
        .get_account(payload_buffer)
        .await
        .unwrap()
        .unwrap();
    let state = PayloadBuffer::decode(&payload_buffer_account.data).unwrap();

    assert_eq!(state.discriminator(), PayloadBuffer::DISCRIMINATOR);
    assert_eq!(*state.authority(), env.writer.pubkey());
    assert_eq!(*state.rent_payer(), env.payer.pubkey());
    assert_eq!(*state.buffer_id(), env.delegated.pubkey().to_bytes());
    assert_eq!(state.generation(), commit_seq as u64);
    assert_eq!(state.total_len(), data.len() as u32);
    assert!(state.finalized());
    assert_eq!(*state.data_hash(), account_data_hash(&data));
    assert_eq!(state.payload().len(), data.len());
    assert_eq!(state.payload().capacity(), data.len());
    assert_eq!(state.payload().as_slice(), data.as_slice());
    assert_eq!(
        &payload_buffer_account.data[PayloadBuffer::OFFSET_PAYLOAD_BYTES..],
        data.as_slice()
    );
}

#[tokio::test]
async fn test_write_buffer_empty_payload_finalizes() {
    let mut env = setup_write_buffer_env().await;
    let commit_seq = 16;

    write_buffer(
        &mut env.banks,
        &env.payer,
        &env.writer,
        env.delegated.pubkey().to_bytes(),
        WriteBufferArgs {
            buffer_id: env.delegated.pubkey().to_bytes(),
            generation: commit_seq as u64,
            total_len: 0,
            offset: 0,
            chunk: vec![],
        },
    )
    .await
    .unwrap();

    let payload_buffer = payload_buffer_pda(
        &env.writer.pubkey(),
        &env.delegated.pubkey().to_bytes(),
    );
    let payload_buffer_account = env
        .banks
        .get_account(payload_buffer)
        .await
        .unwrap()
        .unwrap();
    let state = PayloadBuffer::decode(&payload_buffer_account.data).unwrap();

    assert_eq!(
        payload_buffer_account.data.len(),
        PayloadBuffer::OFFSET_PAYLOAD_BYTES
    );
    assert_eq!(state.total_len(), 0);
    assert!(state.finalized());
    assert_eq!(*state.data_hash(), account_data_hash(&[]));
    assert!(state.payload().is_empty());
    assert_eq!(state.payload().capacity(), 0);
}

#[tokio::test]
async fn test_write_buffer_multiple_chunks_finalize() {
    let mut env = setup_write_buffer_env().await;
    let commit_seq = 8;
    let total_len = 5;
    let payload_buffer = payload_buffer_pda(
        &env.writer.pubkey(),
        &env.delegated.pubkey().to_bytes(),
    );

    {
        write_buffer(
            &mut env.banks,
            &env.payer,
            &env.writer,
            env.delegated.pubkey().to_bytes(),
            WriteBufferArgs {
                buffer_id: env.delegated.pubkey().to_bytes(),
                generation: commit_seq as u64,
                total_len,
                offset: 0,
                chunk: vec![1, 2],
            },
        )
        .await
        .unwrap();

        let payload_buffer_account = env
            .banks
            .get_account(payload_buffer)
            .await
            .unwrap()
            .unwrap();
        let state =
            PayloadBuffer::decode(&payload_buffer_account.data).unwrap();
        assert!(
            payload_buffer_account.lamports
                >= Rent::default()
                    .minimum_balance(payload_buffer_account.data.len())
        );
        let payload = state.payload();
        assert_eq!(payload.len(), 2);
        assert_eq!(payload.capacity(), total_len as usize);
        assert_eq!(payload.as_slice(), &[1, 2]);

        let payload_start = PayloadBuffer::OFFSET_PAYLOAD_BYTES;
        let written_end = payload_start + 2;
        let capacity_end = payload_start + total_len as usize;
        assert_eq!(
            &payload_buffer_account.data[payload_start..written_end],
            &[1, 2]
        );
        assert!(payload_buffer_account.data[written_end..capacity_end]
            .iter()
            .all(|byte| *byte == 0));
        assert!(!state.finalized());
        assert_eq!(*state.data_hash(), [0; 32]);
    }

    {
        write_buffer(
            &mut env.banks,
            &env.payer,
            &env.writer,
            env.delegated.pubkey().to_bytes(),
            WriteBufferArgs {
                buffer_id: env.delegated.pubkey().to_bytes(),
                generation: commit_seq as u64,
                total_len,
                offset: 2,
                chunk: vec![3, 4, 5],
            },
        )
        .await
        .unwrap();

        let payload_buffer_account = env
            .banks
            .get_account(payload_buffer)
            .await
            .unwrap()
            .unwrap();
        let state =
            PayloadBuffer::decode(&payload_buffer_account.data).unwrap();
        let payload = state.payload();
        assert_eq!(payload.len(), total_len as usize);
        assert_eq!(payload.capacity(), total_len as usize);
        assert_eq!(payload.as_slice(), &[1, 2, 3, 4, 5]);

        let payload_start = PayloadBuffer::OFFSET_PAYLOAD_BYTES;
        let payload_end = payload_start + total_len as usize;
        assert_eq!(
            &payload_buffer_account.data[payload_start..payload_end],
            &[1, 2, 3, 4, 5]
        );
        assert!(state.finalized());
        assert_eq!(*state.data_hash(), account_data_hash(&[1, 2, 3, 4, 5]));
    }
}

#[tokio::test]
async fn test_write_buffer_grows_payload_span_past_initial_capacity() {
    let mut env = setup_write_buffer_env().await;
    let commit_seq = 15;
    let payload_buffer = payload_buffer_pda(
        &env.writer.pubkey(),
        &env.delegated.pubkey().to_bytes(),
    );
    let initial_payload_capacity = PayloadBuffer::MAX_INITIAL_PAYLOAD_LEN;
    let total_len = initial_payload_capacity + 11;
    let final_data_len =
        PayloadBuffer::account_data_len_for_payload_capacity(total_len)
            .unwrap();
    let first_write_len = initial_payload_capacity - 3;
    let mut expected = Vec::with_capacity(total_len);
    let mut offset = 0;

    println!("total_len: {total_len}, first_write_len: {first_write_len}");

    while offset < first_write_len {
        let chunk_len = (first_write_len - offset).min(512);
        let chunk = (offset..offset + chunk_len)
            .map(|value| (value % u8::MAX as usize) as u8)
            .collect::<Vec<_>>();
        expected.extend_from_slice(&chunk);

        write_buffer(
            &mut env.banks,
            &env.payer,
            &env.writer,
            env.delegated.pubkey().to_bytes(),
            WriteBufferArgs {
                buffer_id: env.delegated.pubkey().to_bytes(),
                generation: commit_seq as u64,
                total_len: total_len as u32,
                offset: offset as u32,
                chunk,
            },
        )
        .await
        .unwrap();

        offset += chunk_len;
    }

    assert_eq!(offset, first_write_len);

    let payload_buffer_account = env
        .banks
        .get_account(payload_buffer)
        .await
        .unwrap()
        .unwrap();
    let state = PayloadBuffer::decode(&payload_buffer_account.data).unwrap();
    assert!(
        payload_buffer_account.lamports
            >= Rent::default().minimum_balance(final_data_len)
    );
    let payload = state.payload();
    assert_eq!(payload.len(), expected.len());
    assert_eq!(payload.capacity(), initial_payload_capacity);
    assert_eq!(payload.as_slice(), expected.as_slice());

    let payload_start = PayloadBuffer::OFFSET_PAYLOAD_BYTES;
    let written_end = payload_start + expected.len();
    let capacity_end = payload_start + initial_payload_capacity;
    assert_eq!(
        &payload_buffer_account.data[payload_start..written_end],
        expected.as_slice()
    );
    assert!(payload_buffer_account.data[written_end..capacity_end]
        .iter()
        .all(|byte| *byte == 0));
    assert!(!state.finalized());

    let crossing_chunk = vec![7, 8, 9, 10, 11];
    write_buffer(
        &mut env.banks,
        &env.payer,
        &env.writer,
        env.delegated.pubkey().to_bytes(),
        WriteBufferArgs {
            buffer_id: env.delegated.pubkey().to_bytes(),
            generation: commit_seq as u64,
            total_len: total_len as u32,
            offset: first_write_len as u32,
            chunk: crossing_chunk.clone(),
        },
    )
    .await
    .unwrap();
    expected.extend_from_slice(&crossing_chunk);

    let payload_buffer_account = env
        .banks
        .get_account(payload_buffer)
        .await
        .unwrap()
        .unwrap();
    let state = PayloadBuffer::decode(&payload_buffer_account.data).unwrap();
    let payload = state.payload();
    assert_eq!(payload.len(), expected.len());
    assert_eq!(payload.capacity(), total_len);
    assert_eq!(payload.as_slice(), expected.as_slice());

    let payload_start = PayloadBuffer::OFFSET_PAYLOAD_BYTES;
    let written_end = payload_start + expected.len();
    let capacity_end = payload_start + total_len;
    assert_eq!(
        &payload_buffer_account.data[payload_start..written_end],
        expected.as_slice()
    );
    assert!(payload_buffer_account.data[written_end..capacity_end]
        .iter()
        .all(|byte| *byte == 0));
    assert!(!state.finalized());
}

#[tokio::test]
async fn test_write_buffer_duplicate_retry() {
    let mut env = setup_write_buffer_env().await;
    let commit_seq = 9;
    let first_chunk = vec![1, 2];

    write_buffer(
        &mut env.banks,
        &env.payer,
        &env.writer,
        env.delegated.pubkey().to_bytes(),
        WriteBufferArgs {
            buffer_id: env.delegated.pubkey().to_bytes(),
            generation: commit_seq as u64,
            total_len: 4,
            offset: 0,
            chunk: first_chunk.clone(),
        },
    )
    .await
    .unwrap();

    write_buffer(
        &mut env.banks,
        &env.payer,
        &env.writer,
        env.delegated.pubkey().to_bytes(),
        WriteBufferArgs {
            buffer_id: env.delegated.pubkey().to_bytes(),
            generation: commit_seq as u64,
            total_len: 4,
            offset: 0,
            chunk: first_chunk,
        },
    )
    .await
    .unwrap();

    let payload_buffer = payload_buffer_pda(
        &env.writer.pubkey(),
        &env.delegated.pubkey().to_bytes(),
    );
    let payload_buffer_account = env
        .banks
        .get_account(payload_buffer)
        .await
        .unwrap()
        .unwrap();
    let state = PayloadBuffer::decode(&payload_buffer_account.data).unwrap();
    let payload = state.payload();
    assert_eq!(payload.len(), 2);
    assert_eq!(payload.capacity(), 4);
    assert_eq!(payload.as_slice(), &[1, 2]);

    let payload_start = PayloadBuffer::OFFSET_PAYLOAD_BYTES;
    let written_end = payload_start + 2;
    let capacity_end = payload_start + 4;
    assert_eq!(
        &payload_buffer_account.data[payload_start..written_end],
        &[1, 2]
    );
    assert!(payload_buffer_account.data[written_end..capacity_end]
        .iter()
        .all(|byte| *byte == 0));
    assert!(!state.finalized());
}

#[tokio::test]
async fn test_write_buffer_reuses_capacity_for_newer_generation() {
    let mut env = setup_write_buffer_env().await;
    let buffer_id = [0x2a; 32];
    let payload_buffer = payload_buffer_pda(&env.writer.pubkey(), &buffer_id);

    write_buffer(
        &mut env.banks,
        &env.payer,
        &env.writer,
        buffer_id,
        WriteBufferArgs {
            buffer_id,
            generation: 1,
            total_len: 5,
            offset: 0,
            chunk: vec![1, 2, 3, 4, 5],
        },
    )
    .await
    .unwrap();
    let first_data_len = env
        .banks
        .get_account(payload_buffer)
        .await
        .unwrap()
        .unwrap()
        .data
        .len();

    write_buffer(
        &mut env.banks,
        &env.payer,
        &env.writer,
        buffer_id,
        WriteBufferArgs {
            buffer_id,
            generation: 2,
            total_len: 2,
            offset: 0,
            chunk: vec![9, 8],
        },
    )
    .await
    .unwrap();

    let account = env
        .banks
        .get_account(payload_buffer)
        .await
        .unwrap()
        .unwrap();
    let state = PayloadBuffer::decode(&account.data).unwrap();
    assert_eq!(account.data.len(), first_data_len);
    assert_eq!(state.generation(), 2);
    assert_eq!(state.total_len(), 2);
    assert_eq!(state.payload().len(), 2);
    assert_eq!(state.payload().capacity(), 5);
    assert_eq!(state.payload().as_slice(), &[9, 8]);
    assert!(state.finalized());

    assert!(write_buffer(
        &mut env.banks,
        &env.payer,
        &env.writer,
        buffer_id,
        WriteBufferArgs {
            buffer_id,
            generation: 1,
            total_len: 1,
            offset: 0,
            chunk: vec![7],
        },
    )
    .await
    .is_err());
}

#[tokio::test]
async fn test_write_buffer_rejects_mismatched_duplicate_retry() {
    let mut env = setup_write_buffer_env().await;
    let commit_seq = 10;

    write_buffer(
        &mut env.banks,
        &env.payer,
        &env.writer,
        env.delegated.pubkey().to_bytes(),
        WriteBufferArgs {
            buffer_id: env.delegated.pubkey().to_bytes(),
            generation: commit_seq as u64,
            total_len: 4,
            offset: 0,
            chunk: vec![1, 2],
        },
    )
    .await
    .unwrap();

    let result = write_buffer(
        &mut env.banks,
        &env.payer,
        &env.writer,
        env.delegated.pubkey().to_bytes(),
        WriteBufferArgs {
            buffer_id: env.delegated.pubkey().to_bytes(),
            generation: commit_seq as u64,
            total_len: 4,
            offset: 0,
            chunk: vec![1, 9],
        },
    )
    .await;

    assert!(result.is_err());
}

#[tokio::test]
async fn test_write_buffer_rejects_wrong_offset() {
    let mut env = setup_write_buffer_env().await;

    let result = write_buffer(
        &mut env.banks,
        &env.payer,
        &env.writer,
        env.delegated.pubkey().to_bytes(),
        WriteBufferArgs {
            buffer_id: env.delegated.pubkey().to_bytes(),
            generation: 11,
            total_len: 4,
            offset: 1,
            chunk: vec![1, 2],
        },
    )
    .await;

    assert!(result.is_err());
}

#[tokio::test]
async fn test_write_buffer_rejects_oversized_total_len() {
    let mut env = setup_write_buffer_env().await;

    let result = write_buffer(
        &mut env.banks,
        &env.payer,
        &env.writer,
        env.delegated.pubkey().to_bytes(),
        WriteBufferArgs {
            buffer_id: env.delegated.pubkey().to_bytes(),
            generation: 12,
            total_len: PayloadBuffer::MAX_TOTAL_PAYLOAD_LEN + 1,
            offset: 0,
            chunk: vec![1],
        },
    )
    .await;

    assert!(result.is_err());
}

#[tokio::test]
async fn test_write_buffer_rejects_post_finalize_mutation() {
    let mut env = setup_write_buffer_env().await;
    let commit_seq = 13;
    let data = vec![1, 2, 3];

    write_buffer(
        &mut env.banks,
        &env.payer,
        &env.writer,
        env.delegated.pubkey().to_bytes(),
        WriteBufferArgs {
            buffer_id: env.delegated.pubkey().to_bytes(),
            generation: commit_seq as u64,
            total_len: data.len() as u32,
            offset: 0,
            chunk: data.clone(),
        },
    )
    .await
    .unwrap();

    write_buffer(
        &mut env.banks,
        &env.payer,
        &env.writer,
        env.delegated.pubkey().to_bytes(),
        WriteBufferArgs {
            buffer_id: env.delegated.pubkey().to_bytes(),
            generation: commit_seq as u64,
            total_len: data.len() as u32,
            offset: 0,
            chunk: data,
        },
    )
    .await
    .unwrap();

    let result = write_buffer(
        &mut env.banks,
        &env.payer,
        &env.writer,
        env.delegated.pubkey().to_bytes(),
        WriteBufferArgs {
            buffer_id: env.delegated.pubkey().to_bytes(),
            generation: commit_seq as u64,
            total_len: 3,
            offset: 3,
            chunk: vec![4],
        },
    )
    .await;

    assert!(result.is_err());
}

#[tokio::test]
async fn test_write_buffer_rejects_wrong_authority_for_buffer() {
    let mut env = setup_write_buffer_env().await;
    let commit_seq = 14;
    let wrong_authority = Keypair::new();
    fund_account(&mut env.banks, &env.payer, &wrong_authority.pubkey()).await;

    let mut ix = write_buffer_instruction(
        env.payer.pubkey(),
        env.writer.pubkey(),
        WriteBufferArgs {
            buffer_id: env.delegated.pubkey().to_bytes(),
            generation: commit_seq as u64,
            total_len: 2,
            offset: 0,
            chunk: vec![1, 2],
        },
    );

    // use wrong_authority as authority
    ix.accounts[1].pubkey = wrong_authority.pubkey();

    let blockhash = fresh_blockhash(&mut env.banks).await;
    let tx = Transaction::new_signed_with_payer(
        &[ix],
        Some(&env.payer.pubkey()),
        &[&env.payer, &wrong_authority],
        blockhash,
    );

    assert!(env.banks.process_transaction(tx).await.is_err());
}

struct WriteBufferEnv {
    banks: BanksClient,
    payer: Keypair,
    writer: Keypair,
    delegated: Keypair,
}

async fn setup_write_buffer_env() -> WriteBufferEnv {
    let (mut banks, payer, _authority, _blockhash) =
        setup_program_test_env().await;
    let writer = Keypair::new();
    let delegated = Keypair::new();
    fund_account(&mut banks, &payer, &writer.pubkey()).await;
    create_delegated_account(&mut banks, &payer, &delegated).await;

    WriteBufferEnv {
        banks,
        payer,
        writer,
        delegated,
    }
}

async fn create_delegated_account(
    banks: &mut BanksClient,
    payer: &Keypair,
    delegated: &Keypair,
) {
    let lamports = Rent::default().minimum_balance(8);
    let ix = system_instruction::create_account(
        &payer.pubkey(),
        &delegated.pubkey(),
        lamports,
        8,
        &dpi::ID,
    );
    let blockhash = fresh_blockhash(banks).await;
    let tx = Transaction::new_signed_with_payer(
        &[ix],
        Some(&payer.pubkey()),
        &[payer, delegated],
        blockhash,
    );

    banks.process_transaction(tx).await.unwrap();
}

async fn fund_account(
    banks: &mut BanksClient,
    payer: &Keypair,
    account: &Pubkey,
) {
    let ix = system_instruction::transfer(
        &payer.pubkey(),
        account,
        LAMPORTS_PER_SOL,
    );
    let blockhash = fresh_blockhash(banks).await;
    let tx = Transaction::new_signed_with_payer(
        &[ix],
        Some(&payer.pubkey()),
        &[payer],
        blockhash,
    );

    banks.process_transaction(tx).await.unwrap();
}

async fn write_buffer(
    banks: &mut BanksClient,
    payer: &Keypair,
    authority: &Keypair,
    buffer_id: [u8; 32],
    args: WriteBufferArgs,
) -> Result<(), BanksClientError> {
    debug_assert_eq!(args.buffer_id, buffer_id);
    let ix = write_buffer_instruction(payer.pubkey(), authority.pubkey(), args);
    let blockhash = fresh_blockhash(banks).await;
    let tx = Transaction::new_signed_with_payer(
        &[ix],
        Some(&payer.pubkey()),
        &[payer, authority],
        blockhash,
    );

    banks.process_transaction(tx).await
}

async fn fresh_blockhash(banks: &mut BanksClient) -> Hash {
    let latest_blockhash = banks.get_latest_blockhash().await.unwrap();
    banks
        .get_new_latest_blockhash(&latest_blockhash)
        .await
        .unwrap()
}

fn account_data_hash(data: &[u8]) -> [u8; 32] {
    solana_sha256_hasher::hashv(&[b"magicblock.account_data.v1", data])
        .to_bytes()
}
