use rils_stdlib_macros::decl_rils;

#[decl_rils(core::fixture)]
mod native {
    /// Owns a value behind a fixed-size Rust wrapper.
    #[rils_struct]
    #[rils_native(opaque, opaque_fixture::Envelope)]
    pub struct Envelope<T>(std::boxed::Box<T>);

    impl<T> Envelope<T> {
        #[export_rils]
        pub fn wrap(value: T) -> Self {
            Self(std::boxed::Box::new(value))
        }

        #[export_rils]
        pub fn extract(self) -> T {
            *self.0
        }
    }

    /// Shares two distinct language type parameters without cloning either payload.
    #[rils_struct]
    #[rils_native(opaque, opaque_fixture::SharedPair)]
    pub struct SharedPair<A, B>(std::rc::Rc<(A, B)>);

    #[rils_impl]
    impl<A, B> Clone for SharedPair<A, B> {
        fn clone(&self) -> Self {
            Self(std::rc::Rc::clone(&self.0))
        }
    }

    impl<A, B> SharedPair<A, B> {
        #[export_rils]
        pub fn pair(first: A, second: B) -> Self {
            Self(std::rc::Rc::new((first, second)))
        }

        #[export_rils]
        pub fn owners(&self) -> usize {
            std::rc::Rc::strong_count(&self.0)
        }
    }

    /// An opaque value need not have any language type parameters.
    #[rils_struct]
    #[rils_native(opaque, opaque_fixture::Ticket)]
    #[rils_impl(Clone)]
    #[derive(Clone)]
    pub struct Ticket;

    /// Rust implementation traits stay private without a language declaration.
    #[rils_struct]
    #[rils_native(opaque, opaque_fixture::PrivateClone)]
    #[derive(Clone)]
    pub struct PrivateClone;
}

pub use native::{Envelope, PrivateClone, SharedPair, Ticket};
