//! Preserve declaration identity when moving an already native instance.

use std::{collections::HashMap, rc::Rc};

use rils_value::{DynamicLayout, DynamicValueRef};

use super::{NativeRecordCodec, Type};

impl NativeRecordCodec {
    pub(crate) fn resolve_layout(
        &self,
        ty: &Type,
        hosts: &[Rc<super::super::HostType>],
    ) -> Result<Rc<DynamicLayout>, String> {
        self.resolve_registered_layout(ty, hosts)
    }

    pub(crate) fn retain_layout_declarations(
        &mut self,
        source: &Self,
        layout: &DynamicLayout,
    ) -> Result<(), String> {
        let descriptor = source
            .declarations
            .borrow()
            .native_types
            .get(layout.rils_type())
            .cloned();
        if let Some(descriptor) = descriptor {
            self.register_native_type(descriptor)?;
        }
        // Zero-sized arrays and phantom arguments have types without physical fields.
        self.retain_type_declarations(source, layout.rils_type())?;
        if let Some(fields) = layout.record_fields() {
            for field in fields {
                self.retain_layout_declarations(source, field.layout())?;
            }
        }
        if let Some(item) = layout.array_item() {
            self.retain_layout_declarations(source, &item)?;
        }
        if let Some(item) = layout.option_item() {
            self.retain_layout_declarations(source, &item)?;
        }
        if let Some(variants) = layout.variant_alternatives() {
            for variant in variants {
                self.retain_layout_declarations(source, &variant)?;
            }
        }
        Ok(())
    }

    pub(crate) fn retain_view_declarations(
        &mut self,
        source: &Self,
        view: DynamicValueRef<'_>,
    ) -> Result<(), String> {
        self.retain_layout_declarations(source, view.layout()?.as_ref())?;
        let mut seen = std::collections::HashSet::new();
        view.any_leaf(&mut |leaf| {
            let layout = leaf.layout()?;
            if seen.insert(layout.rils_type().clone()) {
                self.retain_layout_declarations(source, &layout)?;
            }
            Ok(false)
        })?;
        Ok(())
    }

    /// Publish compatible declaration additions to this owner's shared context.
    /// Clones remain independent snapshots; readers observe a complete validated update.
    pub(crate) fn commit_view_declarations(
        &self,
        source: &Self,
        view: DynamicValueRef<'_>,
    ) -> Result<(), String> {
        let mut candidate = self.clone();
        candidate.retain_view_declarations(source, view)?;
        *self.declarations.borrow_mut() = candidate.declarations.into_inner();
        Ok(())
    }

