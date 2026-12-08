use delegation_program::solana_program;
use delegation_program_interface as dpi;
use dpi::{
    ephemeral_balance_seeds_from_payer,
    legacy::{
        args::DelegateEphemeralBalanceArgs,
        pda::{
            delegation_metadata_pda_from_delegated_account,
            delegation_record_pda_from_delegated_account,
            ephemeral_balance_pda_from_payer, fees_vault_pda,
            validator_fees_vault_pda_from_validator,
        },
        state::DelegationRecord,
    },
};
use solana_program::{hash::Hash, native_token::LAMPORTS_PER_SOL, rent::Rent};
use solana_program_test::{BanksClient, ProgramTest};
use solana_sdk::{
    account::{Account, ReadableAccount},
    instruction::InstructionError,
    pubkey::Pubkey,
    signature::{Keypair, Signer},
    transaction::{Transaction, TransactionError},
};
use solana_sdk_ids::system_program;

use crate::fixtures::{
    create_delegation_metadata_data, create_delegation_record_data,
    TEST_AUTHORITY,
};

#[tokio::test]
async fn test_top_up_ephemeral_balance() {
    // Setup
    let (banks, payer, _, blockhash) = setup_program_test_env().await;

    let ix = dpi::legacy::instruction_builder::top_up_ephemeral_balance(
        payer.pubkey(),
        payer.pubkey(),
        None,
        None,
    );
    let tx = Transaction::new_signed_with_payer(
        &[ix],
        Some(&payer.pubkey()),
        &[&payer],
        blockhash,
    );
    let res = banks.process_transaction(tx).await;
    assert!(res.is_ok());

    // Check account exists and it's owned by the system program
    let ephemeral_balance_pda =
        ephemeral_balance_pda_from_payer(&payer.pubkey(), 0);
    let balance_account = banks
        .get_account(ephemeral_balance_pda)
        .await
        .unwrap()
        .unwrap();

    assert_eq!(balance_account.owner, system_program::id());
    assert!(balance_account.lamports > 0);
}

#[tokio::test]
async fn test_top_up_ephemeral_balance_for_pubkey() {
    // Setup
    let (banks, payer, _, blockhash) = setup_program_test_env().await;

    let pubkey = Keypair::new().pubkey();

    let ix = dpi::legacy::instruction_builder::top_up_ephemeral_balance(
        payer.pubkey(),
        pubkey,
        None,
        None,
    );
    let tx = Transaction::new_signed_with_payer(
        &[ix],
        Some(&payer.pubkey()),
        &[&payer],
        blockhash,
    );
    let res = banks.process_transaction(tx).await;
    assert!(res.is_ok());

    // Check account exists and it's owned by the system program
    let ephemeral_balance_pda = ephemeral_balance_pda_from_payer(&pubkey, 0);
    let balance_account = banks
        .get_account(ephemeral_balance_pda)
        .await
        .unwrap()
        .unwrap();

    assert_eq!(balance_account.owner, system_program::id());
    assert!(balance_account.lamports > 0);
}

#[tokio::test]
async fn test_top_up_ephemeral_balance_and_delegate() {
    // Setup
    let (banks, payer, _, blockhash) = setup_program_test_env().await;

    // Top-up Ix
    let ix = dpi::legacy::instruction_builder::top_up_ephemeral_balance(
        payer.pubkey(),
        payer.pubkey(),
        None,
        None,
    );
    // Delegate ephemeral balance Ix
    let delegate_ix =
        dpi::legacy::instruction_builder::delegate_ephemeral_balance(
            payer.pubkey(),
            payer.pubkey(),
            DelegateEphemeralBalanceArgs::default(),
        );

    let tx = Transaction::new_signed_with_payer(
        &[ix, delegate_ix],
        Some(&payer.pubkey()),
        &[&payer],
        blockhash,
    );
    let res = banks.process_transaction(tx).await;
    assert!(res.is_ok());

    // Check account exists and it's owned by the delegation program (delegated)
    let ephemeral_balance_pda =
        ephemeral_balance_pda_from_payer(&payer.pubkey(), 0);
    let balance_account = banks
        .get_account(ephemeral_balance_pda)
        .await
        .unwrap()
        .unwrap();

    assert_eq!(balance_account.owner, dpi::id());
    assert!(balance_account.lamports > 0);

    // Check the delegation record PDA has system program as owner
    let delegation_record_pda =
        delegation_record_pda_from_delegated_account(&ephemeral_balance_pda);
    let delegation_record_account = banks
        .get_account(delegation_record_pda)
        .await
        .unwrap()
        .unwrap();
    let delegation_record =
        DelegationRecord::try_from_bytes_with_discriminator(
            &delegation_record_account.data,
        )
        .unwrap();
    assert_eq!(delegation_record.owner, system_program::id());
}

