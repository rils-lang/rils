mod hidden_fields {
    #[rils_struct]
    pub struct Hidden<Element> { payload: Option<(Element, [Element; 2])> }
}
mod independent {
    #[rils_struct]
    #[rils_layout(independent)]
    pub struct Cursor<Element>(Backend<Element>);
}
mod missing {
    #[rils_struct]
    pub struct Cursor<Element>(Backend<Element>);
}
mod exposed {
    #[rils_struct]
    #[rils_layout(independent)]
    pub struct Cursor<Element> { pub item: Element }
}
mod duplicated {
    #[rils_struct]
    #[rils_layout(independent)]
    #[rils_layout(independent)]
    pub struct Cursor<Element>(Backend<Element>);
}
mod unknown {
    #[rils_struct]
    #[rils_layout(lazy)]
    pub struct Cursor<Element>(Backend<Element>);
}
mod conflicting {
    #[rils_struct]
    #[rils_layout(independent)]
    pub struct Cursor<Element, #[rils_storage(sequence, crate::Cursor, backend = rils_stdlib::storage::Contiguous)] S = Vec<Element>>(S);
}
mod unmarked {
    #[rils_layout(independent)]
    pub struct Cursor<Element>(Backend<Element>);
}
