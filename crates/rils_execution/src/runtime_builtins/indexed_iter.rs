use std::rc::Rc;

use crate::{
    types::Type,
    value::{
        BorrowedIndexedIteratorValue, BorrowedIteratorProjection, IndexedIteratorStorage, Value,
    },
};
use rils_builtins::{BuiltinDeclaration, TypePattern};
use rils_stdlib::storage::EntrySchema;

pub(super) fn borrow(
    arguments: &[Value],
    schema: &EntrySchema,
    method: &str,
    item_pattern: TypePattern,
) -> Result<BorrowedIndexedIteratorValue, String> {
    let Some(receiver) = arguments.first().and_then(Value::as_reference) else {
        return Err("indexed iterator method requires a borrowed receiver".into());
    };
    let native = crate::value::native_receiver::NativeReceiver::from_value(&arguments[0])?;
    let codec = native
        .as_ref()
        .map(|object| object.codec())
        .unwrap_or_default();
    let object = native
        .as_ref()
        .ok_or("iter receiver is not a native indexed sequence")?;
    let layout = object.descriptor().layout();
    let (owner_type, type_arguments) = schema.receiver(layout)?;
    let declaration =
        rils_builtins::builtin(schema.owner).ok_or("iterator owner has no shared declaration")?;
    let projection = projection(item_pattern, declaration, &type_arguments, schema)?;
    let requires_mut = projection.contains_mutable();
    if requires_mut && !receiver.mutable {
        return Err("mutable iterator requires a mutable reference".into());
    }
    let Some(Type::Function { return_type, .. }) =
        rils_frontend::standard_library::builtin_member_type(&owner_type, method)
    else {
        return Err("iterator method has no resolved signature".into());
    };
    if rils_frontend::standard_library::builtin_iterator_item_type(&return_type)
        != Some(projection.item_type())
    {
        return Err("borrowed iterator projection does not match its declared item".into());
    }
    let window = receiver.projection_referent()?.slice_window();
    let (storage, length, element_type) = if let Some(object) = &native
        && let Type::Array { element, length } = object.descriptor().layout().rils_type()
    {
        object.with(|view| {
            if view.is_partially_moved()? {
                return Err("cannot iterate a partially moved array".into());
            }
            Ok::<_, String>(())
        })??;
        let iter_len = window.map_or(*length, |(start, end)| end - start);
        (
            IndexedIteratorStorage::NativeArray {
                expected_len: *length,
            },
            iter_len,
            element.as_ref().clone(),
        )
    } else if let Some(object) = native
        && object.descriptor().layout().is_sequence()
    {
        let element_type = object
            .descriptor()
            .layout()
            .sequence_item()
            .expect("checked sequence")
            .rils_type()
            .clone();
        let (length, ledger) = object
            .with(|view| Ok::<_, String>((view.sequence_len()?, view.sequence_borrows()?)))??;
        let lease = if requires_mut {
            ledger.begin_mut_iteration()?
        } else {
            ledger.begin_iteration()?
        };
        let iter_len = window.map_or(length, |(start, end)| end - start);
        (
            IndexedIteratorStorage::Native {
                ledger,
                _lease: lease,
            },
            iter_len,
            element_type,
        )
    } else {
        return Err("iter receiver is not a native indexed sequence".into());
    };
    BorrowedIndexedIteratorValue::new(
        receiver.clone(),
        storage,
        length,
        element_type,
        projection,
        *return_type,
        Rc::new(codec),
    )
}

fn projection(
    pattern: TypePattern,
    owner: &BuiltinDeclaration,
    arguments: &[Type],
    schema: &EntrySchema,
) -> Result<BorrowedIteratorProjection, String> {
    match pattern {
        TypePattern::Reference { mutable, inner } => {
            let (TypePattern::Generic(name) | TypePattern::BoundGeneric { name, .. }) = inner
            else {
                return Err(
                    "borrowed iterator reference must name a declared type parameter".into(),
                );
            };
            let index = owner
                .type_parameters
                .iter()
                .position(|parameter| parameter == name)
                .ok_or("borrowed iterator references an unknown type parameter")?;
            let inner = arguments
                .get(index)
                .ok_or("borrowed iterator has incomplete type arguments")?
                .clone();
            let path = schema
                .parameter_path(index)?
                .into_iter()
                .map(|step| {
                    if let rils_value::DynamicPathStep::Field(index) = step {
                        Ok(index)
                    } else {
                        Err("borrowed iterator requires a structural field projection".to_owned())
                    }
                })
                .collect::<Result<Vec<_>, _>>()?;
            Ok(BorrowedIteratorProjection::Reference {
                mutable,
                path,
                inner,
            })
        }
        TypePattern::Tuple(fields) => fields
            .iter()
            .map(|field| projection(*field, owner, arguments, schema))
            .collect::<Result<Vec<_>, _>>()
            .map(BorrowedIteratorProjection::Tuple),
        _ => Err("borrowed iterator item must contain references or tuples".into()),
    }
}

#[cfg(test)]
#[path = "../../tests/unit/borrowed_projection.rs"]
mod tests;
