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
        undelegate_buffer_pda_from_delegated_account,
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
    create_delegation_record_data, get_commit_record_account_data,
    get_delegation_metadata_data, get_delegation_record_data,
    COMMIT_NEW_STATE_ACCOUNT_DATA, DELEGATED_PDA_ID, DELEGATED_PDA_OWNER_ID,
    TEST_AUTHORITY,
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

const CALLBACK_PDA_DATA: [u8; 32] = [7; 32];
const CALLBACK_PDA_SURPLUS_LAMPORTS: u64 = 123_456_789;
const CALLBACK_RENT_PAYER: Pubkey = Pubkey::new_from_array([42; 32]);

/// What the owner program's callback does once it has re-opened the delegated
/// account out of its payer, the way any owner program would.
#[derive(Clone, Copy)]
enum Callback {
    /// Nothing more, after checking that the payer is the delegation record.
    Reopen,
    AssignPayer,
    AllocatePayer,
    /// Takes one lamport more than the rent from the payer.
    OverdrawPayer,
    /// Hands one lamport of the rent back to the payer.
    UnderdrawPayer,
    /// Flips a bit of the restored data.
    AlterData,
}

/// Who undelegates: the validator the account is delegated to, or the admin
/// for a confined account.
#[derive(Clone, Copy)]
enum Undelegator {
    Validator,
    Admin,
}

#[tokio::test]
async fn test_undelegate_callback_is_paid_by_delegation_record() {
    let undelegator = Undelegator::Validator;
    let (banks, fee_payer, validator, blockhash) =
        setup_callback_test_env(Callback::Reopen, undelegator).await;
    let before = CallbackBalances::fetch(&banks, &validator.pubkey()).await;

    let tx = undelegate_tx(undelegator, &validator, &fee_payer, blockhash);
    banks.process_transaction(tx).await.unwrap();

    // The delegated account is back with its owner, to the lamport
    let delegated = banks.get_account(DELEGATED_PDA_ID).await.unwrap().unwrap();
    assert_eq!(delegated.owner, DELEGATED_PDA_OWNER_ID);
    assert_eq!(delegated.data, CALLBACK_PDA_DATA);
    assert_eq!(delegated.lamports, before.delegated);

    // The validator fronted the undelegate buffer and got it back
    let after = CallbackBalances::fetch(&banks, &validator.pubkey()).await;
    assert_eq!(after.signer, before.signer);

    // The delegation rent went where it always goes, fees included
    assert_eq!((after.record, after.metadata, after.buffer), (0, 0, 0));
    assert_eq!(
        after.rent_payer + after.fees_vault + after.validator_fees_vault,
        before.rent_payer
            + before.fees_vault
            + before.validator_fees_vault
            + before.record
            + before.metadata
    );
}

#[tokio::test]
async fn test_undelegate_confined_account_callback_is_paid_by_delegation_record(
) {
    let undelegator = Undelegator::Admin;
    let (banks, fee_payer, admin, blockhash) =
        setup_callback_test_env(Callback::Reopen, undelegator).await;
    let before = CallbackBalances::fetch(&banks, &admin.pubkey()).await;

    let tx = undelegate_tx(undelegator, &admin, &fee_payer, blockhash);
    banks.process_transaction(tx).await.unwrap();

    let delegated = banks.get_account(DELEGATED_PDA_ID).await.unwrap().unwrap();
    assert_eq!(delegated.owner, DELEGATED_PDA_OWNER_ID);
    assert_eq!(delegated.data, CALLBACK_PDA_DATA);
    assert_eq!(delegated.lamports, before.delegated);

    // The admin collects the delegation rent, and nothing else moves
    let after = CallbackBalances::fetch(&banks, &admin.pubkey()).await;
    assert_eq!((after.record, after.metadata, after.buffer), (0, 0, 0));
    assert_eq!(
        after.signer,
        before.signer + before.record + before.metadata
    );
}

#[tokio::test]
async fn test_undelegate_rejects_modified_callback_payer_owner() {
    assert_undelegate_rejects(
        Callback::AssignPayer,
        Undelegator::Validator,
        DlpError::InvalidValidatorAccountAfterCPI,
    )
    .await;
}

#[tokio::test]
async fn test_undelegate_rejects_modified_callback_payer_data() {
    assert_undelegate_rejects(
        Callback::AllocatePayer,
        Undelegator::Validator,
        DlpError::InvalidValidatorAccountAfterCPI,
    )
    .await;
}

#[tokio::test]
async fn test_undelegate_rejects_overdrawn_callback_payer() {
    assert_undelegate_rejects(
        Callback::OverdrawPayer,
        Undelegator::Validator,
        DlpError::InvalidValidatorBalanceAfterCPI,
    )
    .await;
}

#[tokio::test]
async fn test_undelegate_rejects_underdrawn_callback_payer() {
    assert_undelegate_rejects(
        Callback::UnderdrawPayer,
        Undelegator::Validator,
        DlpError::InvalidValidatorBalanceAfterCPI,
    )
    .await;
}

