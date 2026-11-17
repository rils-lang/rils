mod valid {
    #[rils_struct]
    #[rils_fundamental]
    #[rils_layout(independent)]
    pub struct Wrapper<T>(T);
}
mod missing_export {
    #[rils_fundamental]
    pub struct Wrapper<T>(T);
}
mod multiple_parameters {
    #[rils_struct]
    #[rils_fundamental]
    pub struct Wrapper<T, U>(T, U);
}
mod no_parameter {
    #[rils_struct]
    #[rils_fundamental]
    pub struct Wrapper(i32);
}
mod const_parameter {
    #[rils_struct]
    #[rils_fundamental]
    pub struct Wrapper<const N: usize>([i32; N]);
}
mod arguments {
    #[rils_struct]
    #[rils_fundamental(T)]
    pub struct Wrapper<T>(T);
}
mod duplicate {
    #[rils_struct]
    #[rils_fundamental]
    #[rils_fundamental]
    pub struct Wrapper<T>(T);
}
mod wrong_kind {
    #[rils_fundamental]
    pub fn wrapper() {}
}
