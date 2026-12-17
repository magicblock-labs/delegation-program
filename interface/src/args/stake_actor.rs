use solana_address::Address;
use wheels::enum_layout;

#[enum_layout(buffer_offset = any)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StakeActor {
    Operator,
    Verifier,
}

impl StakeActor {
    pub fn bond_pda(self, cluster: &Address, actor: &Address) -> Address {
        match self {
            Self::Operator => crate::operator_bond_pda(cluster),
            Self::Verifier => crate::verifier_bond_pda(cluster, actor),
        }
    }
}
