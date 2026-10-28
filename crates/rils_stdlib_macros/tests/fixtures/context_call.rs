#[decl_rils(core::fixture)]
mod native {
    #[rils_struct]
    pub struct Probe;
    impl Probe {
        #[export_rils]
        #[rils_context(fixture::handlers::inspect)]
        pub fn inspect<T>(&self, item: &T) -> bool { true }
        #[export_rils]
        #[rils_context(fixture::handlers::change)]
        pub fn change(&mut self, count: i32) { let _ = count; }
    }
}