#[tokio::test]
async fn test_undelegate_rejects_modified_delegated_account_data() {
    assert_undelegate_rejects(
        Callback::AlterData,
        Undelegator::Validator,
        DlpError::InvalidAccountDataAfterCPI,
    )
    .await;
}

#[tokio::test]
async fn test_undelegate_confined_account_rejects_modified_callback_payer_owner(
) {
    assert_undelegate_rejects(
        Callback::AssignPayer,
        Undelegator::Admin,
        DlpError::InvalidValidatorAccountAfterCPI,
    )
    .await;
}

async fn assert_undelegate_rejects(
    callback: Callback,
    undelegator: Undelegator,
    expected: DlpError,
) {
    let (banks, fee_payer, signer, blockhash) =
        setup_callback_test_env(callback, undelegator).await;

    let tx = undelegate_tx(undelegator, &signer, &fee_payer, blockhash);
    let err = banks.process_transaction(tx).await.unwrap_err().unwrap();
    assert_eq!(
        err,
        TransactionError::InstructionError(
            0,
            InstructionError::Custom(expected as u32)
        )
    );
}

/// `processor!` takes a plain function: one per callback behaviour.
macro_rules! callback_processor {
    ($name:ident, $callback:expr) => {
        fn $name(
            program_id: &Pubkey,
            accounts: &[AccountInfo],
            data: &[u8],
        ) -> ProgramResult {
            undelegate_callback(program_id, accounts, data, $callback)
        }
    };
}

callback_processor!(callback_reopen, Callback::Reopen);
callback_processor!(callback_assign_payer, Callback::AssignPayer);
callback_processor!(callback_allocate_payer, Callback::AllocatePayer);
callback_processor!(callback_overdraw_payer, Callback::OverdrawPayer);
callback_processor!(callback_underdraw_payer, Callback::UnderdrawPayer);
callback_processor!(callback_alter_data, Callback::AlterData);

fn undelegate_callback(
    program_id: &Pubkey,
    accounts: &[AccountInfo],
    data: &[u8],
    callback: Callback,
) -> ProgramResult {
    if !data.starts_with(&EXTERNAL_UNDELEGATE_DISCRIMINATOR) {
        return Err(ProgramError::InvalidInstructionData);
    }
    let [delegated_account, undelegate_buffer_account, payer, system_program_account] =
        accounts
    else {
        return Err(ProgramError::NotEnoughAccountKeys);
    };

    let space = undelegate_buffer_account.data_len();
    let (_, bump) = Pubkey::find_program_address(&[b"test-pda"], program_id);
    invoke_signed(
        &system_instruction::create_account(
            payer.key,
            delegated_account.key,
            Rent::get()?.minimum_balance(space),
            space as u64,
            program_id,
        ),
        &[
            payer.clone(),
            delegated_account.clone(),
            system_program_account.clone(),
        ],
        &[&[b"test-pda", &[bump]]],
    )?;
    delegated_account
        .try_borrow_mut_data()?
        .copy_from_slice(&undelegate_buffer_account.try_borrow_data()?);

    let system = |ix| {
        invoke(
            &ix,
            &[
                payer.clone(),
                delegated_account.clone(),
                system_program_account.clone(),
            ],
        )
    };
    match callback {
        Callback::Reopen => {
            let delegation_record =
                delegation_record_pda_from_delegated_account(
                    delegated_account.key,
                );
            if payer.key != &delegation_record {
                return Err(ProgramError::InvalidArgument);
            }
            Ok(())
        }
        Callback::AssignPayer => {
            system(system_instruction::assign(payer.key, program_id))
        }
        Callback::AllocatePayer => {
            system(system_instruction::allocate(payer.key, 1))
        }
        Callback::OverdrawPayer => system(system_instruction::transfer(
            payer.key,
            delegated_account.key,
            1,
        )),
        Callback::UnderdrawPayer => {
            **delegated_account.try_borrow_mut_lamports()? -= 1;
            **payer.try_borrow_mut_lamports()? += 1;
            Ok(())
        }
        Callback::AlterData => {
            delegated_account.try_borrow_mut_data()?[0] ^= 1;
            Ok(())
        }
    }
}

/// Lamports of every account an undelegation touches; 0 once closed.
struct CallbackBalances {
    signer: u64,
    delegated: u64,
    record: u64,
    metadata: u64,
    buffer: u64,
    rent_payer: u64,
    fees_vault: u64,
    validator_fees_vault: u64,
}