#[tokio::test]
async fn test_top_up_ephemeral_balance_and_delegate_for_pubkey() {
    // Setup
    let (banks, payer, _, blockhash) = setup_program_test_env().await;

    let key = Keypair::new();
    let pubkey = key.pubkey();

    // Top-up Ix
    let ix = dpi::legacy::instruction_builder::top_up_ephemeral_balance(
        payer.pubkey(),
        pubkey,
        None,
        None,
    );
    // Delegate ephemeral balance Ix
    let delegate_ix =
        dpi::legacy::instruction_builder::delegate_ephemeral_balance(
            payer.pubkey(),
            pubkey,
            DelegateEphemeralBalanceArgs::default(),
        );

    let tx = Transaction::new_signed_with_payer(
        &[ix, delegate_ix],
        Some(&payer.pubkey()),
        &[&payer, &key],
        blockhash,
    );
    let res = banks.process_transaction(tx).await;
    assert!(res.is_ok());

    // Check the accounts exists and it's owned by the delegation program
    let ephemeral_balance_pda = ephemeral_balance_pda_from_payer(&pubkey, 0);
    let balance_account = banks
        .get_account(ephemeral_balance_pda)
        .await
        .unwrap()
        .unwrap();

    assert_eq!(balance_account.owner, dpi::id());
    assert!(balance_account.lamports > 0);
}

#[tokio::test]
async fn test_undelegate() {
    // Setup
    let (banks, _, payer_alt, blockhash) = setup_program_test_env().await;
    let validator = crate::fixtures::keypair_from_bytes(&TEST_AUTHORITY);

    let ephemeral_balance_pda =
        ephemeral_balance_pda_from_payer(&payer_alt.pubkey(), 0);
    let ephemeral_balance_owner = banks
        .get_account(ephemeral_balance_pda)
        .await
        .unwrap()
        .unwrap()
        .owner;

    assert_eq!(ephemeral_balance_owner, dpi::id());

    // Undelegate ephemeral balance Ix
    let ix = dpi::legacy::instruction_builder::undelegate(
        validator.pubkey(),
        ephemeral_balance_pda,
        system_program::id(),
        validator.pubkey(),
    );

    let tx = Transaction::new_signed_with_payer(
        &[ix],
        Some(&validator.pubkey()),
        &[&validator],
        blockhash,
    );
    let res = banks.process_transaction(tx).await;
    assert!(res.is_ok());

    // Assert that the ephemeral balance account still exists but is now owned by the system program
    let ephemeral_balance_account =
        banks.get_account(ephemeral_balance_pda).await.unwrap();
    assert!(ephemeral_balance_account.is_some());

    let actual_owner = *ephemeral_balance_account.unwrap().owner();
    assert_eq!(actual_owner, system_program::id());
}

#[tokio::test]
async fn test_undelegate_and_close() {
    // Setup
    let (banks, _, payer_alt, blockhash) = setup_program_test_env().await;

    let validator = crate::fixtures::keypair_from_bytes(&TEST_AUTHORITY);

    let ephemeral_balance_pda =
        ephemeral_balance_pda_from_payer(&payer_alt.pubkey(), 0);

    let prev_payer_lamports = banks
        .get_account(payer_alt.pubkey())
        .await
        .unwrap()
        .unwrap()
        .lamports;

    let ephemeral_balance_lamports = banks
        .get_account(ephemeral_balance_pda)
        .await
        .unwrap()
        .unwrap()
        .lamports;

    // Undelegate ephemeral balance Ix
    let ix = dpi::legacy::instruction_builder::undelegate(
        validator.pubkey(),
        ephemeral_balance_pda,
        system_program::id(),
        validator.pubkey(),
    );

    let ix_close = dpi::legacy::instruction_builder::close_ephemeral_balance(
        payer_alt.pubkey(),
        0,
    );

    let tx = Transaction::new_signed_with_payer(
        &[ix, ix_close],
        Some(&validator.pubkey()),
        &[&validator, &payer_alt],
        blockhash,
    );
    let res = banks.process_transaction(tx).await;
    assert!(res.is_ok());

    // Assert that the ephemeral balance account is closed
    let ephemeral_balance_account =
        banks.get_account(ephemeral_balance_pda).await.unwrap();
    assert!(ephemeral_balance_account.is_none());

    let payer_lamports = banks
        .get_account(payer_alt.pubkey())
        .await
        .unwrap()
        .unwrap()
        .lamports;
    assert_eq!(
        payer_lamports,
        prev_payer_lamports + ephemeral_balance_lamports
    );
}

#[tokio::test]
async fn test_top_up_rejects_invalid_escrow_owner() {
    assert_top_up_rejects_invalid_escrow(
        Pubkey::new_unique(),
        vec![],
        InstructionError::InvalidAccountOwner,
    )
    .await;
}

