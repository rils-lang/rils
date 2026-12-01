mod native {
    #[rils_struct]
    pub struct Capsule<E, #[rils_storage(slot(E), crate::Capsule)] State = std::cell::Cell<E>>(
        State,
        std::marker::PhantomData<E>,
    );
    impl<E, State: Backend<E>> Capsule<E, State> {
        #[export_rils]
        pub fn unconstrained(&self) -> bool { true }
        #[export_rils]
        #[rils_where(E: Copy)]
        #[rils_return(E)]
        pub fn duplicate(&self) -> State::Output { self.0.copy() }
    }
    #[rils_where(E: Clone)]
    impl<E, State> Capsule<E, State> where State: OtherBackend<E> {
        #[export_rils]
        pub fn constrained<U>(&self, other: U) -> U where E: Eq, U: Copy {
            other
        }
    }
}
