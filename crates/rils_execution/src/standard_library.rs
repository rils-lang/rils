use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
};

use crate::{
    ast::{EnumVariant, NamedField},
    environment::{Environment, EnvironmentRef},
    source::Span,
    types::Type,
    value::{EnumType, HostFunction, ModuleValue, StructType, Value, storage::TypedStorageContext},
};

#[doc(hidden)]
pub fn install(
    environment: &EnvironmentRef,
    std_module: &Rc<ModuleValue>,
    io_module: &Rc<ModuleValue>,
) {
    let error_kind_declaration = rils_builtins::builtin("std::io::ErrorKind")
        .expect("std::io::ErrorKind is declared in rils_builtins");
    let error_kind = Rc::new(EnumType {
        host_definition: None,
        name: "std::io::ErrorKind".into(),
        generic_parameters: Vec::new(),
        variants: error_kind_declaration
            .members
            .iter()
            .filter(|member| member.kind == rils_builtins::BuiltinMemberKind::Variant)
            .map(|member| EnumVariant::Unit {
                name: member.name.into(),
                span: Span::default(),
            })
            .collect(),
        methods: RefCell::new(HashMap::new()),
        trait_methods: RefCell::new(HashMap::new()),
        copy_policy: Default::default(),
        trait_instances: Default::default(),
        implemented_traits: RefCell::new(HashSet::new()),
        associated_types: RefCell::new(HashMap::new()),
    });
    let error_declaration = rils_builtins::builtin("std::io::Error")
        .expect("std::io::Error is declared in rils_builtins");
    let error = Rc::new(StructType {
        field_indices: Default::default(),
        name: "std::io::Error".into(),
        opaque_native: error_declaration.opaque_native,
        generic_parameters: Vec::new(),
        fields: error_declaration
            .members
            .iter()
            .filter(|member| member.kind == rils_builtins::BuiltinMemberKind::Field)
            .map(|member| NamedField {
                name: member.name.into(),
                type_annotation: rils_frontend::standard_library::resolve_type_pattern(
                    member.value_type.expect("built-in fields have a type"),
                ),
                span: Span::default(),
            })
            .collect(),
        methods: RefCell::new(HashMap::new()),
        trait_methods: RefCell::new(HashMap::new()),
        copy_policy: Default::default(),
        trait_instances: Default::default(),
        implemented_traits: RefCell::new(HashSet::new()),
        associated_types: RefCell::new(HashMap::new()),
    });

    publish(
        io_module,
        "ErrorKind",
        crate::value::Declaration::EnumType(error_kind.clone()),
    );
    publish(
        io_module,
        "Error",
        crate::value::Declaration::StructType(error.clone()),
    );
    install_io_functions(io_module, error.clone(), error_kind.clone());

    let fs_module = Rc::new(ModuleValue {
        name: "fs".into(),
        members: Environment::module_child(environment.clone()),
        public: RefCell::new(HashSet::new()),
    });
    install_fs_functions(&fs_module, error, error_kind);
    publish(
        std_module,
        "fs",
        crate::value::Declaration::Module(fs_module),
    );
}

