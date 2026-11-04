use rils_stdlib_macros::decl_rils;

pub trait Factory {
    fn create() -> Self;
    fn from_count(count: usize) -> Self;
    fn measure(&self) -> usize;
}

#[decl_rils(core::string)]
mod native {
    #[derive(Clone, Debug, PartialEq, Eq)]
    #[rils_struct]
    #[rils_layout(independent)]
    pub struct String(pub std::string::String);

    #[rils_impl]
    impl Default for String {
        fn default() -> Self {
            Self("fixture-default".into())
        }
    }

    #[rils_impl]
    impl rils_stdlib::fixture::Factory for String {
        fn create() -> Self {
            Self("trait-factory".into())
        }

        fn from_count(count: usize) -> Self {
            Self("x".repeat(count))
        }

        fn measure(&self) -> usize {
            self.0.len() + 100
        }
    }

    impl String {
        #[export_rils]
        pub fn create() -> Self {
            Self("inherent-factory".into())
        }

        #[export_rils]
        pub fn measure(&self) -> usize {
            self.0.len()
        }

        #[export_rils]
        pub fn append(&self, other: String) -> Self {
            Self(format!("{}{}", self.0, other.0))
        }
    }
}

pub use native::String;
