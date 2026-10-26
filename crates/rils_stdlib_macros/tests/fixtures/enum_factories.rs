pub static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub trait Factory {
    fn make() -> Self;
}

#[rils_stdlib_macros::decl_rils(core::option)]
mod native {
    #[rils_enum]
    pub enum Option<T> {
        None,
        Some(T),
    }

    #[rils_impl]
    impl<T> Default for Option<T> {
        fn default() -> Self {
            rils_stdlib::fixture::CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Self::None
        }
    }

    #[rils_impl]
    impl<T> rils_stdlib::fixture::Factory for Option<T> {
        fn make() -> Self {
            rils_stdlib::fixture::CALLS.fetch_add(3, std::sync::atomic::Ordering::SeqCst);
            Self::None
        }
    }

    impl<T> Option<T> {
        pub fn make() -> Self {
            panic!("the trait factory must not call the inherent method")
        }
    }
}

pub use native::Option;
