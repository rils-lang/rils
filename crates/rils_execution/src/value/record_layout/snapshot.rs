//! Immutable layout schemas deliberately exclude methods and runtime environments.
use super::{DeclarationErrors, NativeLayoutSnapshot};
use crate::{
    Type,
    value::{EnumType, StructType, copy_policy::CopyPolicy},
};
use rils_frontend::{ast::EnumVariant, semantic::DeclarationTypeResolver};
use rils_value::{DynamicLayout, LayoutContext, LayoutSource};
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

#[derive(Clone)]
pub(super) struct Declarations {
    pub bound: HashMap<Type, Rc<DynamicLayout>>,
    pub errors: DeclarationErrors,
    pub definitions: Vec<StructDeclaration>,
    pub enums: Vec<EnumDeclaration>,
    pub native: NativeLayoutSnapshot,
}

#[derive(Clone)]
pub(super) enum CopyDeclaration {
    Fixed(bool),
    Declared(Rc<DeclarationTypeResolver>),
    Instances(HashSet<Type>),
}
impl CopyDeclaration {
    fn new(
        policy: &CopyPolicy,
        nominal: bool,
        name: &str,
        shared_resolvers: &mut Vec<(
            *const std::cell::RefCell<DeclarationTypeResolver>,
            Rc<DeclarationTypeResolver>,
        )>,
    ) -> Self {
        match policy {
            CopyPolicy::Nominal => Self::Fixed(nominal),
            CopyPolicy::Declared(declarations) => {
                let ptr = Rc::as_ptr(declarations);
                if let Some((_, shared)) = shared_resolvers.iter().find(|(p, _)| *p == ptr) {
                    if shared.declares_trait(name, "Copy") {
                        Self::Declared(Rc::clone(shared))
                    } else {
                        Self::Fixed(false)
                    }
                } else {
                    let borrowed = declarations.borrow();
                    if borrowed.declares_trait(name, "Copy") {
                        let shared = Rc::new(borrowed.clone());
                        shared_resolvers.push((ptr, Rc::clone(&shared)));
                        Self::Declared(shared)
                    } else {
                        Self::Fixed(false)
                    }
                }
            }
            CopyPolicy::Instances(instances) if instances.is_empty() => Self::Fixed(false),
            CopyPolicy::Instances(instances) => Self::Instances(instances.clone()),
        }
    }
    pub fn allows(&self, ty: &Type) -> bool {
        match self {
            Self::Fixed(value) => *value,
            Self::Declared(declarations) => declarations.implements_trait(ty, "Copy"),
            Self::Instances(instances) => instances.contains(ty),
        }
    }
}

#[derive(Clone)]
pub(super) struct StructDeclaration {
    pub name: String,
    pub parameters: Vec<Parameter>,
    pub fields: Vec<(String, Type)>,
    pub opaque: bool,
    pub copy: CopyDeclaration,
}
impl StructDeclaration {
    pub fn new(
        definition: &StructType,
        shared_resolvers: &mut Vec<(
            *const std::cell::RefCell<DeclarationTypeResolver>,
            Rc<DeclarationTypeResolver>,
        )>,
    ) -> Self {
        Self {
            name: definition.name.clone(),
            parameters: definition
                .generic_parameters
                .iter()
                .map(Parameter::from)
                .collect(),
            fields: definition
                .fields
                .iter()
                .map(|f| (field_name(f), f.type_annotation.clone()))
                .collect(),
            opaque: definition.opaque_native,
            copy: CopyDeclaration::new(
                &definition.copy_policy.borrow(),
                definition.implemented_traits.borrow().contains("Copy"),
                &definition.name,
                shared_resolvers,
            ),
        }
    }
}

fn field_name(field: &crate::ast::NamedField) -> String {
    field.name.clone()
}

