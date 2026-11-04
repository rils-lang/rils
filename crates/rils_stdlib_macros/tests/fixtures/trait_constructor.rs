use rils_stdlib_macros::decl_rils;

pub trait SeedStorage {
    fn seed() -> Self;
}

impl<A, B> SeedStorage for Vec<(A, B)> {
    fn seed() -> Self {
        Vec::new()
    }
}

#[decl_rils(core::fixture)]
mod native {
    #[rils_struct]
    pub struct Seeded<
        A,
        B,
        #[rils_storage(sequence((A, B)), constructor_fixture::Seeded, backend = rils_stdlib::storage::Contiguous)] S = Vec<(A, B)>,
    >(S, std::marker::PhantomData<(A, B)>);

    impl<A, B, S> Seeded<A, B, S> {
        pub fn into_storage(self) -> S {
            self.0
        }
    }

    #[rils_impl]
    impl<A, B, S: super::SeedStorage> Default for Seeded<A, B, S> {
        fn default() -> Self {
            Self(S::seed(), std::marker::PhantomData)
        }
    }
}

pub use native::Seeded;
