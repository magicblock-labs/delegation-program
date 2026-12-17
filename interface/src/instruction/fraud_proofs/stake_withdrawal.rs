use solana_program::{
    instruction::{AccountMeta, Instruction},
    pubkey::Pubkey,
};
use wheels::layout::Encodable;

use crate::{verifier_registry_pda, StakeActor};

pub fn request_stake_withdrawal(
    actor: Pubkey,
    cluster: Pubkey,
    kind: StakeActor,
) -> Instruction {
    let mut accounts = vec![
        AccountMeta::new_readonly(actor, true),
        AccountMeta::new(kind.bond_pda(&cluster, &actor), false),
        AccountMeta::new_readonly(cluster, false),
    ];
    if kind == StakeActor::Verifier {
        accounts.push(AccountMeta::new(verifier_registry_pda(&cluster), false));
    }
    Instruction {
        program_id: crate::ID,
        accounts,
        data: [
            dpi::Instruction::RequestStakeWithdrawal.to_vec(),
            kind.encode().unwrap(),
        ]
        .concat(),
    }
}
