//! Metadata collected from the same exported Rust declarations as native handlers.

/// Concatenate declaration groups at compile time, including empty catalogues.
macro_rules! concat_declarations {
    ($($group:expr),* $(,)?) => {{
        const GROUPS: &[&[$crate::BuiltinDeclaration]] = &[$($group),*];
        const COUNT: usize = {
            let mut count = 0;
            let mut index = 0;
            while index < GROUPS.len() {
                count += GROUPS[index].len();
                index += 1;
            }
            count
        };
        const COMBINED: &[$crate::BuiltinDeclaration] = if COUNT == 0 {
            &[]
        } else {
            &{
                let mut first = 0;
                while GROUPS[first].is_empty() {
                    first += 1;
                }
                let mut declarations = [GROUPS[first][0]; COUNT];
                let mut index = 0;
                let mut group = 0;
                while group < GROUPS.len() {
                    let mut item = 0;
                    while item < GROUPS[group].len() {
                        declarations[index] = GROUPS[group][item];
                        index += 1;
                        item += 1;
                    }
                    group += 1;
                }
                declarations
            }
        };
        COMBINED
    }};
}
pub(crate) use concat_declarations;

use rils_stdlib_macros::native_metadata_registry;
rils_stdlib::stdlib_definitions!(native_metadata_registry);

#[cfg(test)]
#[path = "../tests/unit/declaration_groups.rs"]
mod tests;
