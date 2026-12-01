//! Render registered content while preserving bridge errors instead of panicking.
use std::{
    cell::{Cell, RefCell},
    fmt,
};

pub(super) fn render(
    callback: impl FnMut(&mut fmt::Formatter<'_>) -> Option<Result<fmt::Result, String>>,
) -> Option<Result<String, String>> {
    struct Render<F> {
        callback: RefCell<F>,
        found: Cell<bool>,
        error: RefCell<Option<String>>,
    }
    impl<F> fmt::Display for Render<F>
    where
        F: FnMut(&mut fmt::Formatter<'_>) -> Option<Result<fmt::Result, String>>,
    {
        fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            let Some(result) = (self.callback.borrow_mut())(formatter) else {
                return Ok(());
            };
            self.found.set(true);
            match result {
                Ok(result) => result,
                Err(error) => {
                    *self.error.borrow_mut() = Some(error);
                    Err(fmt::Error)
                }
            }
        }
    }
    let renderer = Render {
        callback: RefCell::new(callback),
        found: Cell::new(false),
        error: RefCell::new(None),
    };
    let mut output = String::new();
    let result = fmt::write(&mut output, format_args!("{renderer}"));
    if !renderer.found.get() {
        return None;
    }
    Some(match renderer.error.into_inner() {
        Some(error) => Err(error),
        None => result
            .map(|()| output)
            .map_err(|_| "native formatting failed".into()),
    })
}
