use delegation_program::solana_program;
use delegation_program_interface as dpi;
use dpi::legacy::{
    consts::DEFAULT_UNDELEGATION_REQUEST_TIMEOUT_SLOTS,
    state::{
        CommitRecord, DelegationMetadata, DelegationRecord, ProgramConfig,
        UndelegationRequest, UndelegationRequester,
    },
};
use solana_program::{
    native_token::LAMPORTS_PER_SOL, pubkey::Pubkey, rent::Rent,
};
use solana_sdk::{pubkey, signature::Keypair};
use solana_sdk_ids::system_program;

/// Seeds the account, state, and pooled lamports of a v2 Challenge delegation.
#[allow(dead_code)]
pub fn add_fraud_proof_delegation(
    test: &mut solana_program_test::ProgramTest,
    account: Pubkey,
    cluster: Pubkey,
    owner: Pubkey,
    data: Vec<u8>,
    opening_lamports: u64,
    undelegating: bool,
) {
    use solana_sdk::account::Account;
    use wheels::layout::Encodable;

    let (state_address, bump) = dpi::delegation_state_pda_with_bump(&account);
    let rent = Rent::default();
    let reserve = rent.minimum_balance(data.len());
    let state = dpi::FraudProofDelegationState {
        state: dpi::DelegationState {
            discriminator: dpi::DelegationState::DISCRIMINATOR,
            bump,
            delegated_account: account,
            delegation_cluster: cluster,
            original_owner: owner,
            rent_payer: owner,
            delegation_slot: 0,
            delegated_lamports: opening_lamports,
            rent_reserve_lamports: reserve,
            last_commit_seq: 0,
            undelegation_requester: if undelegating {
                dpi::UndelegationRequester::Validator.value()
            } else {
                dpi::UndelegationRequester::None.value()
            },
            resize_args: None,
        },
        finalized_lamports: opening_lamports,
    };
    test.add_account(
        account,
        Account {
            lamports: reserve,
            data,
            owner: dpi::ID,
            ..Account::default()
        },
    );
    test.add_account(
        state_address,
        Account {
            lamports: rent
                .minimum_balance(dpi::FraudProofDelegationState::DATA_LEN),
            data: state.encode().unwrap(),
            owner: dpi::ID,
            ..Account::default()
        },
    );
    // InitDelegationCluster allocates and assigns this prefunded vault.
    test.add_account(
        dpi::surplus_vault_pda(&cluster),
        Account {
            lamports: rent.minimum_balance(dpi::SurplusVault::DATA_LEN)
                + opening_lamports
                - reserve,
            owner: system_program::id(),
            ..Account::default()
        },
    );
}

// Constants for default values
const DEFAULT_DELEGATION_SLOT: u64 = 0;
const DEFAULT_COMMIT_FREQUENCY_MS: u64 = 0;
const DEFAULT_LAST_UPDATE_EXTERNAL_SLOT: u64 = 0;
const DEFAULT_UNDELEGATABLE: bool = false;
const DEFAULT_SEEDS: &[&[u8]] = &[&[116, 101, 115, 116, 45, 112, 100, 97]];

#[allow(dead_code)]
pub const COMMIT_STATE_AUTHORITY: Pubkey =
    pubkey!("Ec6jL2GVTzjfHz8RFP3mVyki9JRNmMu8E7YdNh45xNdk");

#[allow(dead_code)]
pub const COMMIT_NEW_STATE_ACCOUNT_DATA: [u8; 11] =
    [10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 11];

#[allow(dead_code)]
pub const DELEGATED_PDA_ID: Pubkey =
    pubkey!("8k2V7EzQtNg38Gi9HK5ZtQYp1YpGKNGrMcuGa737gZX4");

#[allow(dead_code)]
pub const DELEGATED_PDA: [u8; 19] =
    [15, 0, 0, 0, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5];

#[allow(dead_code)]
pub const DELEGATED_PDA_OWNER_ID: Pubkey =
    pubkey!("3vAK9JQiDsKoQNwmcfeEng4Cnv22pYuj1ASfso7U4ukF");

#[allow(dead_code)]
pub const EXTERNAL_DELEGATE_INSTRUCTION_DISCRIMINATOR: [u8; 8] =
    [90, 147, 75, 178, 85, 88, 4, 137];

#[allow(dead_code)]
pub const EXTERNAL_ALLOW_UNDELEGATION_INSTRUCTION_DISCRIMINATOR: [u8; 8] =
    [255, 66, 82, 208, 247, 5, 210, 126];

#[allow(dead_code)]
pub const ON_CURVE_KEYPAIR: [u8; 64] = [
    74, 198, 48, 104, 119, 57, 255, 80, 67, 181, 191, 189, 85, 21, 235, 45,
    185, 175, 48, 143, 13, 202, 92, 81, 211, 108, 61, 237, 183, 116, 207, 45,
    170, 118, 238, 247, 128, 91, 3, 41, 33, 10, 241, 163, 185, 198, 228, 172,
    200, 220, 225, 192, 149, 94, 106, 209, 65, 79, 210, 54, 191, 49, 115, 159,
];

#[allow(dead_code)]
pub const TEST_AUTHORITY: [u8; 64] = [
    251, 62, 129, 184, 107, 49, 62, 184, 1, 147, 178, 128, 185, 157, 247, 92,
    56, 158, 145, 53, 51, 226, 202, 96, 178, 248, 195, 133, 133, 237, 237, 146,
    13, 32, 77, 204, 244, 56, 166, 172, 66, 113, 150, 218, 112, 42, 110, 181,
    98, 158, 222, 194, 130, 93, 175, 100, 190, 106, 9, 69, 156, 80, 96, 72,
];

