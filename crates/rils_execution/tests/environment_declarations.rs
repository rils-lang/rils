use rils_execution::{
    environment::Environment,
    value::{Declaration, ModuleValue, StructType},
};
use std::rc::Rc;

fn declaration(name: String) -> Rc<StructType> {
    Rc::new(StructType {
        name,
        opaque_native: false,
        generic_parameters: Vec::new(),
        fields: Vec::new(),
        field_indices: Default::default(),
        methods: Default::default(),
        trait_methods: Default::default(),
        copy_policy: Default::default(),
        trait_instances: Default::default(),
        implemented_traits: Default::default(),
        associated_types: Default::default(),
    })
}

#[test]
fn declarations_have_module_identity_without_introducing_lexical_bindings() {
    let root = Environment::global();
    let left = Environment::named_module_child(root.clone(), "left");
    let right = Environment::named_module_child(root.clone(), "right");
    for module in [&left, &right] {
        let name = module.borrow().qualified_type_name("Item");
        module.borrow_mut().define(
            "Item",
            Declaration::StructType(declaration(name)),
            false,
            None,
        );
    }
    assert_eq!(root.borrow().visible_type_definitions().0.len(), 2);
    assert!(root.borrow().slot("Item").is_none());
    for name in ["left::Item", "right::Item"] {
        let Some(Declaration::StructType(value)) = root.borrow().get_declaration(name) else {
            panic!("missing {name}")
        };
        assert_eq!(value.name, name);
    }
    let scope = Environment::child(left);
    assert_eq!(scope.borrow().qualified_type_name("Local"), "left::Local");
}

#[test]
fn aliases_deduplicate_declarations_and_registry_retains_module_metadata() {
    let root = Environment::global();
    let module = Environment::named_module_child(root.clone(), "model");
    let value = declaration("model::Item".into());
    let weak = Rc::downgrade(&value);
    module
        .borrow_mut()
        .define("Item", Declaration::StructType(value.clone()), false, None);
    module
        .borrow_mut()
        .define("ImportedItem", Declaration::StructType(value), false, None);
    assert_eq!(root.borrow().visible_type_definitions().0.len(), 1);
    assert_eq!(
        weak.strong_count(),
        3,
        "two bindings and the shared declaration registry retain the declaration"
    );
    drop(module);
    assert!(weak.upgrade().is_some());
    assert_eq!(root.borrow().visible_type_definitions().0.len(), 1);
    assert!(matches!(
        root.borrow().get_declaration("model::Item"),
        Some(Declaration::StructType(_))
    ));
    assert!(root.borrow().get("model::Item").is_none());
    drop(root);
    assert!(weak.upgrade().is_none());
}

#[test]
fn canonical_modules_use_active_scopes_without_capturing_local_or_parent_names() {
    let root = Environment::global();
    let outer = Environment::named_module_child(root.clone(), "outer");
    let current = Environment::named_module_child(outer.clone(), "current");
    let local = Environment::child(current.clone());
    let sibling = Environment::named_module_child(outer.clone(), "sibling");
    let unrelated = Environment::named_module_child(root.clone(), "unrelated");
    for (owner, name, members) in [
        (&outer, "sibling", &sibling),
        (&root, "unrelated", &unrelated),
        (&local, "sibling", &unrelated),
    ] {
        owner.borrow_mut().define(
            name,
            Declaration::Module(Rc::new(ModuleValue {
                name: name.into(),
                members: members.clone(),
                public: Default::default(),
            })),
            false,
            None,
        );
    }
    // `outer` and `current` are still being initialized, so neither has been
    // published in its parent; only completed sibling modules are registered.
    for (path, expected) in [
        (vec![], &root),
        (vec!["outer"], &outer),
        (vec!["outer", "current"], &current),
        (vec!["outer", "sibling"], &sibling),
        (vec!["unrelated"], &unrelated),
    ] {
        let path = path.into_iter().map(str::to_owned).collect::<Vec<_>>();
        let found = Environment::resolve_module_environment(&local, &path).unwrap();
        assert!(Rc::ptr_eq(&found, expected), "{path:?}");
    }
    for path in [["outer", "unrelated"], ["missing", "sibling"]] {
        let path = path.map(str::to_owned);
        assert!(Environment::resolve_module_environment(&local, &path).is_none());
    }
}
