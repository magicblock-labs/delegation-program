mod account_meta;
mod instruction;

pub use account_meta::*;
pub use instruction::*;
use pinocchio::Address;

use crate::legacy::args::{
    EncryptedBuffer, MaybeEncryptedInstruction, MaybeEncryptedIxData,
    MaybeEncryptedPubkey, PostDelegationActions,
};

pub trait ClearText: Sized {
    type Output;

    fn cleartext(self) -> Self::Output;
}

pub trait ClearTextWithInsertable: Sized {
    type Output;

    fn cleartext_with_insertable(
        self,
        insertable: PostDelegationActions,
        insert_before_index: usize,
    ) -> Self::Output;
}

impl ClearText for Vec<u8> {
    type Output = MaybeEncryptedIxData;

    fn cleartext(self) -> Self::Output {
        MaybeEncryptedIxData {
            prefix: self,
            suffix: EncryptedBuffer::default(),
        }
    }
}

impl ClearText for Vec<solana_instruction::Instruction> {
    type Output = PostDelegationActions;

    fn cleartext(self) -> Self::Output {
        let mut signers: Vec<solana_instruction::AccountMeta> = Vec::new();
        let mut non_signers: Vec<solana_instruction::AccountMeta> = Vec::new();

        let mut add_to_signers = |meta: &solana_instruction::AccountMeta| {
            assert!(meta.is_signer, "AccountMeta must be a signer");
            let Some(found) =
                signers.iter_mut().find(|m| m.pubkey == meta.pubkey)
            else {
                signers.push(meta.clone());
                return;
            };

            found.is_signer |= meta.is_signer;
            found.is_writable |= meta.is_writable;
        };

        let mut add_to_non_signers =
            |meta: &solana_instruction::AccountMeta| {
                assert!(!meta.is_signer, "AccountMeta must not be a signer");
                let Some(found) =
                    non_signers.iter_mut().find(|m| m.pubkey == meta.pubkey)
                else {
                    non_signers.push(meta.clone());
                    return;
                };

                found.is_writable |= meta.is_writable;
            };

        for meta in self
            .iter()
            .flat_map(|ix| ix.accounts.iter())
            .filter(|meta| meta.is_signer)
        {
            add_to_signers(meta);
        }

        for ix in self.iter() {
            add_to_non_signers(&solana_instruction::AccountMeta::new_readonly(
                ix.program_id,
                false,
            ));
            for meta in ix.accounts.iter().filter(|meta| !meta.is_signer) {
                let Some(found) =
                    signers.iter_mut().find(|m| m.pubkey == meta.pubkey)
                else {
                    add_to_non_signers(meta);
                    continue;
                };

                found.is_writable |= meta.is_writable;
            }
        }

        if signers.len() + non_signers.len()
            > crate::compact::MAX_PUBKEYS as usize
        {
            panic!(
                "delegate_with_actions supports at most {} unique pubkeys",
                crate::compact::MAX_PUBKEYS
            );
        }

        let index_of = |pk: &solana_address::Address| -> u8 {
            if let Some(index) = signers.iter().position(|s| &s.pubkey == pk) {
                return index as u8;
            }
            signers.len() as u8
                + non_signers
                    .iter()
                    .position(|ns| &ns.pubkey == pk)
                    .expect("pubkey must exist in signers or non_signers")
                    as u8
        };

        let compact_instructions: Vec<MaybeEncryptedInstruction> = self
            .into_iter()
            .map(|ix| MaybeEncryptedInstruction {
                program_id: index_of(&ix.program_id),

                accounts: ix
                    .accounts
                    .into_iter()
                    .map(|meta| {
                        let index = index_of(&meta.pubkey);
                        crate::compact::AccountMeta::try_new(
                            index,
                            meta.is_signer,
                            meta.is_writable,
                        )
                        .expect("compact account index must fit in 6 bits")
                        .cleartext()
                    })
                    .collect(),

                data: ix.data.cleartext(),
            })
            .collect();

        PostDelegationActions {
            inserted_signers: 0,
            inserted_non_signers: 0,

            signers: signers.iter().map(|s| s.pubkey.to_bytes()).collect(),

            non_signers: non_signers
                .into_iter()
                .map(|ns| MaybeEncryptedPubkey::ClearText(ns.pubkey.to_bytes()))
                .collect(),

            instructions: compact_instructions,
        }
    }
}