impl CallbackBalances {
    async fn fetch(banks: &BanksClient, signer: &Pubkey) -> Self {
        let lamports =
            |address| async move { banks.get_balance(address).await.unwrap() };
        Self {
            signer: lamports(*signer).await,
            delegated: lamports(DELEGATED_PDA_ID).await,
            record: lamports(delegation_record_pda_from_delegated_account(
                &DELEGATED_PDA_ID,
            ))
            .await,
            metadata: lamports(delegation_metadata_pda_from_delegated_account(
                &DELEGATED_PDA_ID,
            ))
            .await,
            buffer: lamports(undelegate_buffer_pda_from_delegated_account(
                &DELEGATED_PDA_ID,
            ))
            .await,
            rent_payer: lamports(CALLBACK_RENT_PAYER).await,
            fees_vault: lamports(fees_vault_pda()).await,
            validator_fees_vault: lamports(
                validator_fees_vault_pda_from_validator(signer),
            )
            .await,
        }
    }
}

fn undelegate_tx(
    undelegator: Undelegator,
    signer: &Keypair,
    fee_payer: &Keypair,
    blockhash: Hash,
) -> Transaction {
    let ix = match undelegator {
        Undelegator::Validator => dpi::legacy::instruction_builder::undelegate(
            signer.pubkey(),
            DELEGATED_PDA_ID,
            DELEGATED_PDA_OWNER_ID,
            CALLBACK_RENT_PAYER,
        ),
        Undelegator::Admin => {
            dpi::legacy::instruction_builder::undelegate_confined_account(
                signer.pubkey(),
                DELEGATED_PDA_ID,
                DELEGATED_PDA_OWNER_ID,
            )
        }
    };
    Transaction::new_signed_with_payer(
        &[ix],
        Some(&fee_payer.pubkey()),
        &[fee_payer, signer],
        blockhash,
    )
}

/// A bank where `DELEGATED_PDA_ID` is delegated, with lamports to spare, and
/// its owner program is `callback`.
///
/// Returns the transaction fee payer and the undelegator, kept apart so that
/// the undelegator's balance only tells what the undelegation did to it.
async fn setup_callback_test_env(
    callback: Callback,
    undelegator: Undelegator,
) -> (BanksClient, Keypair, Keypair, Hash) {
    let mut program_test = ProgramTest::default();
    program_test.prefer_bpf(true);
    program_test.add_program("delegation_program", dpi::ID, None);
    program_test.prefer_bpf(false);
    program_test.add_program(
        "callback-owner",
        DELEGATED_PDA_OWNER_ID,
        match callback {
            Callback::Reopen => processor!(callback_reopen),
            Callback::AssignPayer => processor!(callback_assign_payer),
            Callback::AllocatePayer => processor!(callback_allocate_payer),
            Callback::OverdrawPayer => processor!(callback_overdraw_payer),
            Callback::UnderdrawPayer => processor!(callback_underdraw_payer),
            Callback::AlterData => processor!(callback_alter_data),
        },
    );
    program_test.prefer_bpf(true);

    // With `unit_test_config` the validator and the admin are the same key
    let signer = crate::fixtures::keypair_from_bytes(&TEST_AUTHORITY);
    let system_account = |lamports| Account {
        lamports,
        data: vec![],
        owner: system_program::id(),
        executable: false,
        rent_epoch: 0,
    };
    let dlp_account = |lamports, data: Vec<u8>| Account {
        lamports,
        data,
        owner: dpi::id(),
        executable: false,
        rent_epoch: 0,
    };
    let rent_exempt = |data: Vec<u8>| {
        dlp_account(Rent::default().minimum_balance(data.len()), data)
    };

    program_test
        .add_account(signer.pubkey(), system_account(10 * LAMPORTS_PER_SOL));
    program_test
        .add_account(CALLBACK_RENT_PAYER, system_account(LAMPORTS_PER_SOL));
    program_test.add_account(
        DELEGATED_PDA_ID,
        dlp_account(
            Rent::default().minimum_balance(CALLBACK_PDA_DATA.len())
                + CALLBACK_PDA_SURPLUS_LAMPORTS,
            CALLBACK_PDA_DATA.to_vec(),
        ),
    );
    // A confined account is delegated to the system program
    let authority = match undelegator {
        Undelegator::Validator => signer.pubkey(),
        Undelegator::Admin => system_program::id(),
    };
    program_test.add_account(
        delegation_record_pda_from_delegated_account(&DELEGATED_PDA_ID),
        rent_exempt(create_delegation_record_data(
            authority,
            DELEGATED_PDA_OWNER_ID,
            None,
        )),
    );
    program_test.add_account(
        delegation_metadata_pda_from_delegated_account(&DELEGATED_PDA_ID),
        rent_exempt(get_delegation_metadata_data(
            CALLBACK_RENT_PAYER,
            Some(true),
        )),
    );
    program_test
        .add_account(fees_vault_pda(), dlp_account(LAMPORTS_PER_SOL, vec![]));
    program_test.add_account(
        validator_fees_vault_pda_from_validator(&signer.pubkey()),
        dlp_account(LAMPORTS_PER_SOL, vec![]),
    );

    let (banks, fee_payer, blockhash) = program_test.start().await;
    (banks, fee_payer, signer, blockhash)
}