fn install_io_functions(module: &Rc<ModuleValue>, error: Rc<StructType>, error_kind: Rc<EnumType>) {
    use rils_stdlib::stdlib::io as native;

    publish(
        module,
        "read_line",
        host_function("std::io::read_line", 0, 0, {
            let error = error.clone();
            let error_kind = error_kind.clone();
            move |_| match native_result(native::read_line()) {
                Ok(line) => Ok(result_ok(
                    &error,
                    &error_kind,
                    Value::from(crate::value::native_string(std::string::String::from(line))),
                    Type::String,
                )),
                Err(source) => Ok(result_error(
                    &error,
                    &error_kind,
                    source,
                    None,
                    Type::String,
                )),
            }
        }),
    );
    publish(
        module,
        "write",
        host_function("std::io::write", 1, 1, {
            let error = error.clone();
            let error_kind = error_kind.clone();
            move |arguments| match native_result(native::write(arguments[0].to_string())) {
                Ok(()) => Ok(result_ok(
                    &error,
                    &error_kind,
                    Value::from(crate::value::native_unit()),
                    Type::Unit,
                )),
                Err(source) => Ok(result_error(&error, &error_kind, source, None, Type::Unit)),
            }
        }),
    );
    publish(
        module,
        "write_line",
        host_function("std::io::write_line", 1, 1, {
            let error = error.clone();
            let error_kind = error_kind.clone();
            move |arguments| match native_result(native::write_line(arguments[0].to_string())) {
                Ok(()) => Ok(result_ok(
                    &error,
                    &error_kind,
                    Value::from(crate::value::native_unit()),
                    Type::Unit,
                )),
                Err(source) => Ok(result_error(&error, &error_kind, source, None, Type::Unit)),
            }
        }),
    );
    publish(
        module,
        "flush",
        host_function("std::io::flush", 0, 0, move |_| {
            match native_result(native::flush()) {
                Ok(()) => Ok(result_ok(
                    &error,
                    &error_kind,
                    Value::from(crate::value::native_unit()),
                    Type::Unit,
                )),
                Err(source) => Ok(result_error(&error, &error_kind, source, None, Type::Unit)),
            }
        }),
    );
}

fn install_fs_functions(module: &Rc<ModuleValue>, error: Rc<StructType>, error_kind: Rc<EnumType>) {
    use rils_stdlib::stdlib::fs as native;

    publish(
        module,
        "read_to_string",
        fs_function(
            "read_to_string",
            Type::String,
            error.clone(),
            error_kind.clone(),
            |path| {
                native_result(native::read_to_string(path_text(path))).map(|text| {
                    Value::from(crate::value::native_string(std::string::String::from(text)))
                })
            },
        ),
    );
    publish(
        module,
        "write",
        fs_text_function("write", error.clone(), error_kind.clone(), |path, text| {
            native_result(native::write(path_text(path), text.to_owned().into()))
        }),
    );
    publish(
        module,
        "append",
        fs_text_function("append", error.clone(), error_kind.clone(), |path, text| {
            native_result(native::append(path_text(path), text.to_owned().into()))
        }),
    );
    publish(
        module,
        "try_exists",
        fs_function(
            "try_exists",
            Type::Bool,
            error.clone(),
            error_kind.clone(),
            |path| {
                native_result(native::try_exists(path_text(path)))
                    .map(|value| Value::from(crate::value::native_bool(value)))
            },
        ),
    );
    publish(
        module,
        "create_dir_all",
        fs_unit_function(
            "create_dir_all",
            error.clone(),
            error_kind.clone(),
            |path| native_result(native::create_dir_all(path_text(path))),
        ),
    );
    publish(
        module,
        "remove_file",
        fs_unit_function("remove_file", error.clone(), error_kind.clone(), |path| {
            native_result(native::remove_file(path_text(path)))
        }),
    );
    publish(
        module,
        "remove_dir",
        fs_unit_function("remove_dir", error.clone(), error_kind.clone(), |path| {
            native_result(native::remove_dir(path_text(path)))
        }),
    );
    publish(
        module,
        "read_dir",
        fs_function(
            "read_dir",
            Type::Named {
                name: "Vec".into(),
                arguments: vec![Type::String],
            },
            error,
            error_kind,
            |path| {
                native_result(native::read_dir(path_text(path))).map(|paths| {
                    string_vec(paths.into_iter().map(std::string::String::from).collect())
                })
            },
        ),
    );
}

fn path_text(path: &std::path::Path) -> rils_stdlib::stdlib::string::String {
    path.to_string_lossy().into_owned().into()
}

fn native_result<T>(
    result: rils_stdlib::stdlib::result::Result<T, rils_stdlib::stdlib::io::Error>,
) -> std::io::Result<T> {
    match result {
        rils_stdlib::stdlib::result::Result::Ok(value) => Ok(value),
        rils_stdlib::stdlib::result::Result::Err(error) => {
            Err(std::io::Error::new(error.kind, error.message))
        }
    }
}