impl ClearTextWithInsertable for Vec<solana_instruction::Instruction> {
    type Output = PostDelegationActions;
    fn cleartext_with_insertable(
        self,
        insertable: PostDelegationActions,
        insert_before_index: usize,
    ) -> Self::Output {
        assert!(
            insertable.inserted_signers == 0,
            "PostDelegationActions does not support multiple merge/insert"
        );
        assert!(
            insertable.inserted_non_signers == 0,
            "PostDelegationActions does not support multiple merge/insert"
        );

        let old_signers_len = insertable.signers.len();
        let old_non_signers_len = insertable.non_signers.len();
        let old_total = old_signers_len + old_non_signers_len;

        let skipable_signer_pubkeys: Vec<Option<Address>> = insertable
            .signers
            .iter()
            .map(|signer| Some((*signer).into()))
            .collect();

        // add keys from actions (pre-encrypted instructions)
        let skipable_pubkeys: Vec<Option<Address>> = {
            let mut skipable: Vec<Option<Address>> = vec![];
            for signer in insertable.signers.iter() {
                skipable.push(Some((*signer).into()));
            }
            for non_signer in insertable.non_signers.iter() {
                if let MaybeEncryptedPubkey::ClearText(non_signer) = non_signer
                {
                    skipable.push(Some((*non_signer).into()));
                } else {
                    // Important: None is added to the list, to mark that the pubkey (corresponding
                    // to this index) is encrypted and the index is already taken, that prevents
                    // other keys from taking this index. It ensures that the index referred
                    // by insertable.instructions correctly points to this slot.
                    skipable.push(None);
                }
            }
            skipable
        };

        let mut signers: Vec<solana_instruction::AccountMeta> = Vec::new();
        let mut non_signers: Vec<solana_instruction::AccountMeta> = Vec::new();

        let add_to =
            |metas: &mut Vec<solana_instruction::AccountMeta>,
             meta: &solana_instruction::AccountMeta,
             skipable_pubkeys: &[Option<Address>]| {
                if skipable_pubkeys.contains(&Some(meta.pubkey)) {
                    return;
                }

                if let Some(found) =
                    metas.iter_mut().find(|m| m.pubkey == meta.pubkey)
                {
                    found.is_writable |= meta.is_writable;
                } else {
                    metas.push(meta.clone());
                }
            };

        for signer_meta in self
            .iter()
            .flat_map(|ix| ix.accounts.iter())
            .filter(|meta| meta.is_signer)
        {
            add_to(&mut signers, signer_meta, &skipable_signer_pubkeys);
        }

        for ix in self.iter() {
            add_to(
                &mut non_signers,
                &solana_instruction::AccountMeta::new_readonly(
                    ix.program_id,
                    false,
                ),
                &skipable_pubkeys,
            );
            for non_signer_meta in
                ix.accounts.iter().filter(|meta| !meta.is_signer)
            {
                if let Some(signer) = signers
                    .iter_mut()
                    .find(|m| m.pubkey == non_signer_meta.pubkey)
                {
                    // this non_signer_meta is previously seen as signer, so we need to
                    // update its is_writable only.
                    signer.is_writable |= non_signer_meta.is_writable;
                } else {
                    add_to(
                        &mut non_signers,
                        non_signer_meta,
                        &skipable_pubkeys,
                    );
                }
            }
        }

        if old_total + signers.len() + non_signers.len()
            > crate::compact::MAX_PUBKEYS as usize
        {
            panic!(
                "delegate_with_actions supports at most {} unique pubkeys",
                crate::compact::MAX_PUBKEYS
            );
        }

        let index_of = |pk: &solana_address::Address| -> u8 {
            //
            // The final list will be this as per PostDelegationActions:
            //
            //  [insertable.signers..., new.signers..., insertable.non_signers..., new.non_signers...]
            //
            // However, the final list will invalidate the indices (of non-signers) referred to
            // by insertable.instructions, though indices of signers will continue to be correct.
            //
            // To deal with that, we need to compute the indices of newly added pubkeys
            // differently, accordingly to this imagined list:
            //
            //  [insertable.signers..., insertable.non_signers..., new.signers..., new.non_signers...]
            //
            // That means, if a key is found in skipable_pubkeys, its index will be returned as it
            // is. Else, we'll add `old_total` to the index computed for the following list:
            //
            //  [new.signers..., new.non_signers...]
            //
            if let Some(index) = skipable_pubkeys
                .iter()
                .position(|pubkey| pubkey == &Some(*pk))
            {
                return index as u8;
            }

            if let Some(index) = signers.iter().position(|s| &s.pubkey == pk) {
                return (old_total + index) as u8;
            }
            (old_total
                + signers.len()
                + non_signers.iter().position(|ns| &ns.pubkey == pk).unwrap())
                as u8
        };

        let index_of_signer = |pk: &solana_address::Address| -> u8 {
            if let Some(index) = skipable_signer_pubkeys
                .iter()
                .position(|pubkey| pubkey == &Some(*pk))
            {
                return index as u8;
            }

            // This lookup is only used for metas from `self` that have
            // `is_signer = true`. The earlier signer collection loop inserts
            // every such pubkey unless existing inserted signer storage can
            // satisfy it, which returns above.
            let Some(index) = signers.iter().position(|s| &s.pubkey == pk)
            else {
                unreachable!("signer meta must resolve to inserted or new signer storage");
            };
            (old_total + index) as u8
        };

        let mut compact_instructions: Vec<MaybeEncryptedInstruction> = self
            .into_iter()
            .map(|ix| MaybeEncryptedInstruction {
                program_id: index_of(&ix.program_id),

                accounts: ix
                    .accounts
                    .into_iter()
                    .map(|meta| {
                        let index = if meta.is_signer {
                            index_of_signer(&meta.pubkey)
                        } else {
                            index_of(&meta.pubkey)
                        };
                        crate::compact::AccountMeta::try_new(
                            index,
                            meta.is_signer,
                            meta.is_writable,
                        )
                        .expect("compact account index must fit in 6 bits")
                        .cleartext()
                    })
                    .collect(),

                data: ix.data.cleartext(),
            })
            .collect();

        // Merge all parts now
        let mut rv = insertable;
        rv.inserted_signers = old_signers_len as u8;
        rv.inserted_non_signers = old_non_signers_len as u8;

        rv.signers.extend_from_slice(
            &signers
                .iter()
                .map(|s| s.pubkey.to_bytes())
                .collect::<Vec<_>>(),
        );
        rv.non_signers.extend_from_slice(
            &non_signers
                .iter()
                .map(|ns| MaybeEncryptedPubkey::ClearText(ns.pubkey.to_bytes()))
                .collect::<Vec<_>>(),
        );

        if insert_before_index <= compact_instructions.len() {
            compact_instructions.splice(
                insert_before_index..insert_before_index,
                rv.instructions,
            );
        } else {
            compact_instructions.extend_from_slice(&rv.instructions);
        }

        rv.instructions = compact_instructions;

        rv
    }
}

