//! Preserve declaration identity when moving an already native instance.

use std::{collections::HashMap, hash::Hash, rc::Rc};

use rils_value::{DynamicLayout, DynamicValueRef};

use super::{CodecDeclarations, NativeRecordCodec, Type};

impl CodecDeclarations {
    fn same_snapshot(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.structs, &other.structs)
            && Rc::ptr_eq(&self.enums, &other.enums)
            && Rc::ptr_eq(&self.native_types, &other.native_types)
    }
    /// Whether importing any reachable declaration from `source` would be a no-op.
    /// Check the opposite namespace too: a conflicting struct/enum must still be
    /// diagnosed if it is reachable. Unrelated declarations stay in their owner.
    fn covers(&self, source: &Self) -> bool {
        includes(&self.native_types, &source.native_types)
            && includes(&self.structs, &source.structs)
            && includes(&self.enums, &source.enums)
            && disjoint(&self.enums, &source.structs)
            && disjoint(&self.structs, &source.enums)
    }
}

fn includes<K: Hash + Eq, V>(
    target: &Rc<HashMap<K, Rc<V>>>,
    source: &Rc<HashMap<K, Rc<V>>>,
) -> bool {
    Rc::ptr_eq(target, source)
        || (source.len() <= target.len()
            && source.iter().all(|(key, value)| {
                target
                    .get(key)
                    .is_some_and(|stored| Rc::ptr_eq(stored, value))
            }))
}

fn disjoint<L, R>(left: &HashMap<String, L>, right: &HashMap<String, R>) -> bool {
    if left.len() < right.len() {
        left.keys().all(|name| !right.contains_key(name))
    } else {
        right.keys().all(|name| !left.contains_key(name))
    }
}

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
        if self.covers_declarations(source) {
            return Ok(());
        }
        self.retain_layout(source, layout)
    }

    pub(crate) fn covers_declarations(&self, source: &Self) -> bool {
        self.declarations
            .borrow()
            .covers(&source.declarations.borrow())
    }

    fn retain_layout(&mut self, source: &Self, layout: &DynamicLayout) -> Result<(), String> {
        // Zero-sized arrays and phantom arguments have types without physical fields.
        self.retain_type_declarations(source, layout.rils_type())?;
        if let Some(fields) = layout.record_fields() {
            for field in fields {
                self.retain_layout(source, field.layout())?;
            }
        }
        if let Some(item) = layout.array_item() {
            self.retain_layout(source, &item)?;
        }
        if let Some(item) = layout.option_item() {
            self.retain_layout(source, &item)?;
        }
        if let Some(variants) = layout.variant_alternatives() {
            for variant in variants {
                self.retain_layout(source, &variant)?;
            }
        }
        Ok(())
    }

    pub(crate) fn retain_view_declarations(
        &mut self,
        source: &Self,
        view: DynamicValueRef<'_>,
    ) -> Result<(), String> {
        let layout = view.layout()?;
        if self.covers_declarations(source) {
            return Ok(());
        }
        self.retain_layout(source, &layout)?;
        if !layout.has_sequence_children() || self.covers_declarations(source) {
            return Ok(());
        }
        view.visit_leaf_types(|ty| self.retain_type_declarations(source, ty))
    }

    /// Publish compatible declaration additions to this owner's shared context.
    /// Clones remain independent snapshots; readers observe a complete validated update.
    pub(crate) fn commit_view_declarations(
        &self,
        source: &Self,
        view: DynamicValueRef<'_>,
    ) -> Result<(), String> {
        if let Some(update) = self.prepare_view_declarations(source, view)? {
            update.publish(self)?;
        }
        Ok(())
    }

    /// Validate registrations against the destination before transferring ownership.
    /// A rejected write drops this private snapshot without changing the owner.
    pub(crate) fn prepare_view_declarations(
        &self,
        source: &Self,
        view: DynamicValueRef<'_>,
    ) -> Result<Option<DeclarationUpdate>, String> {
        if self.covers_declarations(source) {
            return Ok(None);
        }
        let before = self.declarations.borrow().clone();
        let mut candidate = self.clone();
        candidate.retain_view_declarations(source, view)?;
        let after = candidate.declarations.into_inner();
        Ok((!before.same_snapshot(&after)).then_some(DeclarationUpdate { before, after }))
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
                    self.declarations.get_mut().retain_nominal(&source, &name)?;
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

pub(crate) struct DeclarationUpdate {
    before: CodecDeclarations,
    after: CodecDeclarations,
}

impl DeclarationUpdate {
    pub(crate) fn publish(self, owner: &NativeRecordCodec) -> Result<(), String> {
        if owner.declarations.borrow().same_snapshot(&self.before) {
            *owner.declarations.borrow_mut() = self.after;
            return Ok(());
        }
        // A nested write can add declarations to the same owner. Only merge
        // this operation's additions, and validate them before publication.
        let mut merged = owner.clone();
        for (ty, descriptor) in self.after.native_types.iter() {
            if !self.before.native_types.contains_key(ty) {
                merged.register_native_type(descriptor.clone())?;
            }
        }
        let names = self
            .after
            .structs
            .keys()
            .filter(|name| !self.before.structs.contains_key(*name))
            .chain(
                self.after
                    .enums
                    .keys()
                    .filter(|name| !self.before.enums.contains_key(*name)),
            );
        for name in names {
            merged
                .declarations
                .get_mut()
                .retain_nominal(&self.after, name)?;
        }
        *owner.declarations.borrow_mut() = merged.declarations.into_inner();
        Ok(())
    }
}

impl CodecDeclarations {
    fn retain_nominal(&mut self, source: &Self, name: &str) -> Result<(), String> {
        use super::super::record_layout::validate_layout_declarations;
        if (source.structs.contains_key(name) && self.enums.contains_key(name))
            || (source.enums.contains_key(name) && self.structs.contains_key(name))
            || (source.enums.contains_key(name) && source.structs.contains_key(name))
        {
            return Err(format!("conflicting native declaration for `{name}`"));
        }
        retain(&mut self.structs, &source.structs, name, |left, right| {
            Rc::ptr_eq(left, right)
                || (declared_builtin_type(&left.name, &right.name)
                    && validate_layout_declarations([left.as_ref()], []).is_ok()
                    && validate_layout_declarations([right.as_ref()], []).is_ok())
        })?;
        retain(&mut self.enums, &source.enums, name, |left, right| {
            Rc::ptr_eq(left, right)
                || matches!((&left.host_definition, &right.host_definition), (Some(left), Some(right)) if left == right)
                || (declared_builtin_type(&left.name, &right.name)
                    && validate_layout_declarations([], [left.as_ref()]).is_ok()
                    && validate_layout_declarations([], [right.as_ref()]).is_ok())
        })
    }
}

/// Standard-library and host-capability records/enums have a declaration-owned
/// identity across bytecode loads. Both schemas must match that declaration;
/// user types still require their original identity, even when their names and
/// fields happen to agree.
fn declared_builtin_type(left: &str, right: &str) -> bool {
    left == right
        && rils_builtins::builtin(left).is_some_and(|declaration| {
            matches!(
                declaration.backend,
                rils_builtins::BuiltinBackend::Host(_) | rils_builtins::BuiltinBackend::Runtime
            ) && matches!(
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

#[cfg(test)]
#[path = "../../../tests/unit/declaration_update.rs"]
mod tests;
