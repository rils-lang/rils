#[decl_rils(core::fixture)]
mod native {
    #[rils_struct]
    pub struct Capsule<E, #[rils_storage(slot(E), crate::Capsule)] State = std::cell::RefCell<E>>(
        State,
        std::marker::PhantomData<E>,
    );

    impl<E, State> Capsule<E, State> {
        pub fn with_storage(storage: State) -> Self {
            Self(storage, std::marker::PhantomData)
        }
    }

    impl<E, State: SlotNew<E>> Capsule<E, State> {
        #[export_rils]
        #[rils_return(Self)]
        pub fn seal(value: E) -> State::NewOutput<Self> {
            State::new(value, Self::with_storage)
        }
    }

    impl<E, State: SlotReplace<E>> Capsule<E, State> {
        #[export_rils]
        #[rils_return(E)]
        pub fn exchange(&self, value: E) -> State::ReplaceOutput<E> {
            self.0.replace(value, |previous| previous)
        }

        #[export_rils]
        #[rils_return(())]
        pub fn overwrite(&self, value: E) -> State::ReplaceOutput<()> {
            self.0.replace(value, drop)
        }
    }

    impl<E, State: SlotCopy<E>> Capsule<E, State> {
        #[export_rils]
        #[rils_return(E)]
        pub fn duplicate(&self) -> State::CopyOutput {
            self.0.copy()
        }
    }

    impl<E, State: SlotBorrow<E>> Capsule<E, State> {
        #[export_rils]
        #[rils_return(&E)]
        pub fn inspect(&self) -> State::BorrowOutput<'_> {
            self.0.borrow()
        }

        #[export_rils]
        #[rils_return(&mut E)]
        pub fn edit(&self) -> State::BorrowMutOutput<'_> {
            self.0.borrow_mut()
        }
    }
}
