//! Bind a member expression to the parent layout before projecting its storage.
use super::{place::Place, *};
use rils_execution::value::native_instance::NativeInstancePlace;
use rils_frontend::{ExprId, semantic::ResolvedField};
use rils_value::{DynamicLayout, DynamicPathStep};

pub(super) struct FieldAccess<'a> {
    pub name: &'a str,
    site: Option<ExprId>,
    pub declared: Option<ResolvedField>,
}

impl Interpreter {
    pub(super) fn field_access<'a>(&self, expression: &Expr, name: &'a str) -> FieldAccess<'a> {
        let site = self
            .semantic_expression_ids
            .as_ref()
            .and_then(|ids| ids.get(expression));
        let declared = site
            .and_then(|id| self.typeck_results.as_ref()?.resolved_field(id))
            .cloned();
        FieldAccess {
            name,
            site,
            declared,
        }
    }

    pub(super) fn field_index(
        &self,
        field: &FieldAccess<'_>,
        layout: &DynamicLayout,
    ) -> Result<Option<usize>, String> {
        if let Some(binding) = &field.declared {
            if !matches!(layout.rils_type(), Type::Named { name, .. } if name == binding.owner.name())
                || layout
                    .record_fields()
                    .and_then(|fields| fields.get(binding.index))
                    .is_none_or(|slot| slot.name() != field.name)
            {
                return Err(format!(
                    "field `{}::{}` does not match the layout of {}",
                    binding.owner.name(),
                    field.name,
                    layout.rils_type()
                ));
            }
            return Ok(Some(binding.index));
        }
        Ok(match field.site {
            Some(id) if layout.record_fields().is_some() => self
                .field_lookups
                .borrow_mut()
                .entry(id)
                .or_default()
                .index(layout, field.name),
            _ => layout.record_field_index(field.name),
        })
    }

    pub(super) fn project_field(
        &self,
        owner: Place,
        field: &FieldAccess<'_>,
        environment: &EnvironmentRef,
        span: Span,
    ) -> Result<Place, RuntimeError> {
        if let Some(place) = owner.native_owner(span)? {
            return Ok(Place::NativeField {
                indexed: false,
                place: self
                    .native_field(&place, field)
                    .map_err(|e| RuntimeError::new(e, span))?,
                name: field.name.to_owned(),
                owner: owner.description(),
                mutable: owner.is_mutable(),
                source: owner.native_source(),
            });
        }
        self.field_reference(owner, field, environment, span)
    }

    pub(super) fn read_field(
        &self,
        owner: Place,
        field: &FieldAccess<'_>,
        environment: &EnvironmentRef,
        span: Span,
    ) -> Result<Value, RuntimeError> {
        if let Some(place) = owner.native_owner(span)? {
            return self
                .native_field(&place, field)
                .and_then(|field| field.take())
                .map_err(|e| RuntimeError::new(e, span));
        }
        self.field_reference(owner, field, environment, span)?
            .read(span)
    }

    fn native_field(
        &self,
        place: &NativeInstancePlace,
        field: &FieldAccess<'_>,
    ) -> Result<NativeInstancePlace, String> {
        place.project_with_layout(|layout| {
            self.required_field_index(field, layout)
                .map(DynamicPathStep::Field)
        })
    }

    fn required_field_index(
        &self,
        field: &FieldAccess<'_>,
        layout: &DynamicLayout,
    ) -> Result<usize, String> {
        self.field_index(field, layout)?
            .ok_or_else(|| format!("{} has no field `{}`", layout.rils_type(), field.name))
    }

    fn field_reference(
        &self,
        owner: Place,
        field: &FieldAccess<'_>,
        environment: &EnvironmentRef,
        span: Span,
    ) -> Result<Place, RuntimeError> {
        let error = |message| RuntimeError::new(message, span);
        let guard = owner.projection_guard(span)?;
        if let Some(reference) = &guard
            && let Some(projected) = reference
                .project_native_field_with(|layout| self.field_index(field, layout))
                .map_err(error)?
        {
            return Ok(Place::Reference {
                reference: Rc::new(projected),
            });
        }
        let value = owner.projection_receiver(span)?;
        if let Value::Dynamic(object) = value {
            let index = self
                .required_field_index(field, object.descriptor().layout())
                .map_err(error)?;
            let (structs, enums) = environment.borrow().visible_type_definitions();
            let reference = ReferenceValue::new_dynamic_field(
                object,
                index,
                owner.is_mutable(),
                guard,
                structs,
                enums,
            )
            .map_err(error)?;
            return Ok(Place::Reference {
                reference: Rc::new(reference),
            });
        }
        Err(RuntimeError::new(
            format!("{} has no field `{}`", value.type_name(), field.name),
            span,
        ))
    }
}