#[derive(Clone, PartialEq)]
pub(super) enum Payload {
    Unit,
    Tuple(Vec<Type>),
    Record(Vec<(String, Type)>),
}
#[derive(Clone)]
pub(super) struct EnumDeclaration {
    pub name: String,
    pub parameters: Vec<Parameter>,
    pub variants: Vec<(String, Payload)>,
    pub copy: CopyDeclaration,
}
impl EnumDeclaration {
    pub fn new(
        definition: &EnumType,
        shared_resolvers: &mut Vec<(
            *const std::cell::RefCell<DeclarationTypeResolver>,
            Rc<DeclarationTypeResolver>,
        )>,
    ) -> Self {
        Self {
            name: definition.name.clone(),
            parameters: definition
                .generic_parameters
                .iter()
                .map(Parameter::from)
                .collect(),
            variants: definition
                .variants
                .iter()
                .map(|variant| match variant {
                    EnumVariant::Unit { name, .. } => (name.clone(), Payload::Unit),
                    EnumVariant::Tuple { name, fields, .. } => {
                        (name.clone(), Payload::Tuple(fields.clone()))
                    }
                    EnumVariant::Record { name, fields, .. } => (
                        name.clone(),
                        Payload::Record(
                            fields
                                .iter()
                                .map(|f| (f.name.clone(), f.type_annotation.clone()))
                                .collect(),
                        ),
                    ),
                })
                .collect(),
            copy: CopyDeclaration::new(
                &definition.copy_policy.borrow(),
                definition.implemented_traits.borrow().contains("Copy"),
                &definition.name,
                shared_resolvers,
            ),
        }
    }
}

impl LayoutSource for Declarations {
    fn layout(&self, ty: &Type, context: &LayoutContext) -> Result<Rc<DynamicLayout>, String> {
        if let Type::Named { name, .. } = ty {
            self.errors.check(name)?;
        }
        if let Some(layout) = self.bound.get(ty) {
            return Ok(layout.clone());
        }
        if let Type::Named { name, arguments } = ty
            && (self
                .definitions
                .iter()
                .any(|d| d.name == *name && !d.opaque)
                || self.enums.iter().any(|d| d.name == *name))
        {
            return self.named(ty, name, arguments, context);
        }
        if let Some(layout) = fixed_layout(ty) {
            return Ok(layout);
        }
        if let Some(result) = rils_stdlib::native::registry().layout(ty, context) {
            return result;
        }
        if let Some(result) = self.native.layout(ty, context) {
            return result;
        }
        match ty {
            Type::Unit => Ok(DynamicLayout::copy_of::<()>(Type::Unit)),
            Type::Bool => Ok(DynamicLayout::copy_of::<bool>(Type::Bool)),
            Type::Char => Ok(DynamicLayout::copy_of::<char>(Type::Char)),
            Type::Option(item) => DynamicLayout::option(context.resolve(item)?),
            Type::Result(ok, error) => DynamicLayout::variant(
                ty.clone(),
                vec![context.resolve(ok)?, context.resolve(error)?],
            ),
            Type::Tuple(elements) => tuple(elements.clone(), context),
            Type::Array { element, length } => {
                DynamicLayout::array(context.resolve(element)?, *length)
            }
            Type::Named { name, arguments } => self.named(ty, name, arguments, context),
            _ => Err(format!("no native layout is registered for {ty}")),
        }
    }

    fn equivalent(&self, other: &dyn LayoutSource, ty: &Type) -> bool {
        (other as &dyn std::any::Any)
            .downcast_ref::<Self>()
            .is_some_and(|other| super::contracts::equivalent(self, other, ty))
    }
}

impl Declarations {
    pub(super) fn ignores_native_registration(&self, ty: &Type) -> bool {
        matches!(ty, Type::Named { name, .. } if self.definitions.iter().any(|d| d.name == *name && !d.opaque) || self.enums.iter().any(|d| d.name == *name))
            || fixed_layout(ty).is_some()
            || rils_stdlib::native::registry().has_layout(ty)
    }

