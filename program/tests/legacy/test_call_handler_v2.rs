use delegation_program::solana_program;
use delegation_program_interface as dpi;
use dpi::{
    compat::borsh::{to_vec, BorshDeserialize, BorshSerialize},
    ephemeral_balance_seeds_from_payer,
    legacy::{
        args::CallHandlerArgs,
        pda::{
            commit_record_pda_from_delegated_account,
            commit_state_pda_from_delegated_account,
            delegation_metadata_pda_from_delegated_account,
            delegation_record_pda_from_delegated_account,
            ephemeral_balance_pda_from_payer, fees_vault_pda,
            validator_fees_vault_pda_from_validator,
        },
    },
};
use solana_program::{
    account_info::AccountInfo, entrypoint::ProgramResult, hash::Hash,
    instruction::AccountMeta, native_token::LAMPORTS_PER_SOL, program::invoke,
    program_error::ProgramError, rent::Rent,
};
use solana_program_test::{processor, read_file, BanksClient, ProgramTest};
use solana_sdk::{
    account::Account,
    instruction::InstructionError,
    pubkey::Pubkey,
    signature::{Keypair, Signer},
    transaction::{Transaction, TransactionError},
};
use solana_sdk_ids::system_program;
use solana_system_interface::instruction as system_instruction;

use crate::fixtures::{
    create_delegation_metadata_data, create_delegation_record_data,
    get_commit_record_account_data, get_delegation_metadata_data,
    get_delegation_record_data, DELEGATED_PDA_ID, DELEGATED_PDA_OWNER_ID,
    TEST_AUTHORITY,
};

const COMMIT_HANDLER_V2_DISCRIMINATOR: [u8; 4] = [1, 0, 3, 0];
const UNDELEGATE_HANDLER_V2_DISCRIMINATOR: [u8; 4] = [1, 0, 4, 0];

// Mimic counter from test_delegation program
#[derive(BorshSerialize, BorshDeserialize)]
#[borsh(crate = "dpi::compat::borsh")] // supported in borsh 1.0
pub struct Counter {
    pub count: u64,
}

