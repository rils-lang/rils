use rils_stdlib_macros::decl_rils;

#[decl_rils(std::bridge_fixture)]
mod native {
    use rils_stdlib::stdlib::string::String;

    #[rils_struct]
    pub struct Parcel<T> {
        pub number: T,
        pub label: String,
    }

    #[rils_enum]
    pub enum Reply<T> {
        Empty,
        One(T),
        Named { value: T, label: String },
    }

    #[rils_fn]
    pub fn parcel(number: i32, label: String) -> Parcel<i32> {
        Parcel {
            number: number + 1,
            label,
        }
    }

    #[rils_fn]
    pub fn reply(kind: i32) -> Reply<i32> {
        match kind {
            0 => Reply::Empty,
            1 => Reply::One(42),
            _ => Reply::Named {
                value: 42,
                label: "record".to_owned().into(),
            },
        }
    }

    #[rils_fn]
    pub fn display<T: std::fmt::Display>(value: T) -> String {
        format!("<{value}>").into()
    }

    #[rils_fn]
    pub fn arguments(value: i32) -> i32 {
        value + 1
    }

    #[rils_fn]
    #[rils_variadic]
    pub fn concatenate(values: &[String]) -> String {
        values
            .iter()
            .map(|value| value.as_ref().as_str())
            .collect::<std::string::String>()
            .into()
    }
}

pub use native::{Parcel, Reply};
