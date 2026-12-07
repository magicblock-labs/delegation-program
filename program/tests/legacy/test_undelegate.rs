use delegation_program::solana_program;
use delegation_program_interface as dpi;
use dpi::{
    consts::EXTERNAL_UNDELEGATE_DISCRIMINATOR,
    error::DlpError,
    legacy::pda::{
        commit_record_pda_from_delegated_account,
        commit_state_pda_from_delegated_account,
        delegation_metadata_pda_from_delegated_account,
        delegation_record_pda_from_delegated_account, fees_vault_pda,
        validator_fees_vault_pda_from_validator,
    },
};
use solana_program::{
    account_info::AccountInfo,
    entrypoint::ProgramResult,
    hash::Hash,
    native_token::LAMPORTS_PER_SOL,
    program::{invoke, invoke_signed},
    program_error::ProgramError,
    pubkey::Pubkey,
    rent::Rent,
    sysvar::Sysvar,
};
use solana_program_test::{processor, read_file, BanksClient, ProgramTest};
use solana_sdk::{
    account::Account,
    instruction::InstructionError,
    signature::{Keypair, Signer},
    transaction::{Transaction, TransactionError},
};
use solana_sdk_ids::system_program;
use solana_system_interface::instruction as system_instruction;

use crate::fixtures::{
    get_commit_record_account_data, get_delegation_metadata_data,
    get_delegation_record_data, COMMIT_NEW_STATE_ACCOUNT_DATA,
    DELEGATED_PDA_ID, DELEGATED_PDA_OWNER_ID, TEST_AUTHORITY,
};

#[tokio::test]
async fn test_finalize_and_undelegate() {
    // Setup
    let (banks, _, authority, blockhash) = setup_program_test_env().await;

    // Retrieve the accounts
    let delegation_record_pda =
        delegation_record_pda_from_delegated_account(&DELEGATED_PDA_ID);
    let commit_state_pda =
        commit_state_pda_from_delegated_account(&DELEGATED_PDA_ID);

    // Save the new state data before undelegating
    let new_state_before_finalize =
        banks.get_account(commit_state_pda).await.unwrap().unwrap();
    let new_state_data_before_finalize = new_state_before_finalize.data.clone();

    // Create the finalize tx
    let ix_finalize = dpi::legacy::instruction_builder::finalize(
        authority.pubkey(),
        DELEGATED_PDA_ID,
    );

    // Create the undelegate tx
    let ix_undelegate = dpi::legacy::instruction_builder::undelegate(
        authority.pubkey(),
        DELEGATED_PDA_ID,
        DELEGATED_PDA_OWNER_ID,
        authority.pubkey(),
    );

    // Submit the transaction
    let tx = Transaction::new_signed_with_payer(
        &[ix_finalize, ix_undelegate],
        Some(&authority.pubkey()),
        &[&authority],
        blockhash,
    );
    let res = banks.process_transaction(tx).await;
    println!("{:?}", res);
    assert!(res.is_ok());

    // Assert the state_diff was closed
    let commit_state_account =
        banks.get_account(commit_state_pda).await.unwrap();
    assert!(commit_state_account.is_none());

    // Assert the delegation_record_pda was closed
    let delegation_record_account =
        banks.get_account(delegation_record_pda).await.unwrap();
    assert!(delegation_record_account.is_none());

    // Assert the delegated account seeds pda was closed
    let delegation_metadata_pda =
        delegation_metadata_pda_from_delegated_account(&DELEGATED_PDA_ID);
    let delegation_metadata_account =
        banks.get_account(delegation_metadata_pda).await.unwrap();
    assert!(delegation_metadata_account.is_none());

    // Assert that the account owner is now set to the owner program
    let pda_account =
        banks.get_account(DELEGATED_PDA_ID).await.unwrap().unwrap();
    assert!(pda_account.owner.eq(&DELEGATED_PDA_OWNER_ID));

    // Assert the delegated account contains the data from the new state
    assert_eq!(new_state_data_before_finalize, pda_account.data);
}