fn fs_function<F>(
    name: &'static str,
    ok_type: Type,
    error: Rc<StructType>,
    error_kind: Rc<EnumType>,
    operation: F,
) -> Value
where
    F: Fn(&std::path::Path) -> std::io::Result<Value> + 'static,
{
    host_function(&format!("std::fs::{name}"), 1, 1, move |arguments| {
        let path = string_argument(arguments, 0, name)?;
        match operation(std::path::Path::new(&path)) {
            Ok(value) => Ok(result_ok(&error, &error_kind, value, ok_type.clone())),
            Err(source) => Ok(result_error(
                &error,
                &error_kind,
                source,
                Some(&path),
                ok_type.clone(),
            )),
        }
    })
}

fn fs_text_function<F>(
    name: &'static str,
    error: Rc<StructType>,
    error_kind: Rc<EnumType>,
    operation: F,
) -> Value
where
    F: Fn(&std::path::Path, &str) -> std::io::Result<()> + 'static,
{
    host_function(&format!("std::fs::{name}"), 2, 2, move |arguments| {
        let path = string_argument(arguments, 0, name)?;
        let text = string_argument(arguments, 1, name)?;
        match operation(std::path::Path::new(&path), &text) {
            Ok(()) => Ok(result_ok(
                &error,
                &error_kind,
                Value::from(crate::value::native_unit()),
                Type::Unit,
            )),
            Err(source) => Ok(result_error(
                &error,
                &error_kind,
                source,
                Some(&path),
                Type::Unit,
            )),
        }
    })
}

fn fs_unit_function<F>(
    name: &'static str,
    error: Rc<StructType>,
    error_kind: Rc<EnumType>,
    operation: F,
) -> Value
where
    F: Fn(&std::path::Path) -> std::io::Result<()> + 'static,
{
    fs_function(name, Type::Unit, error, error_kind, move |path| {
        operation(path).map(|()| Value::from(crate::value::native_unit()))
    })
}

fn host_function(
    name: &str,
    min_arity: usize,
    max_arity: usize,
    function: impl Fn(&[Value]) -> Result<Value, String> + 'static,
) -> Value {
    Value::from_callable(Rc::new(HostFunction {
        name: name.into(),
        min_arity,
        max_arity,
        signature: rils_frontend::standard_library::standard_function_signature(name),
        function: Rc::new(function),
    }))
}

pub fn bytecode_host_functions() -> Vec<(String, Rc<HostFunction>)> {
    let environment = Environment::global();
    let io = Rc::new(ModuleValue {
        name: "io".into(),
        members: Environment::module_child(environment.clone()),
        public: RefCell::new(HashSet::new()),
    });
    let std = Rc::new(ModuleValue {
        name: "std".into(),
        members: Environment::module_child(environment),
        public: RefCell::new(HashSet::new()),
    });
    install(&Environment::global(), &std, &io);

    let mut functions = Vec::new();
    let Some(crate::value::Declaration::Module(fs)) = std.members.borrow().get_declaration("fs")
    else {
        return functions;
    };
    for declaration in rils_builtins::BUILTINS {
        let rils_builtins::BuiltinBackend::Host(_) = declaration.backend else {
            continue;
        };
        let Some((module, name)) = declaration.path.rsplit_once("::") else {
            continue;
        };
        let source = match module {
            "std::io" => &io,
            "std::fs" => &fs,
            _ => continue,
        };
        if let Some(function) = source
            .members
            .borrow()
            .get(name)
            .and_then(|value| value.as_callable::<HostFunction>())
        {
            functions.push((declaration.path.to_owned(), function));
        }
    }
    functions
}

fn publish(module: &Rc<ModuleValue>, name: &str, value: impl Into<crate::value::Binding>) {
    module.members.borrow_mut().define(name, value, false, None);
    module.public.borrow_mut().insert(name.into());
}