#[allow(dead_code)]
pub fn keypair_from_bytes(bytes: &[u8; 64]) -> Keypair {
    let secret_key: [u8; 32] = bytes[..32]
        .try_into()
        .expect("test keypair bytes must contain a 32-byte secret key");
    Keypair::new_from_array(secret_key)
}

#[allow(dead_code)]
pub fn get_delegation_record_data(
    authority: Pubkey,
    last_update_lamports: Option<u64>,
) -> Vec<u8> {
    create_delegation_record_data(
        authority,
        DELEGATED_PDA_OWNER_ID,
        last_update_lamports,
    )
}

#[allow(dead_code)]
pub fn get_delegation_record_on_curve_data(
    authority: Pubkey,
    last_update_lamports: Option<u64>,
) -> Vec<u8> {
    create_delegation_record_data(
        authority,
        system_program::id(),
        last_update_lamports,
    )
}

#[allow(dead_code)]
pub fn create_delegation_record_data(
    authority: Pubkey,
    owner: Pubkey,
    last_update_lamports: Option<u64>,
) -> Vec<u8> {
    let delegation_record = DelegationRecord {
        authority,
        owner,
        delegation_slot: DEFAULT_DELEGATION_SLOT,
        commit_frequency_ms: DEFAULT_COMMIT_FREQUENCY_MS,
        lamports: last_update_lamports
            .unwrap_or(Rent::default().minimum_balance(500)),
    };
    let mut bytes = vec![0u8; DelegationRecord::size_with_discriminator()];
    delegation_record
        .to_bytes_with_discriminator(&mut bytes)
        .unwrap();
    bytes
}

#[allow(dead_code)]
pub fn get_delegation_metadata_data_on_curve(
    rent_payer: Pubkey,
    undelegatable: Option<bool>,
) -> Vec<u8> {
    create_delegation_metadata_data(
        rent_payer,
        &[],
        undelegatable.unwrap_or(DEFAULT_UNDELEGATABLE),
    )
}

#[allow(dead_code)]
pub fn get_delegation_metadata_data(
    rent_payer: Pubkey,
    undelegatable: Option<bool>,
) -> Vec<u8> {
    get_delegation_metadata_data_with_commit_id(
        rent_payer,
        undelegatable,
        DEFAULT_LAST_UPDATE_EXTERNAL_SLOT,
    )
}

#[allow(dead_code)]
pub fn get_delegation_metadata_data_with_commit_id(
    rent_payer: Pubkey,
    undelegatable: Option<bool>,
    last_commit_id: u64,
) -> Vec<u8> {
    create_delegation_metadata_data_with_commit_id(
        rent_payer,
        DEFAULT_SEEDS,
        undelegatable.unwrap_or(DEFAULT_UNDELEGATABLE),
        last_commit_id,
    )
}

pub fn create_delegation_metadata_data(
    rent_payer: Pubkey,
    seeds: &[&[u8]],
    undelegatable: bool,
) -> Vec<u8> {
    create_delegation_metadata_data_with_commit_id(
        rent_payer,
        seeds,
        undelegatable,
        DEFAULT_LAST_UPDATE_EXTERNAL_SLOT,
    )
}

#[allow(dead_code)]
pub fn create_delegation_metadata_data_with_commit_id(
    rent_payer: Pubkey,
    seeds: &[&[u8]],
    undelegatable: bool,
    last_commit_id: u64,
) -> Vec<u8> {
    let delegation_metadata = DelegationMetadata {
        last_commit_id,
        undelegation_requester: UndelegationRequester::from_allow_undelegation(
            undelegatable,
        ),
        seeds: seeds.iter().map(|s| s.to_vec()).collect(),
        rent_payer,
    };
    let mut bytes = vec![];
    delegation_metadata
        .to_bytes_with_discriminator(&mut bytes)
        .unwrap();
    bytes
}

#[allow(dead_code)]
pub fn get_commit_record_account_data(authority: Pubkey) -> Vec<u8> {
    let commit_record = CommitRecord {
        nonce: 100,
        identity: authority,
        account: DELEGATED_PDA_ID,
        lamports: LAMPORTS_PER_SOL,
    };
    let mut bytes = vec![0u8; CommitRecord::size_with_discriminator()];
    commit_record
        .to_bytes_with_discriminator(&mut bytes)
        .unwrap();
    bytes
}

#[allow(dead_code)]
pub fn create_program_config_data(approved_validator: Pubkey) -> Vec<u8> {
    let mut program_config = ProgramConfig {
        approved_validators: Default::default(),
    };
    program_config
        .approved_validators
        .insert(approved_validator);
    let mut bytes = vec![];
    program_config
        .to_bytes_with_discriminator(&mut bytes)
        .unwrap();
    bytes
}

#[allow(dead_code)]
pub fn create_undelegation_request_data(
    delegated_account: Pubkey,
    created_slot: u64,
) -> Vec<u8> {
    create_undelegation_request_data_with_expiry(
        delegated_account,
        created_slot + DEFAULT_UNDELEGATION_REQUEST_TIMEOUT_SLOTS,
    )
}

#[allow(dead_code)]
pub fn create_undelegation_request_data_with_expiry(
    delegated_account: Pubkey,
    expires_at_slot: u64,
) -> Vec<u8> {
    let request = UndelegationRequest {
        delegated_account,
        expires_at_slot,
    };
    let mut bytes = vec![0u8; UndelegationRequest::size_with_discriminator()];
    request.to_bytes_with_discriminator(&mut bytes).unwrap();
    bytes
}
