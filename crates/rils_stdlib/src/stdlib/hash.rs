//! Hashing state supplied by the standard library.
use rils_stdlib_macros::decl_rils;

pub mod context;

#[decl_rils(core::hash)]
mod native {
    /// The standard hash state. Its algorithm and results are not stable across releases.
    #[rils_struct]
    #[rils_native(opaque, rils_stdlib::stdlib::hash::DefaultHasher)]
    pub struct DefaultHasher(std::collections::hash_map::DefaultHasher);

    impl DefaultHasher {
        /// Creates a new empty hash state.
        #[export_rils]
        pub fn new() -> Self {
            Self(std::collections::hash_map::DefaultHasher::new())
        }
    }

    #[rils_impl]
    impl Default for DefaultHasher {
        /// Creates an empty hash state with the default algorithm.
        fn default() -> Self {
            Self::new()
        }
    }

    #[rils_impl]
    impl ::core::hash::Hasher for DefaultHasher {
        /// Returns the current hash without resetting the state.
        #[rils_context(rils_stdlib::stdlib::hash::context::finish)]
        fn finish(&self) -> u64 {
            ::core::hash::Hasher::finish(&self.0)
        }

        /// Adds bytes to the current hash state.
        #[rils_context(rils_stdlib::stdlib::hash::context::write)]
        fn write(&mut self, bytes: &[u8]) {
            ::core::hash::Hasher::write(&mut self.0, bytes);
        }
    }
}

pub use native::DefaultHasher;