fn string_argument(
    arguments: &[Value],
    index: usize,
    function: &str,
) -> Result<std::string::String, String> {
    arguments[index].get_cloned::<String>().ok().ok_or_else(|| {
        format!(
            "std::fs::{function} argument {} must be string, found {}",
            index + 1,
            arguments[index].type_name()
        )
    })
}

fn result_ok(
    definition: &Rc<StructType>,
    kind_definition: &Rc<EnumType>,
    value: Value,
    ok_type: Type,
) -> Value {
    io_result(definition, kind_definition, Ok(value), ok_type)
}

fn result_error(
    definition: &Rc<StructType>,
    kind_definition: &Rc<EnumType>,
    source: std::io::Error,
    path: Option<&str>,
    ok_type: Type,
) -> Value {
    let error = io_error(definition, kind_definition, &source, path);
    io_result(definition, kind_definition, Err(error), ok_type)
}

fn io_result(
    definition: &Rc<StructType>,
    kind_definition: &Rc<EnumType>,
    value: Result<Value, Value>,
    ok_type: Type,
) -> Value {
    let structs = [definition.clone()];
    let enums = [kind_definition.clone()];
    TypedStorageContext::new(&structs, &enums)
        .construct_result(
            &Type::Result(Box::new(ok_type), Box::new(Type::named(&definition.name))),
            value,
        )
        .expect("standard library result matches its declaration")
}

fn io_error(
    definition: &Rc<StructType>,
    kind_definition: &Rc<EnumType>,
    source: &std::io::Error,
    path: Option<&str>,
) -> Value {
    let structs = [definition.clone()];
    let enums = [kind_definition.clone()];
    let storage = TypedStorageContext::new(&structs, &enums);
    let kind = storage
        .construct_unit_variant(
            &Type::named(&kind_definition.name),
            error_kind_name(source.kind()),
        )
        .expect("standard library error kind matches its declaration");
    let fields = HashMap::from([
        ("kind".into(), kind),
        (
            "message".into(),
            Value::from(crate::value::native_string(source.to_string())),
        ),
        (
            "path".into(),
            storage
                .construct_option(
                    &Type::Option(Box::new(Type::String)),
                    path.map(|text| crate::value::native_string(text).into()),
                )
                .expect("standard library error path matches its declaration"),
        ),
    ]);
    storage
        .construct_record(&Type::named(&definition.name), None, fields)
        .expect("standard library error fields match their declaration")
}

fn string_vec(values: Vec<String>) -> Value {
    let context = crate::runtime_builtins::NativeOwnedContext::default();
    let ty = Type::Named {
        name: "Vec".into(),
        arguments: vec![Type::String],
    };
    let layout = context
        .layout(&ty)
        .expect("standard library string Vec layout");
    let item = layout.sequence_item().expect("Vec item layout");
    let values = values
        .into_iter()
        .map(|value| {
            crate::value::record_codec::into_native(
                crate::value::native_string(value).into(),
                item.clone(),
            )
            .expect("standard library string payload")
        })
        .collect();
    let payload = rils_value::DynamicValue::sequence(layout, values)
        .expect("standard library string Vec payload");
    crate::value::record_codec::from_native(payload).expect("standard library string Vec value")
}

fn error_kind_name(kind: std::io::ErrorKind) -> &'static str {
    match kind {
        std::io::ErrorKind::NotFound => "NotFound",
        std::io::ErrorKind::PermissionDenied => "PermissionDenied",
        std::io::ErrorKind::AlreadyExists => "AlreadyExists",
        std::io::ErrorKind::InvalidInput => "InvalidInput",
        std::io::ErrorKind::InvalidData => "InvalidData",
        std::io::ErrorKind::TimedOut => "TimedOut",
        std::io::ErrorKind::Interrupted => "Interrupted",
        std::io::ErrorKind::UnexpectedEof => "UnexpectedEof",
        std::io::ErrorKind::WriteZero => "WriteZero",
        _ => "Other",
    }
}
