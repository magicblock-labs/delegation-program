use wheels::variable_offset_layout;

/// One owner-program seed used to derive the delegated account.
#[derive(Clone, Debug, PartialEq, Eq)]
#[variable_offset_layout(buffer_offset = any)]
pub struct DelegationSeed {
    #[flexible = 1]
    pub value: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[variable_offset_layout(buffer_offset = any)]
pub struct DelegateAccountArgs {
    /// Bump for the owner-program delegate buffer PDA.
    /// Set by the instruction builder.
    pub delegate_buffer_bump: u8,

    /// Bump used with `seeds` to derive an off-curve delegated account.
    /// Must be zero for an on-curve delegated account.
    pub delegated_account_bump: u8,

    /// Owner-program seeds used to derive an off-curve delegated account.
    #[flexible = 1]
    #[element_size = variable]
    pub seeds: Vec<DelegationSeed>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[variable_offset_layout(buffer_offset = any)]
pub struct DelegateArgs {
    /// Delegated-account arguments, in the same order as the account triplets.
    #[flexible = 1]
    #[element_size = variable]
    pub entries: Vec<DelegateAccountArgs>,
}