async fn setup_program_test_env() -> (BanksClient, Keypair, Keypair, Hash) {
    let mut program_test =
        ProgramTest::new("delegation_program", dpi::ID, None);
    program_test.prefer_bpf(true);
    let authority = crate::fixtures::keypair_from_bytes(&TEST_AUTHORITY);

    program_test.add_account(
        authority.pubkey(),
        Account {
            lamports: LAMPORTS_PER_SOL,
            data: vec![],
            owner: system_program::id(),
            executable: false,
            rent_epoch: 0,
        },
    );

    // Setup a delegated PDA
    program_test.add_account(
        DELEGATED_PDA_ID,
        Account {
            lamports: LAMPORTS_PER_SOL,
            data: vec![],
            owner: dpi::id(),
            executable: false,
            rent_epoch: 0,
        },
    );

    // Setup the delegated record PDA
    let delegation_record_data =
        get_delegation_record_data(authority.pubkey(), None);
    program_test.add_account(
        delegation_record_pda_from_delegated_account(&DELEGATED_PDA_ID),
        Account {
            lamports: Rent::default()
                .minimum_balance(delegation_record_data.len()),
            data: delegation_record_data,
            owner: dpi::id(),
            executable: false,
            rent_epoch: 0,
        },
    );

    // Setup the delegated metadata PDA
    let delegation_metadata_data =
        get_delegation_metadata_data(authority.pubkey(), Some(true));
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

    // Setup the committed state PDA
    program_test.add_account(
        commit_state_pda_from_delegated_account(&DELEGATED_PDA_ID),
        Account {
            lamports: LAMPORTS_PER_SOL,
            data: COMMIT_NEW_STATE_ACCOUNT_DATA.into(),
            owner: dpi::id(),
            executable: false,
            rent_epoch: 0,
        },
    );

    // Setup the commit state record PDA
    let commit_record_data = get_commit_record_account_data(authority.pubkey());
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

    // Setup program to test undelegation
    let data = read_file(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/buffers/test_delegation.so"
    ));
    program_test.add_account(
        DELEGATED_PDA_OWNER_ID,
        Account {
            lamports: Rent::default().minimum_balance(data.len()),
            data,
            owner: solana_sdk::bpf_loader::id(),
            executable: true,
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
        validator_fees_vault_pda_from_validator(&authority.pubkey()),
        Account {
            lamports: LAMPORTS_PER_SOL,
            data: vec![],
            owner: dpi::id(),
            executable: false,
            rent_epoch: 0,
        },
    );

    let (banks, payer, blockhash) = program_test.start().await;
    (banks, payer, authority, blockhash)
}

#[derive(Clone, Copy)]
enum ValidatorMutation {
    Assign,
    Allocate,
}

#[tokio::test]
async fn test_undelegate_rejects_modified_validator_owner() {
    assert_undelegate_rejects_validator_mutation(ValidatorMutation::Assign)
        .await;
}

#[tokio::test]
async fn test_undelegate_rejects_modified_validator_data() {
    assert_undelegate_rejects_validator_mutation(ValidatorMutation::Allocate)
        .await;
}

