use rils_stdlib_macros::decl_rils;

#[decl_rils(core::output_fixture)]
mod types {
    use rils_stdlib::stdlib::iterator::Iter;

    #[rils_struct]
    #[rils_input]
    pub struct Node<T> {
        pub value: T,
        pub children: Vec<Node<T>>,
    }

    #[rils_enum]
    #[rils_input]
    pub enum Tree {
        Empty,
        Leaf(i32),
        Branch { children: Vec<Tree> },
    }

    #[rils_struct]
    #[rils_input]
    pub struct Left {
        pub children: Vec<Right>,
    }

    #[rils_struct]
    #[rils_input]
    pub struct Right {
        pub children: Vec<Left>,
    }

    #[rils_struct]
    pub struct LazyNode {
        pub branches: Vec<LazyNode>,
        pub children: Iter<LazyNode>,
        pub labels: Iter<i32>,
    }
}

pub use types::*;