#[cfg(test)]
mod tests {
    use solana_instruction::{AccountMeta, Instruction};
    use solana_pubkey::Pubkey;

    use super::*;
    use crate::legacy::args::MaybeEncryptedAccountMeta;

    fn pk(byte: u8) -> Pubkey {
        Pubkey::new_from_array([byte; 32])
    }

    fn assert_cleartext_meta(
        meta: &MaybeEncryptedAccountMeta,
        expected_index: u8,
        expected_signer: bool,
    ) {
        let MaybeEncryptedAccountMeta::ClearText(meta) = meta else {
            panic!("expected cleartext account meta");
        };
        assert_eq!(meta.key(), expected_index);
        assert_eq!(meta.is_signer(), expected_signer);
    }

    #[test]
    fn test_cleartext_with_insertable_indices() {
        let s1 = pk(1);
        let s2 = pk(2);
        let n1 = pk(3);
        let n2 = pk(4);
        let n3 = pk(5);

        let insertable = PostDelegationActions {
            inserted_signers: 0,
            inserted_non_signers: 0,
            signers: vec![s1.to_bytes(), s2.to_bytes()],
            non_signers: vec![
                MaybeEncryptedPubkey::ClearText(n1.to_bytes()),
                MaybeEncryptedPubkey::ClearText(n2.to_bytes()),
                MaybeEncryptedPubkey::Encrypted(EncryptedBuffer::new(
                    n3.to_bytes().into(),
                )),
            ],
            instructions: vec![MaybeEncryptedInstruction {
                program_id: 0,
                accounts: vec![],
                data: MaybeEncryptedIxData {
                    prefix: vec![],
                    suffix: EncryptedBuffer::new(vec![]),
                },
            }],
        };

        assert_eq!(insertable.signers.len(), 2);
        assert_eq!(insertable.non_signers.len(), 3);

        let ns1 = pk(6);
        let nn1 = pk(7);
        let program_id = pk(8);

        let ix = Instruction {
            program_id,
            accounts: vec![
                AccountMeta::new_readonly(s1, true), // reuse old key
                AccountMeta::new_readonly(ns1, true),
                AccountMeta::new_readonly(nn1, false),
                AccountMeta::new_readonly(n3, false), // reuse old key but encrypted
            ],
            data: vec![1, 2, 3],
        };

        let actions = vec![ix].cleartext_with_insertable(insertable, 1);

        assert_eq!(actions.inserted_signers, 2);
        assert_eq!(actions.inserted_non_signers, 3); // even though 1 is encrypted

        assert_eq!(actions.signers.len(), 3);
        assert_eq!(actions.non_signers.len(), 5 + 1); // n3 is inserted again

        assert_eq!(
            actions.signers,
            vec![s1.to_bytes(), s2.to_bytes(), ns1.to_bytes()]
        );
        assert_eq!(
            actions.non_signers,
            vec![
                MaybeEncryptedPubkey::ClearText(n1.to_bytes()),
                MaybeEncryptedPubkey::ClearText(n2.to_bytes()),
                MaybeEncryptedPubkey::Encrypted(EncryptedBuffer::new(
                    n3.to_bytes().into(),
                )),
                MaybeEncryptedPubkey::ClearText(program_id.to_bytes()),
                MaybeEncryptedPubkey::ClearText(nn1.to_bytes()),
                MaybeEncryptedPubkey::ClearText(n3.to_bytes()),
            ]
        );

        assert_eq!(actions.instructions.len(), 2);
        let new_ix = &actions.instructions[0];
        assert_eq!(new_ix.program_id, 6);
        assert_eq!(new_ix.accounts.len(), 4);

        assert_cleartext_meta(&new_ix.accounts[0], 0, true);
        assert_cleartext_meta(&new_ix.accounts[1], 5, true);
        assert_cleartext_meta(&new_ix.accounts[2], 7, false);
        assert_cleartext_meta(&new_ix.accounts[3], 8, false);

        // A similar check is used in process_delegate_with_actions() to
        // validate the signer security model: signer metas must resolve to
        // signer storage, and signer-storage pubkeys must be signed.
        for ix in actions.instructions.iter() {
            actions.validate_index(ix.program_id).unwrap();

            for account in &ix.accounts {
                let crate::legacy::args::MaybeEncryptedAccountMeta::ClearText(
                    meta,
                ) = account
                else {
                    continue;
                };
                let index = actions.validate_index(meta.key()).unwrap();
                if meta.is_signer() {
                    assert!(actions.is_signer(index).unwrap());
                }
            }
        }
    }