async fn assert_undelegate_rejects_validator_mutation(
    mutation: ValidatorMutation,
) {
    let mut program_test = ProgramTest::default();
    program_test.prefer_bpf(true);
    program_test.add_program("delegation_program", dpi::ID, None);
    program_test.prefer_bpf(false);
    program_test.add_program(
        "callback-owner",
        DELEGATED_PDA_OWNER_ID,
        match mutation {
            ValidatorMutation::Assign => processor!(callback_assign_validator),
            ValidatorMutation::Allocate => {
                processor!(callback_allocate_validator)
            }
        },
    );
    program_test.prefer_bpf(true);

    let validator = crate::fixtures::keypair_from_bytes(&TEST_AUTHORITY);
    let rent_exempt = |data: Vec<u8>| Account {
        lamports: Rent::default().minimum_balance(data.len()),
        data,
        owner: dpi::id(),
        executable: false,
        rent_epoch: 0,
    };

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
    program_test.add_account(DELEGATED_PDA_ID, rent_exempt(vec![7; 32]));
    program_test.add_account(
        delegation_record_pda_from_delegated_account(&DELEGATED_PDA_ID),
        rent_exempt(get_delegation_record_data(validator.pubkey(), None)),
    );
    program_test.add_account(
        delegation_metadata_pda_from_delegated_account(&DELEGATED_PDA_ID),
        rent_exempt(get_delegation_metadata_data(
            validator.pubkey(),
            Some(true),
        )),
    );
    program_test.add_account(
        fees_vault_pda(),
        Account {
            lamports: LAMPORTS_PER_SOL,
            data: vec![],
            owner: dpi::id(),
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

    let (banks, _, blockhash) = program_test.start().await;
    let ix = dpi::legacy::instruction_builder::undelegate(
        validator.pubkey(),
        DELEGATED_PDA_ID,
        DELEGATED_PDA_OWNER_ID,
        validator.pubkey(),
    );
    let tx = Transaction::new_signed_with_payer(
        &[ix],
        Some(&validator.pubkey()),
        &[&validator],
        blockhash,
    );

    let err = banks.process_transaction(tx).await.unwrap_err().unwrap();
    assert_eq!(
        err,
        TransactionError::InstructionError(
            0,
            InstructionError::Custom(
                DlpError::InvalidValidatorAccountAfterCPI as u32
            )
        )
    );

    let validator_after = banks
        .get_account(validator.pubkey())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(validator_after.owner, system_program::id());
    assert!(validator_after.data.is_empty());
    let delegated = banks.get_account(DELEGATED_PDA_ID).await.unwrap().unwrap();
    assert_eq!(delegated.owner, dpi::id());
}

fn callback_assign_validator(
    program_id: &Pubkey,
    accounts: &[AccountInfo],
    data: &[u8],
) -> ProgramResult {
    undelegate_callback_with_mutation(
        program_id,
        accounts,
        data,
        ValidatorMutation::Assign,
    )
}

fn callback_allocate_validator(
    program_id: &Pubkey,
    accounts: &[AccountInfo],
    data: &[u8],
) -> ProgramResult {
    undelegate_callback_with_mutation(
        program_id,
        accounts,
        data,
        ValidatorMutation::Allocate,
    )
}

fn undelegate_callback_with_mutation(
    program_id: &Pubkey,
    accounts: &[AccountInfo],
    data: &[u8],
    mutation: ValidatorMutation,
) -> ProgramResult {
    if !data.starts_with(&EXTERNAL_UNDELEGATE_DISCRIMINATOR) {
        return Err(ProgramError::InvalidInstructionData);
    }
    let [delegated_account, undelegate_buffer_account, validator, system_program_account] =
        accounts
    else {
        return Err(ProgramError::NotEnoughAccountKeys);
    };

    let space = undelegate_buffer_account.data_len();
    let (_, bump) = Pubkey::find_program_address(&[b"test-pda"], program_id);
    invoke_signed(
        &system_instruction::create_account(
            validator.key,
            delegated_account.key,
            Rent::get()?.minimum_balance(space),
            space as u64,
            program_id,
        ),
        &[
            validator.clone(),
            delegated_account.clone(),
            system_program_account.clone(),
        ],
        &[&[b"test-pda", &[bump]]],
    )?;
    delegated_account
        .try_borrow_mut_data()?
        .copy_from_slice(&undelegate_buffer_account.try_borrow_data()?);

    let ix = match mutation {
        ValidatorMutation::Assign => {
            system_instruction::assign(validator.key, program_id)
        }
        ValidatorMutation::Allocate => {
            system_instruction::allocate(validator.key, 1)
        }
    };
    invoke(&ix, &[validator.clone(), system_program_account.clone()])
}
