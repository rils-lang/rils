use super::Type;
use std::fmt::{self, Write};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TypeNameKind {
    Builtin,
    Nominal,
    Trait,
    Parameter,
}

/// The same type spelling can be written as plain text or as linked editor text.
pub trait TypeWriter: Write {
    fn name(&mut self, name: &str, _kind: TypeNameKind) -> fmt::Result {
        self.write_str(name)
    }
}

impl TypeWriter for fmt::Formatter<'_> {}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.write_type(f)
    }
}

fn list(f: &mut impl TypeWriter, types: &[Type]) -> fmt::Result {
    for (index, ty) in types.iter().enumerate() {
        if index > 0 {
            f.write_str(", ")?;
        }
        ty.write_type(f)?;
    }
    Ok(())
}

fn arguments(f: &mut impl TypeWriter, types: &[Type]) -> fmt::Result {
    if !types.is_empty() {
        f.write_char('<')?;
        list(f, types)?;
        f.write_char('>')?;
    }
    Ok(())
}

impl Type {
    pub fn write_type(&self, f: &mut impl TypeWriter) -> fmt::Result {
        use TypeNameKind::*;
        match self {
            Self::Unit => f.name("()", Builtin),
            Self::Bool => f.name("bool", Builtin),
            Self::Integer(ty) => f.name(ty.name(), Builtin),
            Self::Float(ty) => f.name(ty.name(), Builtin),
            Self::IntegerVariable(_) | Self::IntegerInference(_) => f.write_str("{integer}"),
            Self::FloatVariable(_) | Self::FloatInference(_) => f.write_str("{f64}"),
            Self::Char => f.name("char", Builtin),
            Self::String => f.name("string", Builtin),
            Self::Str => f.name("str", Builtin),
            Self::Tuple(elements) => {
                f.write_char('(')?;
                list(f, elements)?;
                if elements.len() == 1 {
                    f.write_char(',')?;
                }
                f.write_char(')')
            }
            Self::Array { element, length } => {
                f.write_char('[')?;
                element.write_type(f)?;
                write!(f, "; {length}]")
            }
            Self::ArrayParameter { element, length } => {
                f.write_char('[')?;
                element.write_type(f)?;
                write!(f, "; {length}]")
            }
            Self::Slice(element) => {
                f.write_char('[')?;
                element.write_type(f)?;
                f.write_char(']')
            }
            Self::Reference { mutable, inner } => {
                f.write_str(if *mutable { "&mut " } else { "&" })?;
                inner.write_type(f)
            }
            Self::Function {
                parameters: None, ..
            } => f.write_str("function"),
            Self::Function {
                parameters: Some(parameters),
                return_type,
            } => {
                f.write_str("fn(")?;
                list(f, parameters)?;
                f.write_str(") -> ")?;
                return_type.write_type(f)
            }
            Self::Option(inner) => {
                f.name("Option", Builtin)?;
                f.write_char('<')?;
                inner.write_type(f)?;
                f.write_char('>')
            }
            Self::Result(ok, error) => {
                f.name("Result", Builtin)?;
                f.write_char('<')?;
                ok.write_type(f)?;
                f.write_str(", ")?;
                error.write_type(f)?;
                f.write_char('>')
            }
            Self::Named {
                name,
                arguments: args,
            } => {
                f.name(name, Nominal)?;
                arguments(f, args)
            }
            Self::ConstrainedTrait {
                name,
                arguments: args,
                bindings,
            } => {
                f.name(name, Trait)?;
                f.write_char('<')?;
                list(f, args)?;
                for (index, (assoc, ty)) in bindings.iter().enumerate() {
                    if !args.is_empty() || index > 0 {
                        f.write_str(", ")?;
                    }
                    f.write_str(assoc)?;
                    f.write_str(" = ")?;
                    ty.write_type(f)?;
                }
                f.write_char('>')
            }
            Self::Associated {
                base,
                trait_name,
                trait_arguments,
                name,
                arguments: args,
            } => {
                if let Some(trait_name) = trait_name {
                    f.write_char('<')?;
                    base.write_type(f)?;
                    f.write_str(" as ")?;
                    f.name(trait_name, Trait)?;
                    arguments(f, trait_arguments)?;
                    f.write_char('>')?;
                } else {
                    base.write_type(f)?;
                }
                write!(f, "::{name}")?;
                arguments(f, args)
            }
            Self::Variable(name) | Self::BoundVariable { name, .. } => f.name(name, Parameter),
            Self::ConstUsize(value) => write!(f, "{value}"),
            Self::Unknown => f.write_char('_'),
        }
    }
}
