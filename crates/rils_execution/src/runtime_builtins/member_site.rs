//! Cache declaration metadata at a generated conversion site.
type Member = (
    &'static rils_builtins::BuiltinDeclaration,
    &'static rils_builtins::BuiltinMember,
);

pub(crate) struct MemberSite {
    symbol: &'static str,
    member: std::sync::OnceLock<Option<Member>>,
}

impl MemberSite {
    pub(crate) const fn new(symbol: &'static str) -> Self {
        Self {
            symbol,
            member: std::sync::OnceLock::new(),
        }
    }

    pub(super) fn get(&self) -> Result<Member, String> {
        self.member
            .get_or_init(|| rils_builtins::native_member_owner(self.symbol))
            .ok_or_else(|| format!("native symbol `{}` has no declaration", self.symbol))
    }
}
