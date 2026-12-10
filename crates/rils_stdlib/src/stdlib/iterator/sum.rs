//! `core::iter::Sum` trait and built-in numeric implementations.

use rils_stdlib_macros::decl_rils;

#[decl_rils(core::iter)]
mod native {
    /// Trait to represent types that can be created by summing up an iterator.
    #[rils_trait]
    pub trait Sum<A = Self>: ::core::iter::Sum<A> {
        /// Takes an iterator and generates `Self` from the elements by summing them up.
        fn sum<I: core::iter::Iterator<Item = A>>(iter: I) -> Self;
    }

    /// Sums `i8` values from an iterator.
    #[rils_source_impl]
    impl core::iter::Sum<i8> for i8 {
        fn sum<I: core::iter::Iterator<Item = i8>>(iter: I) -> i8 {
            let mut iterator = iter;
            let mut total = 0i8;
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                total = total + item.unwrap();
            }
            total
        }
    }

    /// Sums borrowed `&i8` values from an iterator.
    #[rils_source_impl]
    impl core::iter::Sum<&i8> for i8 {
        fn sum<I: core::iter::Iterator<Item = &i8>>(iter: I) -> i8 {
            let mut iterator = iter;
            let mut total = 0i8;
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                let value = item.unwrap();
                total = total + *value;
            }
            total
        }
    }

    /// Sums `i16` values from an iterator.
    #[rils_source_impl]
    impl core::iter::Sum<i16> for i16 {
        fn sum<I: core::iter::Iterator<Item = i16>>(iter: I) -> i16 {
            let mut iterator = iter;
            let mut total = 0i16;
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                total = total + item.unwrap();
            }
            total
        }
    }

    /// Sums borrowed `&i16` values from an iterator.
    #[rils_source_impl]
    impl core::iter::Sum<&i16> for i16 {
        fn sum<I: core::iter::Iterator<Item = &i16>>(iter: I) -> i16 {
            let mut iterator = iter;
            let mut total = 0i16;
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                let value = item.unwrap();
                total = total + *value;
            }
            total
        }
    }

    /// Sums `i32` values from an iterator.
    #[rils_source_impl]
    impl core::iter::Sum<i32> for i32 {
        fn sum<I: core::iter::Iterator<Item = i32>>(iter: I) -> i32 {
            let mut iterator = iter;
            let mut total = 0i32;
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                total = total + item.unwrap();
            }
            total
        }
    }

    /// Sums borrowed `&i32` values from an iterator.
    #[rils_source_impl]
    impl core::iter::Sum<&i32> for i32 {
        fn sum<I: core::iter::Iterator<Item = &i32>>(iter: I) -> i32 {
            let mut iterator = iter;
            let mut total = 0i32;
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                let value = item.unwrap();
                total = total + *value;
            }
            total
        }
    }

    /// Sums `i64` values from an iterator.
    #[rils_source_impl]
    impl core::iter::Sum<i64> for i64 {
        fn sum<I: core::iter::Iterator<Item = i64>>(iter: I) -> i64 {
            let mut iterator = iter;
            let mut total = 0i64;
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                total = total + item.unwrap();
            }
            total
        }
    }

    /// Sums borrowed `&i64` values from an iterator.
    #[rils_source_impl]
    impl core::iter::Sum<&i64> for i64 {
        fn sum<I: core::iter::Iterator<Item = &i64>>(iter: I) -> i64 {
            let mut iterator = iter;
            let mut total = 0i64;
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                let value = item.unwrap();
                total = total + *value;
            }
            total
        }
    }

    /// Sums `i128` values from an iterator.
    #[rils_source_impl]
    impl core::iter::Sum<i128> for i128 {
        fn sum<I: core::iter::Iterator<Item = i128>>(iter: I) -> i128 {
            let mut iterator = iter;
            let mut total = 0i128;
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                total = total + item.unwrap();
            }
            total
        }
    }

    /// Sums borrowed `&i128` values from an iterator.
    #[rils_source_impl]
    impl core::iter::Sum<&i128> for i128 {
        fn sum<I: core::iter::Iterator<Item = &i128>>(iter: I) -> i128 {
            let mut iterator = iter;
            let mut total = 0i128;
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                let value = item.unwrap();
                total = total + *value;
            }
            total
        }
    }

    /// Sums `isize` values from an iterator.
    #[rils_source_impl]
    impl core::iter::Sum<isize> for isize {
        fn sum<I: core::iter::Iterator<Item = isize>>(iter: I) -> isize {
            let mut iterator = iter;
            let mut total = 0isize;
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                total = total + item.unwrap();
            }
            total
        }
    }

    /// Sums borrowed `&isize` values from an iterator.
    #[rils_source_impl]
    impl core::iter::Sum<&isize> for isize {
        fn sum<I: core::iter::Iterator<Item = &isize>>(iter: I) -> isize {
            let mut iterator = iter;
            let mut total = 0isize;
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                let value = item.unwrap();
                total = total + *value;
            }
            total
        }
    }

    /// Sums `u8` values from an iterator.
    #[rils_source_impl]
    impl core::iter::Sum<u8> for u8 {
        fn sum<I: core::iter::Iterator<Item = u8>>(iter: I) -> u8 {
            let mut iterator = iter;
            let mut total = 0u8;
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                total = total + item.unwrap();
            }
            total
        }
    }

    /// Sums borrowed `&u8` values from an iterator.
    #[rils_source_impl]
    impl core::iter::Sum<&u8> for u8 {
        fn sum<I: core::iter::Iterator<Item = &u8>>(iter: I) -> u8 {
            let mut iterator = iter;
            let mut total = 0u8;
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                let value = item.unwrap();
                total = total + *value;
            }
            total
        }
    }

    /// Sums `u16` values from an iterator.
    #[rils_source_impl]
    impl core::iter::Sum<u16> for u16 {
        fn sum<I: core::iter::Iterator<Item = u16>>(iter: I) -> u16 {
            let mut iterator = iter;
            let mut total = 0u16;
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                total = total + item.unwrap();
            }
            total
        }
    }

    /// Sums borrowed `&u16` values from an iterator.
    #[rils_source_impl]
    impl core::iter::Sum<&u16> for u16 {
        fn sum<I: core::iter::Iterator<Item = &u16>>(iter: I) -> u16 {
            let mut iterator = iter;
            let mut total = 0u16;
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                let value = item.unwrap();
                total = total + *value;
            }
            total
        }
    }

    /// Sums `u32` values from an iterator.
    #[rils_source_impl]
    impl core::iter::Sum<u32> for u32 {
        fn sum<I: core::iter::Iterator<Item = u32>>(iter: I) -> u32 {
            let mut iterator = iter;
            let mut total = 0u32;
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                total = total + item.unwrap();
            }
            total
        }
    }

    /// Sums borrowed `&u32` values from an iterator.
    #[rils_source_impl]
    impl core::iter::Sum<&u32> for u32 {
        fn sum<I: core::iter::Iterator<Item = &u32>>(iter: I) -> u32 {
            let mut iterator = iter;
            let mut total = 0u32;
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                let value = item.unwrap();
                total = total + *value;
            }
            total
        }
    }

    /// Sums `u64` values from an iterator.
    #[rils_source_impl]
    impl core::iter::Sum<u64> for u64 {
        fn sum<I: core::iter::Iterator<Item = u64>>(iter: I) -> u64 {
            let mut iterator = iter;
            let mut total = 0u64;
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                total = total + item.unwrap();
            }
            total
        }
    }

    /// Sums borrowed `&u64` values from an iterator.
    #[rils_source_impl]
    impl core::iter::Sum<&u64> for u64 {
        fn sum<I: core::iter::Iterator<Item = &u64>>(iter: I) -> u64 {
            let mut iterator = iter;
            let mut total = 0u64;
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                let value = item.unwrap();
                total = total + *value;
            }
            total
        }
    }

    /// Sums `u128` values from an iterator.
    #[rils_source_impl]
    impl core::iter::Sum<u128> for u128 {
        fn sum<I: core::iter::Iterator<Item = u128>>(iter: I) -> u128 {
            let mut iterator = iter;
            let mut total = 0u128;
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                total = total + item.unwrap();
            }
            total
        }
    }

    /// Sums borrowed `&u128` values from an iterator.
    #[rils_source_impl]
    impl core::iter::Sum<&u128> for u128 {
        fn sum<I: core::iter::Iterator<Item = &u128>>(iter: I) -> u128 {
            let mut iterator = iter;
            let mut total = 0u128;
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                let value = item.unwrap();
                total = total + *value;
            }
            total
        }
    }

    /// Sums `usize` values from an iterator.
    #[rils_source_impl]
    impl core::iter::Sum<usize> for usize {
        fn sum<I: core::iter::Iterator<Item = usize>>(iter: I) -> usize {
            let mut iterator = iter;
            let mut total = 0usize;
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                total = total + item.unwrap();
            }
            total
        }
    }

    /// Sums borrowed `&usize` values from an iterator.
    #[rils_source_impl]
    impl core::iter::Sum<&usize> for usize {
        fn sum<I: core::iter::Iterator<Item = &usize>>(iter: I) -> usize {
            let mut iterator = iter;
            let mut total = 0usize;
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                let value = item.unwrap();
                total = total + *value;
            }
            total
        }
    }

    /// Sums `f32` values from an iterator.
    #[rils_source_impl]
    impl core::iter::Sum<f32> for f32 {
        fn sum<I: core::iter::Iterator<Item = f32>>(iter: I) -> f32 {
            let mut iterator = iter;
            let mut total = 0.0f32;
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                total = total + item.unwrap();
            }
            total
        }
    }

    /// Sums borrowed `&f32` values from an iterator.
    #[rils_source_impl]
    impl core::iter::Sum<&f32> for f32 {
        fn sum<I: core::iter::Iterator<Item = &f32>>(iter: I) -> f32 {
            let mut iterator = iter;
            let mut total = 0.0f32;
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                let value = item.unwrap();
                total = total + *value;
            }
            total
        }
    }

    /// Sums `f64` values from an iterator.
    #[rils_source_impl]
    impl core::iter::Sum<f64> for f64 {
        fn sum<I: core::iter::Iterator<Item = f64>>(iter: I) -> f64 {
            let mut iterator = iter;
            let mut total = 0.0f64;
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                total = total + item.unwrap();
            }
            total
        }
    }

    /// Sums borrowed `&f64` values from an iterator.
    #[rils_source_impl]
    impl core::iter::Sum<&f64> for f64 {
        fn sum<I: core::iter::Iterator<Item = &f64>>(iter: I) -> f64 {
            let mut iterator = iter;
            let mut total = 0.0f64;
            loop {
                let item = core::iter::Iterator::next(&mut iterator);
                if item.is_none() {
                    break;
                }
                let value = item.unwrap();
                total = total + *value;
            }
            total
        }
    }
}

pub use native::Sum;
