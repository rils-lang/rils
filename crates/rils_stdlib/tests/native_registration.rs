use rils_stdlib::{Type, native};
use rils_value::{DynamicLayout, DynamicValue};

#[test]
fn native_registry_collects_vec_and_string_definitions() {
    let registry = native::registry();
    let ty = Type::Named {
        name: "Vec".into(),
        arguments: vec![Type::String],
    };
    let layout = registry.layout(&ty, &context()).unwrap().unwrap();
    assert_eq!(layout.rils_type(), &ty);

    let item = DynamicValue::from_rust(
        layout.sequence_item().unwrap().clone(),
        rils_stdlib::stdlib::string::String::from("native"),
    )
    .unwrap();
    let cloned = registry.clone_borrowed_element(&item).unwrap();
    assert_eq!(
        cloned
            .with::<rils_stdlib::stdlib::string::String, _>(|text| text.as_str().len())
            .unwrap(),
        6
    );
}

#[test]
fn collection_layouts_are_registered_from_stdlib_definitions() {
    let registry = native::registry();
    for (name, arguments) in [
        ("Vec", vec![Type::I32]),
        ("VecDeque", vec![Type::I32]),
        ("BinaryHeap", vec![Type::I32]),
        ("HashSet", vec![Type::I32]),
        ("BTreeSet", vec![Type::I32]),
        ("HashMap", vec![Type::I32, Type::String]),
        ("BTreeMap", vec![Type::I32, Type::String]),
    ] {
        let ty = Type::Named {
            name: name.into(),
            arguments,
        };
        let layout = registry
            .layout(&ty, &context())
            .unwrap_or_else(|| panic!("{name} has no stdlib layout"))
            .unwrap();
        assert_eq!(layout.rils_type(), &ty);
        let item = layout.sequence_item().unwrap();
        if name.ends_with("Map") {
            assert_eq!(item.record_fields().unwrap().len(), 2);
        } else {
            assert_eq!(item.rils_type(), &Type::I32);
        }
    }
}

#[test]
fn opaque_layouts_are_registered_without_resolving_recursive_children() {
    for name in ["Box", "Rc", "Weak", "Cell", "RefCell"] {
        let ty = Type::Named {
            name: name.into(),
            arguments: vec![Type::named("RecursiveNode")],
        };
        let layout = native::registry()
            .layout(&ty, &context())
            .unwrap_or_else(|| panic!("{name} layout is registered"))
            .unwrap();
        assert_eq!(layout.rils_type(), &ty);
        match name {
            "Box" => {
                assert!(layout.is_rust_type::<rils_stdlib::stdlib::basic::Box<DynamicValue, rils_value::DynamicSlot>>())
            }
            "Rc" => assert!(layout.is_rust_type::<rils_stdlib::stdlib::rc::Rc<DynamicValue>>()),
            "Weak" => assert!(layout.is_rust_type::<rils_stdlib::stdlib::rc::Weak<DynamicValue>>()),
            "Cell" => assert!(layout.is_rust_type::<rils_stdlib::stdlib::cell::Cell<DynamicValue, rils_value::DynamicSlot>>()),
            "RefCell" => assert!(layout.is_rust_type::<rils_stdlib::stdlib::cell::RefCell<DynamicValue, rils_value::DynamicSlot>>()),
            _ => unreachable!(),
        }
    }
}

fn context() -> rils_value::LayoutContext {
    struct Source;
    impl rils_value::LayoutSource for Source {
        fn layout(
            &self,
            ty: &Type,
            context: &rils_value::LayoutContext,
        ) -> Result<std::rc::Rc<DynamicLayout>, String> {
            match ty {
                ty if ty == &Type::I32 => Ok(DynamicLayout::copy_of::<i32>(Type::I32)),
                Type::String => Ok(DynamicLayout::of::<rils_stdlib::stdlib::string::String>(
                    Type::String,
                )),
                Type::Tuple(fields) => DynamicLayout::aggregate(
                    ty.clone(),
                    fields
                        .iter()
                        .enumerate()
                        .map(|(i, ty)| Ok((i.to_string(), context.resolve(ty)?)))
                        .collect::<Result<_, String>>()?,
                ),
                _ => panic!("unexpected eager child {ty}"),
            }
        }
    }
    rils_value::LayoutContext::new(std::rc::Rc::new(Source))
}
