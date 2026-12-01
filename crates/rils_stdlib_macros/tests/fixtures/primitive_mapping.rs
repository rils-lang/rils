pub static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub trait Factory {
    fn make(value: Self, invert: bool) -> Self;
}

#[rils_stdlib_macros::decl_rils(core::primitive)]
mod primitive {
    #[rils_struct]
    #[rils_primitive(bool, rils_stdlib::fixture::Flag)]
    pub struct Flag(bool);

    #[rils_impl]
    impl Default for Flag {
        fn default() -> Self {
            super::CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Self(true)
        }
    }

    #[rils_impl]
    impl rils_stdlib::fixture::Factory for Flag {
        fn make(value: Self, invert: bool) -> Self {
            super::CALLS.fetch_add(2, std::sync::atomic::Ordering::SeqCst);
            Self(value.0 ^ invert)
        }
    }

    #[rils_impl]
    impl ::core::ops::Not for Flag {
        type Output = Self;
        fn not(self) -> Self {
            Self(!self.0)
        }
    }

    impl Flag {
        pub fn make(_: Self, _: bool) -> Self {
            panic!("trait dispatch must preserve its identity")
        }
    }

    #[rils_struct]
    #[rils_primitive(char, rils_stdlib::fixture::Character)]
    pub struct Character(char);

    #[rils_impl]
    impl Default for Character {
        fn default() -> Self {
            Self('x')
        }
    }

    #[rils_struct]
    #[rils_primitive((), rils_stdlib::fixture::Empty)]
    pub struct Empty(());

    #[rils_impl]
    impl Default for Empty {
        fn default() -> Self {
            super::CALLS.fetch_add(4, std::sync::atomic::Ordering::SeqCst);
            Self(())
        }
    }
}

pub use primitive::{Character, Empty, Flag};