async fn setup_delegated_pda(
    program_test: &mut ProgramTest,
    authority_pubkey: &Pubkey,
) {
    let state = to_vec(&Counter { count: 100 }).unwrap();
    // Setup a delegated PDA
    program_test.add_account(
        DELEGATED_PDA_ID,
        Account {
            lamports: LAMPORTS_PER_SOL,
            data: state,
            owner: dpi::id(),
            executable: false,
            rent_epoch: 0,
        },
    );

    // Setup the delegation record PDA
    let delegation_record_data =
        get_delegation_record_data(*authority_pubkey, None);
    program_test.add_account(
        delegation_record_pda_from_delegated_account(&DELEGATED_PDA_ID),
        Account {
            lamports: Rent::default()
                .minimum_balance(delegation_record_data.len()),
            data: delegation_record_data.clone(),
            owner: dpi::id(),
            executable: false,
            rent_epoch: 0,
        },
    );

    // Setup the delegated account metadata PDA
    let delegation_metadata_data =
        get_delegation_metadata_data(*authority_pubkey, Some(true));
    program_test.add_account(
        delegation_metadata_pda_from_delegated_account(&DELEGATED_PDA_ID),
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

async fn setup_commit_state(
    program_test: &mut ProgramTest,
    authority_pubkey: &Pubkey,
) {
    // Setup the commit state PDA
    let commit_state = to_vec(&Counter { count: 101 }).unwrap();
    program_test.add_account(
        commit_state_pda_from_delegated_account(&DELEGATED_PDA_ID),
        Account {
            lamports: LAMPORTS_PER_SOL,
            data: commit_state,
            owner: dpi::id(),
            executable: false,
            rent_epoch: 0,
        },
    );

    let commit_record_data = get_commit_record_account_data(*authority_pubkey);
    program_test.add_account(
        commit_record_pda_from_delegated_account(&DELEGATED_PDA_ID),
        Account {
            lamports: Rent::default().minimum_balance(commit_record_data.len()),
            data: commit_record_data,
            owner: dpi::id(),
            executable: false,
            rent_epoch: 0,
        },
    );
}

async fn setup_invalid_escrow_account(
    program_test: &mut ProgramTest,
    authority_pubkey: &Pubkey,
) {
    let ephemeral_balance_pda =
        ephemeral_balance_pda_from_payer(&DELEGATED_PDA_ID, 0);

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
        *authority_pubkey,
        dpi::id(),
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
        *authority_pubkey,
        ephemeral_balance_seeds_from_payer!(DELEGATED_PDA_ID, 0),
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

async fn setup_delegated_ephemeral_balance(
    program_test: &mut ProgramTest,
    validator: &Keypair,
    payer: &Keypair,
) {
    let ephemeral_balance_pda =
        ephemeral_balance_pda_from_payer(&payer.pubkey(), 1);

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

async fn setup_ephemeral_balance(
    program_test: &mut ProgramTest,
    payer: &Keypair,
) {
    let ephemeral_balance_pda =
        ephemeral_balance_pda_from_payer(&payer.pubkey(), 2);

    // Setup the delegated account PDA
    program_test.add_account(
        ephemeral_balance_pda,
        Account {
            lamports: LAMPORTS_PER_SOL,
            data: vec![],
            owner: system_program::id(),
            executable: false,
            rent_epoch: 0,
        },
    );
}

async fn setup_program_test_env() -> (BanksClient, Keypair, Keypair, Hash) {
    let mut program_test =
        ProgramTest::new("delegation_program", dpi::ID, None);
    program_test.prefer_bpf(true);

    let payer = Keypair::new();
    let validator = crate::fixtures::keypair_from_bytes(&TEST_AUTHORITY);

    // Setup authority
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

    // Setup necessary accounts
    setup_delegated_pda(&mut program_test, &validator.pubkey()).await;
    setup_commit_state(&mut program_test, &validator.pubkey()).await;
    setup_invalid_escrow_account(&mut program_test, &validator.pubkey()).await;
    setup_delegated_ephemeral_balance(&mut program_test, &validator, &payer)
        .await;
    setup_ephemeral_balance(&mut program_test, &payer).await;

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

    // Setup program to test delegation
    let data = read_file(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/buffers/test_delegation.so"
    ));
    program_test.add_account(
        DELEGATED_PDA_OWNER_ID,
        Account {
            lamports: Rent::default().minimum_balance(data.len()).max(1),
            data,
            owner: solana_sdk::bpf_loader::id(),
            executable: true,
            rent_epoch: 0,
        },
    );

    let (banks, _, blockhash) = program_test.start().await;
    (banks, payer, validator, blockhash)
}

/// Test call_handler_v2 in finalize context
#[tokio::test]
async fn test_finalize_call_handler_v2() {
    const PRIZE: u64 = LAMPORTS_PER_SOL / 1000;

    let (banks, payer, validator, blockhash) = setup_program_test_env().await;

    let transfer_destination = Keypair::new();
    let finalize_ix = dpi::legacy::instruction_builder::finalize(
        validator.pubkey(),
        DELEGATED_PDA_ID,
    );
    let call_handler_v2_ix = dpi::legacy::instruction_builder::call_handler_v2(
        validator.pubkey(),
        DELEGATED_PDA_OWNER_ID, // destination program
        DELEGATED_PDA_OWNER_ID, // source program
        payer.pubkey(),         // escrow authority
        vec![
            AccountMeta::new(transfer_destination.pubkey(), false),
            AccountMeta::new_readonly(system_program::id(), false),
        ],
        CallHandlerArgs {
            escrow_index: 2, // undelegated escrow index
            data: [
                COMMIT_HANDLER_V2_DISCRIMINATOR.to_vec(),
                to_vec(&PRIZE).unwrap(),
            ]
            .concat(),
        },
    );

    let tx = Transaction::new_signed_with_payer(
        &[finalize_ix, call_handler_v2_ix],
        Some(&validator.pubkey()),
        &[&validator],
        blockhash,
    );
    let res = banks.process_transaction(tx).await;
    assert!(res.is_ok());

    // Prize transferred
    let transfer_destination = banks
        .get_account(transfer_destination.pubkey())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(transfer_destination.lamports, PRIZE);
}

/// Test call_handler_v2 in undelegate context
#[tokio::test]
async fn test_undelegate_call_handler_v2() {
    const PRIZE: u64 = LAMPORTS_PER_SOL / 1000;

    let (banks, payer, validator, blockhash) = setup_program_test_env().await;

    let transfer_destination = Keypair::new();
    let finalize_ix = dpi::legacy::instruction_builder::finalize(
        validator.pubkey(),
        DELEGATED_PDA_ID,
    );
    let undelegate_ix = dpi::legacy::instruction_builder::undelegate(
        validator.pubkey(),
        DELEGATED_PDA_ID,
        DELEGATED_PDA_OWNER_ID,
        validator.pubkey(),
    );
    let call_handler_v2_ix = dpi::legacy::instruction_builder::call_handler_v2(
        validator.pubkey(),
        DELEGATED_PDA_OWNER_ID, // destination program
        DELEGATED_PDA_OWNER_ID, // source program
        payer.pubkey(),         // escrow authority
        vec![
            AccountMeta::new(transfer_destination.pubkey(), false),
            AccountMeta::new(DELEGATED_PDA_ID, false),
            AccountMeta::new_readonly(system_program::id(), false),
        ],
        CallHandlerArgs {
            escrow_index: 2, // undelegated escrow index
            data: [
                UNDELEGATE_HANDLER_V2_DISCRIMINATOR.to_vec(),
                to_vec(&PRIZE).unwrap(),
            ]
            .concat(),
        },
    );

    let tx = Transaction::new_signed_with_payer(
        &[finalize_ix, undelegate_ix, call_handler_v2_ix],
        Some(&validator.pubkey()),
        &[&validator],
        blockhash,
    );

    let counter_before =
        banks.get_account(DELEGATED_PDA_ID).await.unwrap().unwrap();
    let counter_before = Counter::try_from_slice(&counter_before.data).unwrap();
    let res = banks.process_transaction(tx).await;
    assert!(res.is_ok());

    // Prize transferred
    let transfer_destination = banks
        .get_account(transfer_destination.pubkey())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(transfer_destination.lamports, PRIZE);

    let counter_after =
        banks.get_account(DELEGATED_PDA_ID).await.unwrap().unwrap();
    let counter_after = Counter::try_from_slice(&counter_after.data).unwrap();
    // Committing state from count 100 to 101, and then increasing in handler on 1
    assert_eq!(counter_before.count + 2, counter_after.count);
}

/// Testing call_handler_v2 in finalize context with invalid escrow
#[tokio::test]
async fn test_finalize_invalid_escrow_call_handler_v2() {
    // Setup
    let (banks, _, authority, blockhash) = setup_program_test_env().await;

    // Submit the finalize with handler tx
    let transfer_destination = Keypair::new();
    let finalize_ix = dpi::legacy::instruction_builder::finalize(
        authority.pubkey(),
        DELEGATED_PDA_ID,
    );
    let call_handler_v2_ix = dpi::legacy::instruction_builder::call_handler_v2(
        authority.pubkey(),
        DELEGATED_PDA_OWNER_ID, // destination program
        DELEGATED_PDA_OWNER_ID, // source program
        DELEGATED_PDA_ID,
        vec![AccountMeta::new(transfer_destination.pubkey(), false)],
        CallHandlerArgs {
            escrow_index: 0,
            data: COMMIT_HANDLER_V2_DISCRIMINATOR.to_vec(),
        },
    );
    let tx = Transaction::new_signed_with_payer(
        &[finalize_ix, call_handler_v2_ix],
        Some(&authority.pubkey()),
        &[&authority],
        blockhash,
    );
    let res = banks.process_transaction(tx).await;
    assert!(res
        .unwrap_err()
        .to_string()
        .contains("Invalid account owner"));
}

#[tokio::test]
async fn test_undelegate_invalid_escrow_call_handler_v2() {
    const PRIZE: u64 = LAMPORTS_PER_SOL / 1000;

    let (banks, _, authority, blockhash) = setup_program_test_env().await;

    // Submit the finalize with handler tx
    let destination = Keypair::new();
    let finalize_ix = dpi::legacy::instruction_builder::finalize(
        authority.pubkey(),
        DELEGATED_PDA_ID,
    );
    let finalize_call_handler_v2_ix =
        dpi::legacy::instruction_builder::call_handler_v2(
            authority.pubkey(),
            DELEGATED_PDA_OWNER_ID, // handler program
            DELEGATED_PDA_OWNER_ID, // source program
            DELEGATED_PDA_ID,
            vec![AccountMeta::new(destination.pubkey(), false)],
            CallHandlerArgs {
                escrow_index: 0,
                data: UNDELEGATE_HANDLER_V2_DISCRIMINATOR.to_vec(),
            },
        );

    let undelegate_ix = dpi::legacy::instruction_builder::undelegate(
        authority.pubkey(),
        DELEGATED_PDA_ID,
        DELEGATED_PDA_OWNER_ID,
        authority.pubkey(),
    );
    let undelegate_call_handler_v2_ix =
        dpi::legacy::instruction_builder::call_handler_v2(
            authority.pubkey(),
            DELEGATED_PDA_OWNER_ID, // handler program
            DELEGATED_PDA_OWNER_ID, // source program
            DELEGATED_PDA_ID,
            vec![AccountMeta::new(destination.pubkey(), false)],
            CallHandlerArgs {
                escrow_index: 0,
                data: [
                    UNDELEGATE_HANDLER_V2_DISCRIMINATOR.to_vec(),
                    to_vec(&PRIZE).unwrap(),
                ]
                .concat(),
            },
        );
    let tx = Transaction::new_signed_with_payer(
        &[
            finalize_ix,
            finalize_call_handler_v2_ix,
            undelegate_ix,
            undelegate_call_handler_v2_ix,
        ],
        Some(&authority.pubkey()),
        &[&authority],
        blockhash,
    );
    let res = banks.process_transaction(tx).await;
    assert!(res
        .unwrap_err()
        .to_string()
        .contains("Invalid account owner"));
}

#[derive(Clone, Copy)]
enum EscrowMutation {
    Assign,
    Allocate,
}

#[tokio::test]
async fn test_call_handler_v2_rejects_modified_escrow_owner() {
    assert_call_handler_v2_rejects_escrow_mutation(EscrowMutation::Assign)
        .await;
}

#[tokio::test]
async fn test_call_handler_v2_rejects_modified_escrow_data() {
    assert_call_handler_v2_rejects_escrow_mutation(EscrowMutation::Allocate)
        .await;
}

async fn assert_call_handler_v2_rejects_escrow_mutation(
    mutation: EscrowMutation,
) {
    let escrow_authority = Keypair::new().pubkey();
    let escrow_pda = ephemeral_balance_pda_from_payer(&escrow_authority, 0);

    let mut program_test = ProgramTest::default();
    program_test.prefer_bpf(true);
    program_test.add_program("delegation_program", dpi::ID, None);
    program_test.prefer_bpf(false);
    program_test.add_program(
        "callback-handler",
        DELEGATED_PDA_OWNER_ID,
        match mutation {
            EscrowMutation::Assign => processor!(handler_assign_escrow),
            EscrowMutation::Allocate => processor!(handler_allocate_escrow),
        },
    );
    program_test.prefer_bpf(true);

    let validator = crate::fixtures::keypair_from_bytes(&TEST_AUTHORITY);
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
        validator_fees_vault_pda_from_validator(&validator.pubkey()),
        Account {
            lamports: LAMPORTS_PER_SOL,
            data: vec![],
            owner: dpi::id(),
            executable: false,
            rent_epoch: 0,
        },
    );
    program_test.add_account(
        escrow_pda,
        Account {
            lamports: LAMPORTS_PER_SOL,
            data: vec![],
            owner: system_program::id(),
            executable: false,
            rent_epoch: 0,
        },
    );

    let (banks, _, blockhash) = program_test.start().await;
    let ix = dpi::legacy::instruction_builder::call_handler_v2(
        validator.pubkey(),
        DELEGATED_PDA_OWNER_ID,
        Pubkey::new_unique(),
        escrow_authority,
        vec![AccountMeta::new_readonly(system_program::id(), false)],
        CallHandlerArgs {
            escrow_index: 0,
            data: vec![],
        },
    );
    let tx = Transaction::new_signed_with_payer(
        &[ix],
        Some(&validator.pubkey()),
        &[&validator],
        blockhash,
    );

    let err = banks.process_transaction(tx).await.unwrap_err().unwrap();
    let expected = match mutation {
        EscrowMutation::Assign => InstructionError::InvalidAccountOwner,
        EscrowMutation::Allocate => InstructionError::AccountAlreadyInitialized,
    };
    assert_eq!(err, TransactionError::InstructionError(0, expected));

    let escrow_after = banks.get_account(escrow_pda).await.unwrap().unwrap();
    assert_eq!(escrow_after.owner, system_program::id());
    assert!(escrow_after.data.is_empty());
}

fn handler_assign_escrow(
    program_id: &Pubkey,
    accounts: &[AccountInfo],
    _data: &[u8],
) -> ProgramResult {
    mutate_escrow(program_id, accounts, EscrowMutation::Assign)
}

fn handler_allocate_escrow(
    program_id: &Pubkey,
    accounts: &[AccountInfo],
    _data: &[u8],
) -> ProgramResult {
    mutate_escrow(program_id, accounts, EscrowMutation::Allocate)
}

fn mutate_escrow(
    program_id: &Pubkey,
    accounts: &[AccountInfo],
    mutation: EscrowMutation,
) -> ProgramResult {
    let system_program_account = accounts
        .iter()
        .find(|a| *a.key == system_program::id())
        .ok_or(ProgramError::NotEnoughAccountKeys)?;
    let escrow_account = accounts
        .iter()
        .find(|a| a.is_signer)
        .ok_or(ProgramError::MissingRequiredSignature)?;

    let ix = match mutation {
        EscrowMutation::Assign => {
            system_instruction::assign(escrow_account.key, program_id)
        }
        EscrowMutation::Allocate => {
            system_instruction::allocate(escrow_account.key, 1)
        }
    };
    invoke(
        &ix,
        &[escrow_account.clone(), system_program_account.clone()],
    )
}
