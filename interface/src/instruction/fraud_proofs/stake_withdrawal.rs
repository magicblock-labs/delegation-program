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
    stake_instruction(
        dpi::Instruction::RequestStakeWithdrawal,
        actor,
        cluster,
        kind,
    )
}

pub fn withdraw_stake(
    actor: Pubkey,
    cluster: Pubkey,
    kind: StakeActor,
) -> Instruction {
    stake_instruction(dpi::Instruction::WithdrawStake, actor, cluster, kind)
}

fn stake_instruction(
    ix: dpi::Instruction,
    actor: Pubkey,
    cluster: Pubkey,
    kind: StakeActor,
) -> Instruction {
    let withdrawing = ix == dpi::Instruction::WithdrawStake;
    let mut accounts = vec![
        AccountMeta {
            pubkey: actor,
            is_signer: true,
            is_writable: withdrawing,
        },
        AccountMeta::new(kind.bond_pda(&cluster, &actor), false),
        AccountMeta::new_readonly(cluster, false),
    ];
    if kind == StakeActor::Verifier {
        accounts.push(AccountMeta {
            pubkey: verifier_registry_pda(&cluster),
            is_signer: false,
            is_writable: !withdrawing,
        });
    }
    Instruction {
        program_id: crate::ID,
        accounts,
        data: [ix.to_vec(), kind.encode().unwrap()].concat(),
    }
}
