use delegation_program::solana_program;
use delegation_program_interface as dpi;
use dpi::{
    instruction_builder::{delegate, delegate_many, DelegateEntry},
    legacy::pda::{fees_vault_pda, DELEGATE_BUFFER_TAG},
    pda::{delegation_state_pda, surplus_vault_pda, DELEGATION_STATE_SEED},
    DelegateArgs, DelegationSeed, DelegationState, DlpV2Instruction,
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
use wheels::layout::{Decodable, Encodable};

#[allow(dead_code)]
mod fixtures;

use crate::fixtures::v2::{direct_cluster_args, initialize_delegation_cluster};

const OWNER_PROGRAM_ID: Pubkey =
    solana_sdk::pubkey!("4vJ9JU1bJJE96FWSJKvHsmmFADCg4gpZQff4EVRtnYHk");
const DELEGATED_ACCOUNT_SEED: &[u8] = b"primary-delegated";
const SECOND_DELEGATED_ACCOUNT_SEED: &[u8] = b"secondary-delegated";
const DELEGATE_BUFFER_DATA: &[u8] = b"delegate buffer data";
const SECOND_DELEGATE_BUFFER_DATA: &[u8] = b"another buffer value";
const DELEGATED_ACCOUNT_SURPLUS: u64 = 1_000;
const SECOND_DELEGATED_ACCOUNT_SURPLUS: u64 = 0;

struct DelegateTestAccount {
    address: Pubkey,
    bump: u8,
    seed: &'static [u8],
    buffer_data: &'static [u8],
    opening_lamports: u64,
}

struct DelegateTestContext {
    banks: BanksClient,
    payer: Keypair,
    accounts: Vec<DelegateTestAccount>,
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

    let result = submit_delegate(
        &context,
        DelegateEntry::new(
            delegated.address,
            delegated.bump,
            vec![DelegationSeed {
                value: delegated.seed.to_vec(),
            }],
        ),
    )
    .await;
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

    let mut instruction = delegate(
        context.payer.pubkey(),
        OWNER_PROGRAM_ID,
        context.delegation_cluster,
        DelegateEntry::new(
            delegated.address,
            delegated.bump,
            vec![DelegationSeed {
                value: delegated.seed.to_vec(),
            }],
        ),
    )
    .unwrap();
    instruction.accounts[7].pubkey = noncanonical_state;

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
    let instruction = delegate_many(
        context.payer.pubkey(),
        OWNER_PROGRAM_ID,
        context.delegation_cluster,
        context
            .accounts
            .iter()
            .map(|account| {
                DelegateEntry::new(
                    account.address,
                    account.bump,
                    vec![DelegationSeed {
                        value: account.seed.to_vec(),
                    }],
                )
            })
            .collect(),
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
    let first = &context.accounts[0];
    let second = &context.accounts[1];
    let instruction = delegate_many(
        context.payer.pubkey(),
        OWNER_PROGRAM_ID,
        context.delegation_cluster,
        vec![
            DelegateEntry::new(
                first.address,
                first.bump,
                vec![DelegationSeed {
                    value: first.seed.to_vec(),
                }],
            ),
            DelegateEntry::new(
                second.address,
                second.bump,
                vec![DelegationSeed {
                    value: b"wrong-seed".to_vec(),
                }],
            ),
        ],
    )
    .unwrap();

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
async fn test_delegate_rejects_wrong_delegated_account_seeds() {
    let context = setup_delegate_test().await;
    let delegated = &context.accounts[0];
    let result = submit_delegate(
        &context,
        DelegateEntry::new(
            delegated.address,
            delegated.bump,
            vec![DelegationSeed {
                value: b"wrong-seed".to_vec(),
            }],
        ),
    )
    .await;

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
        .get_account(delegation_state_pda(&delegated.address.to_bytes().into()))
        .await
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn test_delegate_rejects_wrong_buffer_and_state_addresses() {
    let context = setup_delegate_test().await;
    let delegated = &context.accounts[0];
    let wrong_address = context.accounts[1].address;

    {
        let mut instruction = delegate(
            context.payer.pubkey(),
            OWNER_PROGRAM_ID,
            context.delegation_cluster,
            DelegateEntry::new(
                delegated.address,
                delegated.bump,
                vec![DelegationSeed {
                    value: delegated.seed.to_vec(),
                }],
            ),
        )
        .unwrap();
        instruction.accounts[7].pubkey = wrong_address;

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
    }

    {
        let mut instruction = delegate(
            context.payer.pubkey(),
            OWNER_PROGRAM_ID,
            context.delegation_cluster,
            DelegateEntry::new(
                delegated.address,
                delegated.bump,
                vec![DelegationSeed {
                    value: delegated.seed.to_vec(),
                }],
            ),
        )
        .unwrap();
        instruction.accounts[8].pubkey = wrong_address;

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
    }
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
    let mut instruction = delegate(
        context.payer.pubkey(),
        OWNER_PROGRAM_ID,
        context.delegation_cluster,
        DelegateEntry::new(
            delegated.address,
            delegated.bump,
            vec![DelegationSeed {
                value: delegated.seed.to_vec(),
            }],
        ),
    )
    .unwrap();
    instruction.accounts[4].pubkey = context.accounts[1].address;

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
            AccountMeta::new_readonly(system_program::id(), false),
            AccountMeta::new(context.protocol_fee_vault, false),
            AccountMeta::new(
                surplus_vault_pda(&context.delegation_cluster),
                false,
            ),
        ],
        data: [
            DlpV2Instruction::Delegate.to_vec(),
            DelegateArgs { entries: vec![] }.encode().unwrap(),
        ]
        .concat(),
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
async fn test_delegate_rejects_mismatched_entries_and_accounts() {
    let context = setup_delegate_test().await;
    let delegated = &context.accounts[0];
    let mut instruction = delegate(
        context.payer.pubkey(),
        OWNER_PROGRAM_ID,
        context.delegation_cluster,
        DelegateEntry::new(
            delegated.address,
            delegated.bump,
            vec![DelegationSeed {
                value: delegated.seed.to_vec(),
            }],
        ),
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
async fn test_delegate_rejects_non_system_owner_for_on_curve_account() {
    let mut program_test = ProgramTest::default();
    program_test.prefer_bpf(true);
    program_test.add_program("delegation_program", dpi::ID, None);

    let delegated_account = Keypair::new();
    let config_authority = Keypair::new();
    program_test.add_account(
        delegated_account.pubkey(),
        Account {
            lamports: Rent::default().minimum_balance(0),
            data: vec![],
            owner: dpi::id(),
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
    let instruction = delegate(
        payer.pubkey(),
        OWNER_PROGRAM_ID,
        delegation_cluster,
        DelegateEntry::new(delegated_account.pubkey(), 0, vec![]),
    )
    .unwrap();
    let transaction = Transaction::new_signed_with_payer(
        &[instruction],
        Some(&payer.pubkey()),
        &[&payer, &delegated_account],
        banks.get_latest_blockhash().await.unwrap(),
    );
    let result = banks.process_transaction(transaction).await;

    assert!(
        matches!(
            &result,
            Err(BanksClientError::TransactionError(
                TransactionError::InstructionError(
                    0,
                    InstructionError::IncorrectProgramId
                )
            ))
        ),
        "unexpected result: {result:?}"
    );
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
        delegate(
            payer.pubkey(),
            system_program::id(),
            delegation_cluster,
            DelegateEntry::new(delegated_account.pubkey(), 0, vec![]),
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
    let mut program_test = ProgramTest::default();
    program_test.prefer_bpf(true);
    program_test.add_program("delegation_program", dpi::ID, None);
    program_test.prefer_bpf(false);
    program_test.add_program(
        "primary-delegate-owner",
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
        let (address, bump) =
            Pubkey::find_program_address(&[seed], &OWNER_PROGRAM_ID);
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
            bump,
            seed,
            buffer_data,
            opening_lamports: Rent::default()
                .minimum_balance(buffer_data.len())
                + surplus,
        });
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
        direct_cluster_args(Pubkey::new_unique()),
    )
    .await;
    let surplus_vault = surplus_vault_pda(&delegation_cluster);

    DelegateTestContext {
        banks,
        payer,
        accounts: delegated_accounts,
        delegation_cluster,
        protocol_fee_vault,
        surplus_vault,
    }
}

async fn submit_delegate(
    context: &DelegateTestContext,
    entry: DelegateEntry,
) -> Result<(), solana_program_test::BanksClientError> {
    submit_instruction(
        context,
        delegate(
            context.payer.pubkey(),
            OWNER_PROGRAM_ID,
            context.delegation_cluster,
            entry,
        )
        .unwrap(),
    )
    .await
}

async fn submit_instruction(
    context: &DelegateTestContext,
    inner: Instruction,
) -> Result<(), solana_program_test::BanksClientError> {
    let mut accounts = inner.accounts;
    for index in (6..accounts.len()).step_by(3) {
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
    let [_payer, original_owner, _delegation_cluster, _system_program, _protocol_fee_vault, _surplus_vault, account_triplets @ ..] =
        instruction_accounts
    else {
        return Err(ProgramError::NotEnoughAccountKeys);
    };
    if original_owner.key != program_id || dlp_program.key != &dpi::id() {
        return Err(ProgramError::IncorrectProgramId);
    }

    let mut metas = Vec::with_capacity(instruction_accounts.len());
    for (index, account) in instruction_accounts.iter().enumerate() {
        let is_signer = index == 0 || (index >= 6 && (index - 6) % 3 == 0);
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

    let primary_bump =
        [
            Pubkey::find_program_address(&[DELEGATED_ACCOUNT_SEED], program_id)
                .1,
        ];
    let secondary_bump = [Pubkey::find_program_address(
        &[SECOND_DELEGATED_ACCOUNT_SEED],
        program_id,
    )
    .1];
    let primary_signer = [DELEGATED_ACCOUNT_SEED, primary_bump.as_slice()];
    let secondary_signer =
        [SECOND_DELEGATED_ACCOUNT_SEED, secondary_bump.as_slice()];
    let primary_account =
        Pubkey::create_program_address(&primary_signer, program_id)?;
    let secondary_account =
        Pubkey::create_program_address(&secondary_signer, program_id)?;
    let mut signers: Vec<&[&[u8]]> = Vec::new();
    for account_triplet in account_triplets.chunks(3) {
        let Some(delegated_account) = account_triplet.first() else {
            continue;
        };
        if delegated_account.key == &primary_account {
            signers.push(&primary_signer);
        } else if delegated_account.key == &secondary_account {
            signers.push(&secondary_signer);
        } else {
            return Err(ProgramError::InvalidSeeds);
        }
    }

    invoke_signed(&instruction, accounts, &signers)
}
