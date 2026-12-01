extern crate self as sequence_fixture;

pub use rils_syntax::Type;
use rils_value::{DynamicLayout, LayoutContext, LayoutSource};
use std::{cell::RefCell, rc::Rc};

#[path = "fixtures/multi_parameter_storage.rs"]
#[macro_use]
mod fixture;
pub use fixture::Reordered;

struct Declarations {
    calls: Rc<RefCell<Vec<Type>>>,
    reject: bool,
}
impl LayoutSource for Declarations {
    fn layout(&self, ty: &Type, context: &LayoutContext) -> Result<Rc<DynamicLayout>, String> {
        self.calls.borrow_mut().push(ty.clone());
        if self.reject {
            return Err("child layout rejected".into());
        }
        match ty {
            ty if ty == &Type::I32 => Ok(DynamicLayout::copy_of::<i32>(Type::I32)),
            Type::Bool => Ok(DynamicLayout::copy_of::<bool>(Type::Bool)),
            Type::Tuple(fields) => DynamicLayout::aggregate(
                ty.clone(),
                fields
                    .iter()
                    .enumerate()
                    .map(|(i, ty)| Ok((i.to_string(), context.resolve(ty)?)))
                    .collect::<Result<_, String>>()?,
            ),
            _ => Err(format!("unexpected type {ty}")),
        }
    }
}
fn context(reject: bool) -> (LayoutContext, Rc<RefCell<Vec<Type>>>) {
    let calls = Rc::new(RefCell::new(vec![]));
    (
        LayoutContext::new(Rc::new(Declarations {
            calls: calls.clone(),
            reject,
        })),
        calls,
    )
}

mod layout {
    use rils_stdlib_macros::decl_rils_layout;
    reordered_definition!(decl_rils_layout);
}

macro_rules! source {
    ($($tokens:tt)*) => {
        const SOURCE: &str = rils_stdlib_macros::decl_rils_source! { $($tokens)* };
    };
}
reordered_definition!(source);

#[test]
fn reordered_entry_layout_follows_declared_parameters_and_preserves_tuple_fields() {
    let ty = Type::Named {
        name: "Reordered".into(),
        arguments: vec![Type::I32, Type::Bool],
    };
    let (context, calls) = context(false);
    let value = layout::layout(&ty, &context).unwrap().unwrap();
    assert!(calls.borrow().is_empty());
    assert_eq!(value.rils_type(), &ty);
    let item = value.sequence_item().unwrap();
    assert_eq!(item.rils_type(), &Type::Tuple(vec![Type::Bool, Type::I32]));
    assert_eq!(
        *calls.borrow(),
        [
            Type::Tuple(vec![Type::Bool, Type::I32]),
            Type::Bool,
            Type::I32
        ]
    );
    assert_eq!(
        item.record_fields()
            .unwrap()
            .iter()
            .map(|field| (field.name(), field.layout().rils_type().clone()))
            .collect::<Vec<_>>(),
        vec![("0", Type::Bool), ("1", Type::I32)]
    );
    let values = Reordered::<i32, bool>::from(vec![(true, 7), (false, 9)]);
    assert_eq!(
        values.into_iter().collect::<Vec<_>>(),
        [(true, 7), (false, 9)]
    );
    let source = SOURCE.replace(' ', "");
    assert!(source.contains("pubstructReordered<A,B>"));
    assert!(source.contains("typeItem=(B,A)"));
    assert!(source.contains("typeIntoIter=Entries<A,B>"));
    assert!(!SOURCE.contains("S::IntoIter"));
    rils_syntax::parser::parse_builtin_declarations(rils_syntax::lex(SOURCE).unwrap()).unwrap();
}

#[test]
fn layout_resolution_checks_nominal_arity_and_propagates_child_failure() {
    for ty in [
        Type::Named {
            name: "Other".into(),
            arguments: vec![Type::I32, Type::Bool],
        },
        Type::Named {
            name: "Reordered".into(),
            arguments: vec![Type::I32],
        },
    ] {
        assert!(!layout::matches(&ty));
        assert!(layout::layout(&ty, &context(true).0).is_none());
    }
    let ty = Type::Named {
        name: "Reordered".into(),
        arguments: vec![Type::I32, Type::Bool],
    };
    let (context, calls) = context(true);
    let layout = layout::layout(&ty, &context).unwrap().unwrap();
    assert!(calls.borrow().is_empty());
    for _ in 0..2 {
        assert_eq!(
            layout.sequence_item().err().unwrap(),
            "child layout rejected"
        );
    }
    assert_eq!(*calls.borrow(), [Type::Tuple(vec![Type::Bool, Type::I32])]);
}
