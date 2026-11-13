//! Source impl templates must work independently of iterator names and identity bodies.

trait Measure {
    fn measure(&self) -> i32;
}
trait Adjust {
    type Output;
    fn adjust(self) -> Self::Output;
}
impl<T: Measure> Adjust for T {
    type Output = i32;
    fn adjust(self) -> i32 {
        self.measure() + 1
    }
}

#[path = "fixtures/source_impl_checked.rs"]
mod checked;

struct Number(i32);
impl Measure for Number {
    fn measure(&self) -> i32 {
        self.0
    }
}

#[test]
fn arbitrary_source_body_is_checked_against_its_existing_rust_trait() {
    assert_eq!(Number(41).adjust(), 42);
}
