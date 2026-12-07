use solana_address::{Address, PDA_MARKER};

pub const DELEGATION_CLUSTER_SEED: &[u8] = b"delegation-cluster";
pub const DELEGATION_STATE_SEED: &[u8] = b"delegation-state";
pub const SURPLUS_VAULT_SEED: &[u8] = b"surplus-vault";
pub const OPERATOR_BOND_SEED: &[u8] = b"operator-bond";
pub const VERIFIER_BOND_SEED: &[u8] = b"verifier-bond";
pub const VERIFIER_REGISTRY_SEED: &[u8] = b"verifier-registry";
pub const STATE_BUFFER_SEED: &[u8] = b"state-buffer";
pub const PENDING_COMMITMENT_SEED: &[u8] = b"pending-commitment";
pub const CHALLENGE_SEED: &[u8] = b"challenge";
pub const PROTOCOL_FEES_VAULT_SEED: &[u8] = b"fees-vault";

// TODO (snawaz): Precompute these addresses if PDA derivation becomes const-safe.

pub fn delegation_cluster_pda(cluster_id: &Address) -> Address {
    Address::find_program_address(
        &[DELEGATION_CLUSTER_SEED, cluster_id.as_ref()],
        &crate::ID,
    )
    .0
}

pub fn delegation_state_pda(delegated_account: &Address) -> Address {
    delegation_state_pda_with_bump(delegated_account).0
}

pub fn delegation_state_pda_with_bump(
    delegated_account: &Address,
) -> (Address, u8) {
    Address::find_program_address(
        &[DELEGATION_STATE_SEED, delegated_account.as_ref()],
        &crate::ID,
    )
}

pub fn surplus_vault_pda(delegation_cluster: &Address) -> Address {
    surplus_vault_pda_with_bump(delegation_cluster).0
}

pub fn surplus_vault_pda_with_bump(
    delegation_cluster: &Address,
) -> (Address, u8) {
    Address::find_program_address(
        &[SURPLUS_VAULT_SEED, delegation_cluster.as_ref()],
        &crate::ID,
    )
}

/// Derives the DelegationState address from its canonical bump without a PDA
/// search or curve check.
pub fn delegation_state_pda_from_bump(
    delegated_account: &Address,
    bump: u8,
) -> Address {
    let bump = [bump];
    solana_sha256_hasher::hashv(&[
        DELEGATION_STATE_SEED,
        delegated_account.as_ref(),
        &bump,
        crate::ID.as_ref(),
        PDA_MARKER,
    ])
    .to_bytes()
    .into()
}

pub fn verifier_registry_pda(delegation_cluster: &Address) -> Address {
    Address::find_program_address(
        &[VERIFIER_REGISTRY_SEED, delegation_cluster.as_ref()],
        &crate::ID,
    )
    .0
}

pub fn operator_bond_pda(delegation_cluster: &Address) -> Address {
    Address::find_program_address(
        &[OPERATOR_BOND_SEED, delegation_cluster.as_ref()],
        &crate::ID,
    )
    .0
}

pub fn verifier_bond_pda(
    delegation_cluster: &Address,
    verifier: &Address,
) -> Address {
    Address::find_program_address(
        &[
            VERIFIER_BOND_SEED,
            delegation_cluster.as_ref(),
            verifier.as_ref(),
        ],
        &crate::ID,
    )
    .0
}

pub fn state_buffer_pda(
    account: &Address,
    commit_seq: u32,
    authority: &Address,
) -> Address {
    state_buffer_pda_with_bump(account, commit_seq, authority).0
}

pub fn state_buffer_pda_with_bump(
    account: &Address,
    commit_seq: u32,
    authority: &Address,
) -> (Address, u8) {
    Address::find_program_address(
        &[
            STATE_BUFFER_SEED,
            account.as_ref(),
            &commit_seq.to_le_bytes(),
            authority.as_ref(),
        ],
        &crate::ID,
    )
}

pub fn pending_commitment_pda(account: &Address, commit_seq: u32) -> Address {
    pending_commitment_pda_with_bump(account, commit_seq).0
}

pub fn pending_commitment_pda_with_bump(
    account: &Address,
    commit_seq: u32,
) -> (Address, u8) {
    Address::find_program_address(
        &[
            PENDING_COMMITMENT_SEED,
            account.as_ref(),
            &commit_seq.to_le_bytes(),
        ],
        &crate::ID,
    )
}

pub fn challenge_pda(
    account: &Address,
    commit_seq: u32,
    challenger: &Address,
) -> Address {
    Address::find_program_address(
        &[
            CHALLENGE_SEED,
            account.as_ref(),
            &commit_seq.to_le_bytes(),
            challenger.as_ref(),
        ],
        &crate::ID,
    )
    .0
}

/// Derives the protocol-fee vault retained from the legacy namespace.
pub fn protocol_fees_vault_pda() -> Address {
    Address::find_program_address(&[PROTOCOL_FEES_VAULT_SEED], &crate::ID).0
}

/// Derives the legacy DelegationRecord consumed temporarily by fraud proofs.
pub fn legacy_delegation_record_pda(delegated_account: &Address) -> Address {
    Address::find_program_address(
        &[
            crate::legacy::pda::DELEGATION_RECORD_TAG,
            delegated_account.as_ref(),
        ],
        &crate::ID,
    )
    .0
}

/// Derives the legacy DelegationMetadata consumed temporarily by fraud proofs.
pub fn legacy_delegation_metadata_pda(delegated_account: &Address) -> Address {
    Address::find_program_address(
        &[
            crate::legacy::pda::DELEGATION_METADATA_TAG,
            delegated_account.as_ref(),
        ],
        &crate::ID,
    )
    .0
}