    fn retain_type_declarations(&mut self, source: &Self, ty: &Type) -> Result<(), String> {
        // Retaining metadata only reads the source. Cloning its complete
        // declaration table for every visited type makes a scalar field as
        // expensive as the whole source environment.
        let source = source.declarations.borrow();
        let mut pending = vec![(ty.clone(), Vec::<String>::new())];
        while let Some((ty, mut ancestors)) = pending.pop() {
            if let Some(descriptor) = source.native_types.get(&ty) {
                self.register_native_type(descriptor.clone())?;
            }
            let mut children = Vec::new();
            match ty {
                Type::Named { name, arguments } => {
                    pending.extend(
                        arguments
                            .iter()
                            .cloned()
                            .map(|argument| (argument, ancestors.clone())),
                    );
                    // Generic instances on separate branches need their own
                    // substitutions. Only stop declaration cycles along this
                    // branch: recursive opaque children need no eager layout,
                    // and their type arguments may grow at every recurrence.
                    if ancestors.contains(&name) {
                        continue;
                    }
                    ancestors.push(name.clone());
                    let target = self.declarations.get_mut();
                    if (source.structs.contains_key(&name) && target.enums.contains_key(&name))
                        || (source.enums.contains_key(&name) && target.structs.contains_key(&name))
                    {
                        return Err(format!("conflicting native declaration for `{name}`"));
                    }
                    retain(
                        &mut target.structs,
                        &source.structs,
                        &name,
                        |left, right| {
                            Rc::ptr_eq(left, right)
                                || (declared_host_type(&left.name, &right.name)
                                    && super::super::record_layout::validate_layout_declarations(
                                        [left.as_ref()],
                                        [],
                                    )
                                    .is_ok()
                                    && super::super::record_layout::validate_layout_declarations(
                                        [right.as_ref()],
                                        [],
                                    )
                                    .is_ok())
                        },
                    )?;
                    retain(&mut target.enums, &source.enums, &name, |left, right| {
                        Rc::ptr_eq(left, right)
                            || matches!((&left.host_definition, &right.host_definition), (Some(left), Some(right)) if left == right)
                            || (declared_host_type(&left.name, &right.name)
                                && super::super::record_layout::validate_layout_declarations(
                                    [],
                                    [left.as_ref()],
                                )
                                .is_ok()
                                && super::super::record_layout::validate_layout_declarations(
                                    [],
                                    [right.as_ref()],
                                )
                                .is_ok())
                    })?;
                    if let Some(definition) = source.structs.get(&name) {
                        let substitutions = definition
                            .generic_parameters
                            .iter()
                            .zip(&arguments)
                            .map(|(parameter, argument)| (parameter.name.clone(), argument.clone()))
                            .collect::<HashMap<_, _>>();
                        children.extend(
                            definition
                                .fields
                                .iter()
                                .map(|field| field.type_annotation.substitute(&substitutions)),
                        );
                    }
                    if let Some(definition) = source.enums.get(&name) {
                        let substitutions = definition
                            .generic_parameters
                            .iter()
                            .zip(&arguments)
                            .map(|(parameter, argument)| (parameter.name.clone(), argument.clone()))
                            .collect::<HashMap<_, _>>();
                        for variant in &definition.variants {
                            match variant {
                                crate::ast::EnumVariant::Unit { .. } => {}
                                crate::ast::EnumVariant::Tuple { fields, .. } => children.extend(
                                    fields.iter().map(|field| field.substitute(&substitutions)),
                                ),
                                crate::ast::EnumVariant::Record { fields, .. } => {
                                    children.extend(fields.iter().map(|field| {
                                        field.type_annotation.substitute(&substitutions)
                                    }))
                                }
                            }
                        }
                    }
                }
                Type::Tuple(fields) => children.extend(fields),
                Type::Array { element, .. }
                | Type::ArrayParameter { element, .. }
                | Type::Slice(element)
                | Type::Option(element)
                | Type::Reference { inner: element, .. } => children.push(*element),
                Type::Result(ok, error) => {
                    children.push(*ok);
                    children.push(*error);
                }
                Type::Function {
                    parameters,
                    return_type,
                } => {
                    children.extend(parameters.into_iter().flatten());
                    children.push(*return_type);
                }
                _ => {}
            }
            pending.extend(children.into_iter().map(|child| (child, ancestors.clone())));
        }
        Ok(())
    }
}

/// Host-capability records have a declaration-owned identity across bytecode
/// loads. Both schemas must match that declaration; user types still require
/// their original identity, even when their names and fields happen to agree.
fn declared_host_type(left: &str, right: &str) -> bool {
    left == right
        && rils_builtins::builtin(left).is_some_and(|declaration| {
            matches!(declaration.backend, rils_builtins::BuiltinBackend::Host(_))
                && matches!(
                    declaration.kind,
                    rils_builtins::BuiltinKind::Struct | rils_builtins::BuiltinKind::Enum
                )
        })
}

fn retain<T>(
    target: &mut Rc<HashMap<String, Rc<T>>>,
    source: &HashMap<String, Rc<T>>,
    name: &str,
    same_declaration: impl FnOnce(&Rc<T>, &Rc<T>) -> bool,
) -> Result<(), String> {
    if let Some(declaration) = source.get(name) {
        if let Some(existing) = target.get(name) {
            return if same_declaration(existing, declaration) {
                Ok(())
            } else {
                Err(format!("conflicting native declaration for `{name}`"))
            };
        }
        Rc::make_mut(target).insert(name.to_owned(), declaration.clone());
    }
    Ok(())
}
