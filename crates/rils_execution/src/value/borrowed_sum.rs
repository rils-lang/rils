//! Sum patterns inspect tags and retain payload paths without materializing bytes.

use std::rc::Rc;

use super::{ReferenceValue, Value};

pub use rils_builtins::SumBranch as Branch;

/// Inspect a borrowed sum using the same layout operation as owned values.
pub fn branch(value: &Value) -> Result<Option<Branch>, String> {
    if value.as_reference().is_none() {
        return Ok(None);
    }
    super::sum::branch(value)
}

/// Bind shared references as required by Rils borrowed-pattern semantics.
pub fn payload(value: &Value, branch: Branch) -> Result<Value, String> {
    project_payload(value, branch, false)
}

/// Bind a sum payload with the permissions of its borrowed source.
pub fn bind_payload(value: &Value, branch: Branch) -> Result<Value, String> {
    project_payload(value, branch, true)
}

fn project_payload(
    value: &Value,
    branch: Branch,
    preserve_mutability: bool,
) -> Result<Value, String> {
    if self::branch(value)? != Some(branch) {
        return Err("borrowed sum payload does not match its branch".into());
    }
    let Some(reference) = value.as_reference() else {
        return Err("borrowed sum payload requires a reference".into());
    };
    let child = project(&reference, branch)?;
    let mutable = preserve_mutability && child.mutable;
    Ok(Value::from_reference(Rc::new(child.reborrow(mutable)?)))
}

pub(super) fn project(
    reference: &Rc<ReferenceValue>,
    branch: Branch,
) -> Result<ReferenceValue, String> {
    reference
        .project_native_step(branch.payload_step()?)?
        .ok_or_else(|| "borrowed sum has no native storage".into())
}