    #[test]
    fn test_cleartext_with_insertable_reuses_inserted_signer_as_non_signer() {
        let shared = pk(1);
        let program_id = pk(2);

        let insertable = PostDelegationActions {
            inserted_signers: 0,
            inserted_non_signers: 0,
            signers: vec![shared.to_bytes()],
            non_signers: vec![],
            instructions: vec![],
        };

        let ix = Instruction {
            program_id,
            accounts: vec![AccountMeta::new_readonly(shared, false)],
            data: vec![1, 2, 3],
        };

        let actions = vec![ix].cleartext_with_insertable(insertable, 0);

        assert_eq!(actions.inserted_signers, 1);
        assert_eq!(actions.inserted_non_signers, 0);
        assert_eq!(actions.signers, vec![shared.to_bytes()]);

        let new_ix = &actions.instructions[0];
        assert_cleartext_meta(&new_ix.accounts[0], 0, false);

        // A non-signer meta may reuse signer storage. The signer account is
        // available to the action set, but this instruction does not request
        // signer privilege for this account.
        let index = actions
            .validate_index(match &new_ix.accounts[0] {
                MaybeEncryptedAccountMeta::ClearText(meta) => meta.key(),
                MaybeEncryptedAccountMeta::Encrypted(_) => {
                    panic!("expected cleartext account meta")
                }
            })
            .unwrap();
        let MaybeEncryptedAccountMeta::ClearText(meta) = &new_ix.accounts[0]
        else {
            panic!("expected cleartext account meta");
        };
        assert!(!meta.is_signer());
        assert!(actions.is_signer(index).unwrap());
    }

    #[test]
    fn test_cleartext_with_insertable_adds_signer_for_inserted_non_signer() {
        let shared = pk(1);
        let program_id = pk(2);

        let insertable = PostDelegationActions {
            inserted_signers: 0,
            inserted_non_signers: 0,
            signers: vec![],
            non_signers: vec![MaybeEncryptedPubkey::ClearText(
                shared.to_bytes(),
            )],
            instructions: vec![],
        };

        let ix = Instruction {
            program_id,
            accounts: vec![AccountMeta::new_readonly(shared, true)],
            data: vec![1, 2, 3],
        };

        let actions = vec![ix].cleartext_with_insertable(insertable, 0);

        assert_eq!(actions.inserted_signers, 0);
        assert_eq!(actions.inserted_non_signers, 1);
        assert_eq!(actions.signers, vec![shared.to_bytes()]);
        assert_eq!(
            actions.non_signers,
            vec![
                MaybeEncryptedPubkey::ClearText(shared.to_bytes()),
                MaybeEncryptedPubkey::ClearText(program_id.to_bytes()),
            ]
        );

        let new_ix = &actions.instructions[0];
        assert_eq!(new_ix.program_id, 2);
        assert_cleartext_meta(&new_ix.accounts[0], 1, true);

        let MaybeEncryptedAccountMeta::ClearText(meta) = &new_ix.accounts[0]
        else {
            panic!("expected cleartext account meta");
        };
        let index = actions.validate_index(meta.key()).unwrap();
        assert!(meta.is_signer());
        assert!(actions.is_signer(index).unwrap());
    }
}