    fn named(
        &self,
        ty: &Type,
        name: &str,
        arguments: &[Type],
        context: &LayoutContext,
    ) -> Result<Rc<DynamicLayout>, String> {
        if let Some(definition) = self.definitions.iter().find(|d| d.name == name) {
            let substitutions = substitutions(name, &definition.parameters, arguments)?;
            let fields = definition
                .fields
                .iter()
                .map(|(field, ty)| {
                    context
                        .resolve(&ty.substitute(&substitutions))
                        .map(|layout| (field.clone(), layout))
                        .map_err(|error| format!("cannot lay out field `{name}.{field}`: {error}"))
                })
                .collect::<Result<_, _>>()?;
            return DynamicLayout::record_with_copy(ty.clone(), fields, definition.copy.allows(ty));
        }
        let definition = self
            .enums
            .iter()
            .find(|d| d.name == name)
            .ok_or_else(|| format!("no user struct or enum declaration for {ty}"))?;
        let substitutions = substitutions(name, &definition.parameters, arguments)?;
        let variants = definition
            .variants
            .iter()
            .map(|(variant, payload)| {
                let payload = match payload {
                    Payload::Unit => DynamicLayout::copy_of::<()>(Type::Unit),
                    Payload::Tuple(fields) => tuple(
                        fields
                            .iter()
                            .map(|ty| ty.substitute(&substitutions))
                            .collect(),
                        context,
                    )?,
                    Payload::Record(fields) => DynamicLayout::record(
                        Type::Named {
                            name: format!("{name}::{variant}"),
                            arguments: arguments.to_vec(),
                        },
                        fields
                            .iter()
                            .map(|(field, ty)| {
                                Ok((
                                    field.clone(),
                                    context.resolve(&ty.substitute(&substitutions))?,
                                ))
                            })
                            .collect::<Result<_, String>>()?,
                    )?,
                };
                Ok((variant.clone(), payload))
            })
            .collect::<Result<_, String>>()?;
        DynamicLayout::named_variant_with_copy(ty.clone(), variants, definition.copy.allows(ty))
    }
}

#[derive(Clone, PartialEq)]
pub(super) struct Parameter {
    name: String,
    constant: bool,
    bounds: Vec<Type>,
    default: Option<Type>,
}
impl From<&rils_frontend::ast::GenericParameter> for Parameter {
    fn from(parameter: &rils_frontend::ast::GenericParameter) -> Self {
        Self {
            name: parameter.name.clone(),
            constant: parameter.is_const,
            bounds: parameter.bounds.clone(),
            default: parameter.default.clone(),
        }
    }
}

fn substitutions(
    name: &str,
    parameters: &[Parameter],
    arguments: &[Type],
) -> Result<HashMap<String, Type>, String> {
    if parameters.len() != arguments.len() {
        return Err(format!(
            "type `{name}` requires {} type arguments, found {}",
            parameters.len(),
            arguments.len()
        ));
    }
    Ok(parameters
        .iter()
        .map(|parameter| parameter.name.clone())
        .zip(arguments.iter().cloned())
        .collect())
}
fn tuple(types: Vec<Type>, context: &LayoutContext) -> Result<Rc<DynamicLayout>, String> {
    let fields = types
        .iter()
        .enumerate()
        .map(|(i, ty)| Ok((i.to_string(), context.resolve(ty)?)))
        .collect::<Result<_, String>>()?;
    DynamicLayout::aggregate(Type::Tuple(types), fields)
}

pub(crate) fn fixed_layout(ty: &Type) -> Option<Rc<DynamicLayout>> {
    crate::value::runtime_layouts::layout(ty)
        .or_else(|| crate::value::native_layouts::integer::layout(ty))
        .or_else(|| crate::value::native_layouts::float::layout(ty))
        .or_else(|| (ty == &Type::String).then(crate::value::native_layouts::string::layout))
}