#[tokio::test]
async fn test_top_up_rejects_non_empty_escrow_data() {
    assert_top_up_rejects_invalid_escrow(
        system_program::id(),
        vec![1],
        InstructionError::InvalidAccountData,
    )
    .await;
}

async fn assert_top_up_rejects_invalid_escrow(
    owner: Pubkey,
    data: Vec<u8>,
    expected: InstructionError,
) {
    let mut program_test = ProgramTest::default();
    program_test.prefer_bpf(true);
    program_test.add_program("delegation_program", dpi::ID, None);

    let payer = Keypair::new();
    let escrow_pda = ephemeral_balance_pda_from_payer(&payer.pubkey(), 0);
    program_test.add_account(
        payer.pubkey(),
        Account {
            lamports: 10 * LAMPORTS_PER_SOL,
            data: vec![],
            owner: system_program::id(),
            executable: false,
            rent_epoch: 0,
        },
    );
    program_test.add_account(
        escrow_pda,
        Account {
            lamports: LAMPORTS_PER_SOL,
            data,
            owner,
            executable: false,
            rent_epoch: 0,
        },
    );

    let (banks, _, blockhash) = program_test.start().await;
    let ix = dpi::legacy::instruction_builder::top_up_ephemeral_balance(
        payer.pubkey(),
        payer.pubkey(),
        Some(LAMPORTS_PER_SOL),
        Some(0),
    );
    let tx = Transaction::new_signed_with_payer(
        &[ix],
        Some(&payer.pubkey()),
        &[&payer],
        blockhash,
    );

    let err = banks.process_transaction(tx).await.unwrap_err().unwrap();
    assert_eq!(err, TransactionError::InstructionError(0, expected));
}

async fn setup_program_test_env() -> (BanksClient, Keypair, Keypair, Hash) {
    let mut program_test =
        ProgramTest::new("delegation_program", dpi::ID, None);
    program_test.prefer_bpf(true);

    let payer_alt = Keypair::new();
    let validator = crate::fixtures::keypair_from_bytes(&TEST_AUTHORITY);

    program_test.add_account(
        payer_alt.pubkey(),
        Account {
            lamports: LAMPORTS_PER_SOL,
            data: vec![],
            owner: system_program::id(),
            executable: false,
            rent_epoch: 0,
        },
    );

    setup_ephemeral_balance(&mut program_test, &validator, &payer_alt).await;

    // Setup the validator keypair
    program_test.add_account(
        validator.pubkey(),
        Account {
            lamports: LAMPORTS_PER_SOL,
            data: vec![],
            owner: system_program::id(),
            executable: false,
            rent_epoch: 0,
        },
    );

    // Setup the protocol fees vault
    program_test.add_account(
        fees_vault_pda(),
        Account {
            lamports: Rent::default().minimum_balance(0),
            data: vec![],
            owner: dpi::id(),
            executable: false,
            rent_epoch: 0,
        },
    );

    // Setup the validator fees vault
    program_test.add_account(
        validator_fees_vault_pda_from_validator(&validator.pubkey()),
        Account {
            lamports: LAMPORTS_PER_SOL,
            data: vec![],
            owner: dpi::id(),
            executable: false,
            rent_epoch: 0,
        },
    );

    let (banks, payer, blockhash) = program_test.start().await;
    (banks, payer, payer_alt, blockhash)
}

async fn setup_ephemeral_balance(
    program_test: &mut ProgramTest,
    validator: &Keypair,
    payer: &Keypair,
) {
    let ephemeral_balance_pda =
        ephemeral_balance_pda_from_payer(&payer.pubkey(), 0);

    // Setup the delegated account PDA
    program_test.add_account(
        ephemeral_balance_pda,
        Account {
            lamports: LAMPORTS_PER_SOL,
            data: vec![],
            owner: dpi::id(),
            executable: false,
            rent_epoch: 0,
        },
    );

    // Setup the delegated record PDA
    let delegation_record_data = create_delegation_record_data(
        validator.pubkey(),
        system_program::id(),
        Some(LAMPORTS_PER_SOL),
    );
    program_test.add_account(
        delegation_record_pda_from_delegated_account(&ephemeral_balance_pda),
        Account {
            lamports: Rent::default()
                .minimum_balance(delegation_record_data.len()),
            data: delegation_record_data,
            owner: dpi::id(),
            executable: false,
            rent_epoch: 0,
        },
    );

    // Setup the delegated account metadata PDA
    let delegation_metadata_data = create_delegation_metadata_data(
        validator.pubkey(),
        ephemeral_balance_seeds_from_payer!(payer.pubkey(), 0),
        true,
    );
    program_test.add_account(
        delegation_metadata_pda_from_delegated_account(&ephemeral_balance_pda),
        Account {
            lamports: Rent::default()
                .minimum_balance(delegation_metadata_data.len()),
            data: delegation_metadata_data,
            owner: dpi::id(),
            executable: false,
            rent_epoch: 0,
        },
    );
}
