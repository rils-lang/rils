//! Adapt runtime declarations to the same inline dependency graph as source analysis.
use std::collections::HashSet;

use rils_frontend::{
    ast::{EnumVariant, GenericParameter, NamedField},
    layout_dependencies::LayoutDeclarations,
    standard_library::{builtin_runtime_enum_declarations, builtin_runtime_struct_declarations},
};

use super::{EnumType, StructType};

pub(super) struct DeclarationErrors(Vec<(String, String)>);

impl DeclarationErrors {
    pub(super) fn collect<'a>(
        structs: impl IntoIterator<Item = &'a StructType>,
        enums: impl IntoIterator<Item = &'a EnumType>,
        verify_native_schema: bool,
    ) -> Self {
        let mut declarations = LayoutDeclarations::default();
        let mut fields = Vec::new();
        let mut names = HashSet::new();
        let mut errors = Self(Vec::new());
        for definition in structs {
            let name = &definition.name;
            if !names.insert(name) {
                errors.duplicate(name);
            }
            if let Some(native) = builtin_runtime_struct_declarations()
                .iter()
                .find(|d| d.name == name)
            {
                let matches = definition.opaque_native == native.opaque_native
                    && same_parameters(&definition.generic_parameters, &native.generic_parameters)
                    && same_fields(&definition.fields, &native.fields);
                if !matches && (verify_native_schema || definition.opaque_native) {
                    errors.native_mismatch(name);
                    continue;
                }
                // The generated contract includes private fields too. Do not
                // replace it with the public fields from the runtime type table.
                if matches {
                    continue;
                }
                // A resolved source scope may replace a prelude name with a
                // user record, such as `struct Box<T> { value: T }`. Its fields
                // determine size; a shared spelling never grants indirection.
            }
            if verify_native_schema
                && builtin_runtime_enum_declarations()
                    .iter()
                    .any(|d| d.name == name)
            {
                errors.native_mismatch(name);
                continue;
            }
            let members = definition
                .fields
                .iter()
                .map(|field| (field.name.clone(), &field.type_annotation))
                .collect::<Vec<_>>();
            declarations.define(
                name.clone(),
                parameter_names(&definition.generic_parameters),
                members.iter().map(|(_, ty)| (*ty).clone()).collect(),
            );
            fields.push((name, members));
        }
        for definition in enums {
            let name = &definition.name;
            if !names.insert(name) {
                errors.duplicate(name);
            }
            if let Some(native) = builtin_runtime_enum_declarations()
                .iter()
                .find(|d| d.name == name)
            {
                let matches =
                    same_parameters(&definition.generic_parameters, &native.generic_parameters)
                        && same_variants(&definition.variants, &native.variants);
                if !matches && verify_native_schema {
                    errors.native_mismatch(name);
                    continue;
                }
                if matches {
                    continue;
                }
            }
            if verify_native_schema
                && builtin_runtime_struct_declarations()
                    .iter()
                    .any(|d| d.name == name)
            {
                errors.native_mismatch(name);
                continue;
            }
            let members = definition
                .variants
                .iter()
                .flat_map(|variant| match variant {
                    EnumVariant::Unit { .. } => Vec::new(),
                    EnumVariant::Tuple { name, fields, .. } => fields
                        .iter()
                        .enumerate()
                        .map(|(index, ty)| (format!("{name}.{index}"), ty))
                        .collect(),
                    EnumVariant::Record { name, fields, .. } => fields
                        .iter()
                        .map(|field| (format!("{name}.{}", field.name), &field.type_annotation))
                        .collect(),
                })
                .collect::<Vec<_>>();
            declarations.define(
                name.clone(),
                parameter_names(&definition.generic_parameters),
                members.iter().map(|(_, ty)| (*ty).clone()).collect(),
            );
            fields.push((name, members));
        }
        let graph = declarations.dependencies();
        for (name, fields) in fields {
            for (label, ty) in fields {
                if graph.reaches(ty, name) {
                    errors.0.push((name.clone(), format!("recursive field `{name}.{label}` has infinite inline size; use `Box<T>` or another heap-backed container for indirection")));
                }
            }
        }
        errors
    }

    fn duplicate(&mut self, name: &str) {
        self.0.push((
            name.into(),
            format!("duplicate layout declaration `{name}`"),
        ));
    }

    fn native_mismatch(&mut self, name: &str) {
        self.0.push((
            name.into(),
            format!("layout declaration `{name}` does not match the standard library"),
        ));
    }

    pub(super) fn check(&self, name: &str) -> Result<(), String> {
        self.0
            .iter()
            .find(|(known, _)| known == name)
            .map_or(Ok(()), |(_, error)| Err(error.clone()))
    }

    pub(super) fn validate(self) -> Result<(), String> {
        self.0
            .into_iter()
            .next()
            .map_or(Ok(()), |(_, error)| Err(error))
    }
}

fn parameter_names(parameters: &[GenericParameter]) -> Vec<String> {
    parameters
        .iter()
        .map(|parameter| parameter.name.clone())
        .collect()
}

fn same_parameters(left: &[GenericParameter], right: &[GenericParameter]) -> bool {
    left.len() == right.len()
        && left.iter().zip(right).all(|(left, right)| {
            left.name == right.name
                && left.is_const == right.is_const
                && left.bounds == right.bounds
                && left.default == right.default
        })
}

fn same_fields(left: &[NamedField], right: &[NamedField]) -> bool {
    left.len() == right.len()
        && left.iter().zip(right).all(|(left, right)| {
            left.name == right.name && left.type_annotation == right.type_annotation
        })
}

fn same_variants(left: &[EnumVariant], right: &[EnumVariant]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .all(|(left, right)| match (left, right) {
                (EnumVariant::Unit { name: left, .. }, EnumVariant::Unit { name: right, .. }) => {
                    left == right
                }
                (
                    EnumVariant::Tuple {
                        name: left,
                        fields: left_fields,
                        ..
                    },
                    EnumVariant::Tuple {
                        name: right,
                        fields: right_fields,
                        ..
                    },
                ) => left == right && left_fields == right_fields,
                (
                    EnumVariant::Record {
                        name: left,
                        fields: left_fields,
                        ..
                    },
                    EnumVariant::Record {
                        name: right,
                        fields: right_fields,
                        ..
                    },
                ) => left == right && same_fields(left_fields, right_fields),
                _ => false,
            })
}
