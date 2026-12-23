use super::*;

mod construction;
mod copy;
mod module_bindings;

impl RuntimeType {
    /// Only a verified standard declaration may use a native payload projection.
    pub(in crate::image) fn native_pattern_branch(
        types: &[Self],
        owner: usize,
        index: usize,
    ) -> Option<rils_builtins::SumBranch> {
        let Self::Enum(decl) = types.get(owner)? else {
            return None;
        };
        rils_frontend::standard_library::BuiltinEnumDeclaration::named(&decl.name)?
            .native_branch(index)
    }
}

impl BytecodeModule {
    pub(super) fn verify(&self) -> Result<(), BytecodeError> {
        let mut source_ids = HashSet::new();
        let mut source_names = HashSet::new();
        for source in &self.sources {
            if source.id == SourceId::UNKNOWN
                || source.name.is_empty()
                || !source_ids.insert(source.id)
                || !source_names.insert(source.name.as_str())
            {
                return Err(BytecodeError::new(
                    "bytecode module has an invalid source table",
                    Span::default(),
                ));
            }
        }
        if self
            .types
            .iter()
            .any(|runtime_type| !self.valid_runtime_type(runtime_type))
            || self
                .imports
                .iter()
                .any(|import| !self.valid_signature(&import.signature))
        {
            return Err(BytecodeError::new(
                "bytecode module type metadata references an unknown source",
                Span::default(),
            ));
        }
        rils_execution::value::record_layout::validate_layout_declarations(
            self.types.iter().filter_map(|ty| match ty {
                RuntimeType::Struct(definition) => Some(definition.as_ref()),
                RuntimeType::Enum(_) => None,
            }),
            self.types.iter().filter_map(|ty| match ty {
                RuntimeType::Enum(definition) => Some(definition.as_ref()),
                RuntimeType::Struct(_) => None,
            }),
        )
        .map_err(|error| BytecodeError::new(error, Span::default()))?;
        for (index, import) in self.native_imports.iter().enumerate() {
            let expected = rils_builtins::native_member(&import.symbol)
                .and_then(rils_frontend::standard_library::erased_builtin_member_signature)
                .or_else(|| {
                    rils_frontend::standard_library::erased_intrinsic_symbol_signature(
                        &import.symbol,
                    )
                })
                .or_else(|| {
                    rils_builtins::native_function(&import.symbol).and_then(|function| {
                        rils_frontend::standard_library::erased_standard_function_signature(
                            function.path,
                        )
                    })
                });
            let specialized_self_factory = import.specialized_self_factory_type().is_some();
            let declared_self_factory = rils_builtins::native_member_owner(&import.symbol)
                .and_then(|(owner, member)| {
                    rils_frontend::standard_library::empty_native_self_factory_symbol(
                        owner.path,
                        member.name,
                    )
                })
                .is_some();
            let valid_callback = expected
                .as_ref()
                .is_some_and(|erased| import.valid_callback_specialization(erased));
            let matches_erased = expected
                .as_ref()
                .is_some_and(|erased| import.matches_erased(erased));
            if self.native_imports[..index]
                .iter()
                .any(|previous| previous == import)
                || !self.valid_signature(&import.signature)
                || (declared_self_factory && !specialized_self_factory)
                || (rils_builtins::requires_native_callback(&import.symbol) && !valid_callback)
                || (!matches_erased && !specialized_self_factory && !valid_callback)
            {
                return Err(BytecodeError::new(
                    format!("invalid native import `{}`", import.symbol),
                    Span::default(),
                ));
            }
        }
        if self.functions.is_empty() || self.entry >= self.functions.len() {
            return Err(BytecodeError::new(
                "bytecode module has no valid entry function",
                Span::default(),
            ));
        }
        let module_slots = module_bindings::declarations(&self.functions[self.entry], &self.data)?;
        for (index, function) in self.functions.iter().enumerate() {
            self.verify_function(function, index == self.entry, &module_slots)?;
        }
        for methods in self.iterators.values() {
            if methods
                .into_iter
                .into_iter()
                .chain(methods.next)
                .any(|function| function >= self.functions.len())
            {
                return Err(BytecodeError::new(
                    "iterator method table contains an invalid function index",
                    Span::default(),
                ));
            }
            if methods.into_iter.is_some_and(|function| {
                let function = &self.functions[function];
                function.capture_count != 0 || function.parameter_count != 1
            }) || methods.next.is_some_and(|function| {
                let function = &self.functions[function];
                function.capture_count != 0 || function.parameter_count != 1
            }) {
                return Err(BytecodeError::new(
                    "iterator method table contains an invalid method layout",
                    Span::default(),
                ));
            }
        }
        let mut implementations = HashSet::new();
        for implementation in &self.trait_implementations {
            if matches!(implementation.trait_name.as_str(), "Eq" | "Hash") {
                super::copy_targets::target(
                    self,
                    &implementation.target,
                    &implementation.trait_name,
                )?;
            }
            if implementation.target.is_empty()
                || implementation.trait_name.is_empty()
                || !self.valid_span(Span {
                    source: implementation.source,
                    start: 0,
                    end: 0,
                })
                || !implementations.insert((
                    implementation.target.as_str(),
                    implementation.trait_name.as_str(),
                ))
                || implementation.methods.iter().any(|(name, function)| {
                    name.is_empty()
                        || *function >= self.functions.len()
                        || self.functions[*function].capture_count != 0
                })
                || implementation
                    .generic_methods
                    .iter()
                    .any(|(name, function)| {
                        name.is_empty()
                            || implementation.methods.contains_key(name)
                            || *function >= self.functions.len()
                            || self.functions[*function].capture_count != 0
                            || self.functions[*function].parameter_count == 0
                            || self.functions[*function]
                                .parameter_types
                                .iter()
                                .any(|ty| !ty.is_concrete_type())
                            || self.functions[*function]
                                .parameter_types
                                .first()
                                .is_none_or(|receiver| {
                                    let owner = match receiver {
                                        Type::Reference { inner, .. } => inner.as_ref(),
                                        other => other,
                                    };
                                    owner.to_string() != implementation.target
                                })
                    })
            {
                return Err(BytecodeError::new(
                    "trait implementation table is invalid",
                    Span::default(),
                ));
            }
            let mut signatures = HashSet::new();
            for (name, function) in &implementation.generic_methods {
                let signature = &self.functions[*function].parameter_types;
                if !signatures.insert((name, signature)) {
                    return Err(BytecodeError::new(
                        "duplicate generic trait callback signature",
                        Span::default(),
                    ));
                }
            }
        }
        copy::verify(self)?;
        Ok(())
    }

    fn verify_function(
        &self,
        function: &BytecodeFunction,
        is_entry: bool,
        module_slots: &HashMap<usize, bool>,
    ) -> Result<(), BytecodeError> {
        if !self.valid_span(function.span)
            || function
                .instructions
                .iter()
                .any(|instruction| !self.valid_span(instruction.span))
        {
            return Err(BytecodeError::new(
                format!("function `{}` references an unknown source", function.name),
                function.span,
            ));
        }
        if function.instructions.is_empty()
            || function.register_types.len() != function.register_count
            || function.local_types.len() != function.local_count
            || function.parameter_types.len() != function.parameter_count
            || function.parameter_capabilities.len() != function.parameter_count
            || function.parameter_count + function.capture_count > function.local_count
            || function.local_mutability.len() != function.local_count
        {
            return Err(BytecodeError::new(
                format!("function `{}` has an invalid frame layout", function.name),
                function.span,
            ));
        }
        if !function
            .captured_locals
            .iter()
            .all(|&local| local < function.local_count)
            || function
                .captured_locals
                .windows(2)
                .any(|pair| pair[0] >= pair[1])
        {
            return Err(BytecodeError::new(
                format!(
                    "function `{}` has an invalid captured local set",
                    function.name
                ),
                function.span,
            ));
        }
        let reserved = module_bindings::reserved_locals(function, module_slots)?;
        let mut has_return = false;
        if function
            .parameter_capabilities
            .iter()
            .zip(&function.parameter_types)
            .any(|(kind, ty)| {
                kind.is_some()
                    && !(matches!(
                        ty,
                        Type::Function {
                            parameters: Some(_),
                            ..
                        }
                    ) && ty.is_concrete_type())
            })
        {
            return Err(BytecodeError::new(
                "callable capability requires a complete function parameter signature",
                function.span,
            ));
        }
        if !function
            .parameter_types
            .iter()
            .chain(&function.local_types)
            .chain(&function.register_types)
            .chain(std::iter::once(&function.return_type))
            .all(|ty| self.valid_type(ty) && ty.is_concrete_type())
        {
            return Err(BytecodeError::new(
                "invalid function signature type",
                function.span,
            ));
        }
        if function.parameter_types
            != function.local_types
                [function.capture_count..function.capture_count + function.parameter_count]
        {
            return Err(BytecodeError::new(
                "function parameter types do not match local frame types",
                function.span,
            ));
        }
        for instruction in &function.instructions {
            let invalid_register = |register: usize| register >= function.register_count;
            let invalid_place = |place: &BytecodePlace| {
                place.local >= function.local_count
                    || place.projections.is_empty()
                    || place.projections.iter().any(|projection| {
                        match projection {
                            BytecodeProjection::Index(register) => invalid_register(*register),
                            BytecodeProjection::RecordField { type_id, index } => {
                                !matches!(self.types.get(*type_id), Some(RuntimeType::Struct(definition)) if *index < definition.fields.len())
                            }
                            BytecodeProjection::TupleField(_)
                            | BytecodeProjection::Field(_)
                            | BytecodeProjection::Deref => false,
                        }
                    })
            };
            match &instruction.instruction {
                Instruction::LoadConstant {
                    destination,
                    constant,
                } => {
                    if invalid_register(*destination) || *constant >= function.constants.len() {
                        return Err(BytecodeError::new(
                            "invalid constant load operands",
                            instruction.span,
                        ));
                    }
                }
                Instruction::LoadFunction {
                    destination,
                    function: callee,
                } => {
                    if invalid_register(*destination) || *callee >= self.functions.len() {
                        return Err(BytecodeError::new(
                            "invalid function reference operands",
                            instruction.span,
                        ));
                    }
                }
                Instruction::BindMethod {
                    destination,
                    function: callee,
                    receiver,
                } => {
                    if invalid_register(*destination)
                        || invalid_register(*receiver)
                        || *callee >= self.functions.len()
                        || self.functions[*callee].parameter_count == 0
                    {
                        return Err(BytecodeError::new(
                            "invalid bound method operands",
                            instruction.span,
                        ));
                    }
                }
                Instruction::BorrowTemporary {
                    destination,
                    source,
                    ..
                } => {
                    if invalid_register(*destination) || invalid_register(*source) {
                        return Err(BytecodeError::new(
                            "invalid temporary borrow operands",
                            instruction.span,
                        ));
                    }
                }
                Instruction::Reborrow {
                    destination,
                    source,
                    ..
                } => {
                    if invalid_register(*destination) || invalid_register(*source) {
                        return Err(BytecodeError::new(
                            "invalid reborrow operands",
                            instruction.span,
                        ));
                    }
                }
                Instruction::CoerceStr {
                    destination,
                    source,
                } => {
                    if invalid_register(*destination)
                        || invalid_register(*source)
                        || function.register_types[*destination] != Type::str_ref()
                        || !matches!(
                            &function.register_types[*source],
                            Type::Reference { inner, .. }
                                if crate::types::is_str_coercible_owner(inner)
                        )
                    {
                        return Err(BytecodeError::new(
                            "invalid string slice coercion operands",
                            instruction.span,
                        ));
                    }
                }
                Instruction::CoerceSlice {
                    destination,
                    source,
                    mutable,
                } => {
                    let valid = !invalid_register(*destination)
                        && !invalid_register(*source)
                        && match (
                            &function.register_types[*destination],
                            &function.register_types[*source],
                        ) {
                            (
                                Type::Reference {
                                    mutable: dst_mut,
                                    inner: dst_inner,
                                },
                                Type::Reference {
                                    mutable: src_mut,
                                    inner: src_inner,
                                },
                            ) if *dst_mut == *mutable && (!*mutable || *src_mut) => {
                                match (dst_inner.as_ref(), src_inner.as_ref()) {
                                    (Type::Slice(dst_elem), Type::Array { element, .. }) => {
                                        dst_elem == element
                                    }
                                    (Type::Slice(dst_elem), Type::Named { name, arguments })
                                        if name == "Vec" && arguments.len() == 1 =>
                                    {
                                        dst_elem.as_ref() == &arguments[0]
                                    }
                                    _ => false,
                                }
                            }
                            _ => false,
                        };
                    if !valid {
                        return Err(BytecodeError::new(
                            "invalid slice coercion operands",
                            instruction.span,
                        ));
                    }
                }
                Instruction::CreateClosure {
                    destination,
                    function: callee,
                    captures,
                } => {
                    if invalid_register(*destination)
                        || *callee >= self.functions.len()
                        || captures.iter().any(|local| *local >= function.local_count)
                        || captures.len() != self.functions[*callee].capture_count
                    {
                        return Err(BytecodeError::new(
                            "invalid closure operands",
                            instruction.span,
                        ));
                    }
                }
                Instruction::TakeLocal { destination, local } => {
                    if invalid_register(*destination) || *local >= function.local_count {
                        return Err(BytecodeError::new(
                            "invalid local load operands",
                            instruction.span,
                        ));
                    }
                }
                Instruction::TakePlace { destination, place } => {
                    if invalid_register(*destination) || invalid_place(place) {
                        return Err(BytecodeError::new("invalid place read", instruction.span));
                    }
                }
                Instruction::StoreLocal { local, source } => {
                    if *local >= function.local_count || invalid_register(*source) {
                        return Err(BytecodeError::new(
                            "invalid local store operands",
                            instruction.span,
                        ));
                    }
                }
                Instruction::BindModuleLocal { local, slot } => {
                    if *local >= function.local_count
                        || *local < function.parameter_count + function.capture_count
                        || module_slots.get(slot) != function.local_mutability.get(*local)
                    {
                        return Err(BytecodeError::new(
                            "invalid module slot access",
                            instruction.span,
                        ));
                    }
                }
                Instruction::InitLocal {
                    local,
                    source,
                    module_slot,
                } => {
                    if *local >= function.local_count
                        || (module_slot.is_some() && !is_entry)
                        || (module_slot.is_none() && reserved.contains(local))
                        || invalid_register(*source)
                    {
                        return Err(BytecodeError::new(
                            "invalid local initialization operands",
                            instruction.span,
                        ));
                    }
                }
                Instruction::DropLocal { local } => {
                    if *local >= function.local_count || reserved.contains(local) {
                        return Err(BytecodeError::new("invalid local drop", instruction.span));
                    }
                }
                Instruction::DropRegister { register } => {
                    if invalid_register(*register) {
                        return Err(BytecodeError::new(
                            "invalid register drop",
                            instruction.span,
                        ));
                    }
                }
                Instruction::BorrowLocal {
                    destination, local, ..
                } => {
                    if invalid_register(*destination) || *local >= function.local_count {
                        return Err(BytecodeError::new("invalid local borrow", instruction.span));
                    }
                }
                Instruction::BorrowPlace {
                    destination, place, ..
                } => {
                    if invalid_register(*destination) || invalid_place(place) {
                        return Err(BytecodeError::new("invalid place borrow", instruction.span));
                    }
                }
                Instruction::Dereference {
                    destination,
                    source,
                }
                | Instruction::FollowReference {
                    destination,
                    source,
                } => {
                    if invalid_register(*destination) || invalid_register(*source) {
                        return Err(BytecodeError::new("invalid dereference", instruction.span));
                    }
                }
                Instruction::StoreDereference { reference, source } => {
                    if invalid_register(*reference) || invalid_register(*source) {
                        return Err(BytecodeError::new(
                            "invalid dereference store",
                            instruction.span,
                        ));
                    }
                }
                Instruction::StorePlace { place, source } => {
                    if invalid_register(*source) || invalid_place(place) {
                        return Err(BytecodeError::new("invalid place store", instruction.span));
                    }
                }
                Instruction::IntoIterator {
                    destination,
                    source,
                } => {
                    if invalid_register(*destination) || invalid_register(*source) {
                        return Err(BytecodeError::new(
                            "invalid iterator construction operands",
                            instruction.span,
                        ));
                    }
                }
                Instruction::Unary {
                    destination,
                    operand,
                    ..
                } => {
                    if invalid_register(*destination) || invalid_register(*operand) {
                        return Err(BytecodeError::new(
                            "invalid unary operands",
                            instruction.span,
                        ));
                    }
                }
                Instruction::NumericUnary {
                    destination,
                    operator,
                    operand,
                    kind,
                } => {
                    let valid_combo = matches!(
                        (operator, kind),
                        (
                            UnaryOp::Negate,
                            MirNumericUnaryKind::Integer(
                                IntegerType::I8
                                    | IntegerType::I16
                                    | IntegerType::I32
                                    | IntegerType::I64
                                    | IntegerType::I128
                                    | IntegerType::Isize,
                            ) | MirNumericUnaryKind::Float(_),
                        ) | (
                            UnaryOp::Not,
                            MirNumericUnaryKind::Bool | MirNumericUnaryKind::Integer(_),
                        )
                    );
                    if invalid_register(*destination) || invalid_register(*operand) || !valid_combo
                    {
                        return Err(BytecodeError::new(
                            "invalid numeric unary operands",
                            instruction.span,
                        ));
                    }
                }
                Instruction::Cast {
                    destination,
                    source,
                    ..
                } => {
                    if invalid_register(*destination) || invalid_register(*source) {
                        return Err(BytecodeError::new(
                            "invalid integer cast operands",
                            instruction.span,
                        ));
                    }
                }
                Instruction::Binary {
                    destination,
                    left,
                    right,
                    ..
                } => {
                    if invalid_register(*destination)
                        || invalid_register(*left)
                        || invalid_register(*right)
                    {
                        return Err(BytecodeError::new(
                            "invalid binary operands",
                            instruction.span,
                        ));
                    }
                }
                Instruction::IntegerBinary {
                    destination,
                    left,
                    right,
                    ..
                } => {
                    if invalid_register(*destination)
                        || invalid_register(*left)
                        || invalid_register(*right)
                    {
                        return Err(BytecodeError::new(
                            "invalid integer binary operands",
                            instruction.span,
                        ));
                    }
                }
                Instruction::FloatBinary {
                    destination,
                    left,
                    operator,
                    right,
                    ..
                } => {
                    if invalid_register(*destination)
                        || invalid_register(*left)
                        || invalid_register(*right)
                    {
                        return Err(BytecodeError::new(
                            "invalid float binary operands",
                            instruction.span,
                        ));
                    }
                    if matches!(
                        operator,
                        BinaryOp::BitAnd
                            | BinaryOp::BitOr
                            | BinaryOp::BitXor
                            | BinaryOp::ShiftLeft
                            | BinaryOp::ShiftRight
                    ) {
                        return Err(BytecodeError::new(
                            "invalid float binary operator",
                            instruction.span,
                        ));
                    }
                }
                Instruction::Call {
                    destination,
                    function: callee,
                    arguments,
                } => {
                    if invalid_register(*destination)
                        || *callee >= self.functions.len()
                        || arguments.iter().any(|register| invalid_register(*register))
                        || arguments.len() != self.functions[*callee].parameter_count
                        || self.functions[*callee].capture_count != 0
                    {
                        return Err(BytecodeError::new(
                            "invalid function call operands",
                            instruction.span,
                        ));
                    }
                }
                Instruction::CallValue {
                    destination,
                    callee,
                    arguments,
                } => {
                    if invalid_register(*destination)
                        || invalid_register(*callee)
                        || arguments.iter().any(|register| invalid_register(*register))
                    {
                        return Err(BytecodeError::new(
                            "invalid indirect call operands",
                            instruction.span,
                        ));
                    }
                }
                Instruction::CallImport {
                    destination,
                    import,
                    arguments,
                } => {
                    if invalid_register(*destination)
                        || *import >= self.imports.len()
                        || arguments.iter().any(|register| invalid_register(*register))
                        || self.imports[*import]
                            .signature
                            .parameters
                            .as_ref()
                            .is_some_and(|parameters| parameters.len() != arguments.len())
                    {
                        return Err(BytecodeError::new(
                            "invalid import call operands",
                            instruction.span,
                        ));
                    }
                }
                Instruction::CallNative {
                    destination,
                    import,
                    arguments,
                } => {
                    if invalid_register(*destination)
                        || arguments.iter().any(|register| invalid_register(*register))
                        || self.native_imports.get(*import).is_none_or(|import| {
                            import
                                .signature
                                .parameters
                                .as_ref()
                                .is_none_or(|parameters| parameters.len() != arguments.len())
                        })
                    {
                        return Err(BytecodeError::new(
                            "invalid native call operands",
                            instruction.span,
                        ));
                    }
                }
                Instruction::Construct {
                    destination,
                    type_id,
                    arguments,
                    variant,
                    fields,
                } => {
                    if invalid_register(*destination)
                        || !self.valid_constructor(*type_id, arguments, *variant, fields.len())
                        || fields.iter().any(|source| invalid_register(*source))
                    {
                        return Err(BytecodeError::new(
                            "invalid indexed construction",
                            instruction.span,
                        ));
                    }
                }
                Instruction::BuildTuple {
                    expected,
                    destination,
                    elements,
                }
                | Instruction::BuildArray {
                    expected,
                    destination,
                    elements,
                } => {
                    if !self.valid_aggregate_constructor(&instruction.instruction, expected)
                        || invalid_register(*destination)
                        || elements.iter().any(|register| invalid_register(*register))
                    {
                        return Err(BytecodeError::new(
                            "invalid sequence construction operands",
                            instruction.span,
                        ));
                    }
                }
                Instruction::BuildRepeatArray {
                    expected,
                    destination,
                    value,
                    count,
                } => {
                    if !self.valid_aggregate_constructor(&instruction.instruction, expected)
                        || invalid_register(*destination)
                        || invalid_register(*value)
                        || invalid_register(*count)
                    {
                        return Err(BytecodeError::new(
                            "invalid repeated array operands",
                            instruction.span,
                        ));
                    }
                }
                Instruction::BuildRange {
                    destination,
                    start,
                    end,
                } => {
                    if invalid_register(*destination)
                        || invalid_register(*start)
                        || invalid_register(*end)
                    {
                        return Err(BytecodeError::new(
                            "invalid range operands",
                            instruction.span,
                        ));
                    }
                }
                Instruction::BuildOptionNone {
                    destination,
                    item_type,
                } => {
                    if invalid_register(*destination) {
                        return Err(BytecodeError::new(
                            "invalid None construction operand",
                            instruction.span,
                        ));
                    }
                    if !self.valid_type(item_type) || !item_type.is_concrete_type() {
                        return Err(BytecodeError::new(
                            "invalid None item type",
                            instruction.span,
                        ));
                    }
                }
                Instruction::BuildOptionSome {
                    destination,
                    source,
                    item_type,
                } => {
                    if invalid_register(*destination) || invalid_register(*source) {
                        return Err(BytecodeError::new(
                            "invalid Some construction operands",
                            instruction.span,
                        ));
                    }
                    if !self.valid_type(item_type) || !item_type.is_concrete_type() {
                        return Err(BytecodeError::new(
                            "invalid Some item type",
                            instruction.span,
                        ));
                    }
                }
                Instruction::BuildResultOk {
                    destination,
                    source,
                    result_type,
                }
                | Instruction::BuildResultErr {
                    destination,
                    source,
                    result_type,
                } => {
                    if invalid_register(*destination) || invalid_register(*source) {
                        return Err(BytecodeError::new(
                            "invalid Result construction operands",
                            instruction.span,
                        ));
                    }
                    if !matches!(result_type, Type::Result(_, _))
                        || !self.valid_type(result_type)
                        || !result_type.is_concrete_type()
                    {
                        return Err(BytecodeError::new(
                            "invalid Result construction type",
                            instruction.span,
                        ));
                    }
                }
                Instruction::TryResult {
                    destination,
                    source,
                } => {
                    if invalid_register(*destination) || invalid_register(*source) {
                        return Err(BytecodeError::new(
                            "invalid algebraic value operands",
                            instruction.span,
                        ));
                    }
                }
                Instruction::ReadTag {
                    destination,
                    source,
                    type_id,
                } => {
                    if invalid_register(*destination)
                        || invalid_register(*source)
                        || !matches!(self.types.get(*type_id), Some(RuntimeType::Enum(_)))
                    {
                        return Err(BytecodeError::new(
                            "invalid read tag operands",
                            instruction.span,
                        ));
                    }
                }
                Instruction::ProjectField {
                    destination,
                    source,
                    type_id,
                    variant,
                    field,
                    ..
                } => {
                    if invalid_register(*destination)
                        || invalid_register(*source)
                        || !self.valid_projected_field(*type_id, *variant, *field)
                    {
                        return Err(BytecodeError::new(
                            "invalid field projection operands",
                            instruction.span,
                        ));
                    }
                }
                Instruction::ProjectElement {
                    destination,
                    source,
                    index,
                    access,
                } => {
                    fn element_type(aggregate: &Type, index: usize) -> Option<&Type> {
                        match aggregate {
                            Type::Tuple(elements) => elements.get(index),
                            Type::Array { element, length } if index < *length => {
                                Some(element.as_ref())
                            }
                            _ => None,
                        }
                    }
                    let valid = !invalid_register(*destination) && !invalid_register(*source) && {
                        let dst_ty = &function.register_types[*destination];
                        match (&function.register_types[*source], *access) {
                            (Type::Reference { inner, .. }, MirFieldAccess::BorrowShared) => {
                                element_type(inner, *index).is_some_and(|elem| {
                                    matches!(
                                        dst_ty,
                                        Type::Reference {
                                            mutable: false,
                                            inner: dst_inner
                                        } if dst_inner.as_ref() == elem
                                    )
                                })
                            }
                            (
                                Type::Reference {
                                    mutable: true,
                                    inner,
                                },
                                MirFieldAccess::BorrowMut,
                            ) => element_type(inner, *index).is_some_and(|elem| {
                                matches!(
                                    dst_ty,
                                    Type::Reference {
                                        mutable: true,
                                        inner: dst_inner
                                    } if dst_inner.as_ref() == elem
                                )
                            }),
                            (src_ty, MirFieldAccess::Move)
                                if !matches!(src_ty, Type::Reference { .. }) =>
                            {
                                element_type(src_ty, *index).is_some_and(|elem| dst_ty == elem)
                            }
                            _ => false,
                        }
                    };
                    if !valid {
                        return Err(BytecodeError::new(
                            "invalid element projection operands",
                            instruction.span,
                        ));
                    }
                }
                Instruction::Jump { target } => {
                    if *target >= function.instructions.len() {
                        return Err(BytecodeError::new(
                            "jump target is outside the instruction stream",
                            instruction.span,
                        ));
                    }
                }
                Instruction::Branch {
                    condition,
                    then_target,
                    else_target,
                } => {
                    if invalid_register(*condition)
                        || *then_target >= function.instructions.len()
                        || *else_target >= function.instructions.len()
                    {
                        return Err(BytecodeError::new(
                            "invalid branch operands",
                            instruction.span,
                        ));
                    }
                }
                Instruction::SwitchTag {
                    tag,
                    targets,
                    default,
                } => {
                    if invalid_register(*tag)
                        || *default >= function.instructions.len()
                        || targets
                            .iter()
                            .any(|&(_, target)| target >= function.instructions.len())
                    {
                        return Err(BytecodeError::new(
                            "invalid switch tag operands",
                            instruction.span,
                        ));
                    }
                }
                Instruction::IteratorNext {
                    iterator,
                    destination,
                    some_target,
                    none_target,
                } => {
                    if invalid_register(*iterator)
                        || invalid_register(*destination)
                        || *some_target >= function.instructions.len()
                        || *none_target >= function.instructions.len()
                    {
                        return Err(BytecodeError::new(
                            "invalid iterator next operands",
                            instruction.span,
                        ));
                    }
                }
                Instruction::Return { source } => {
                    if invalid_register(*source) {
                        return Err(BytecodeError::new(
                            "invalid return register",
                            instruction.span,
                        ));
                    }
                    has_return = true;
                }
                Instruction::MatchFail => {}
            }
        }
        if !has_return {
            return Err(BytecodeError::new(
                "bytecode module has no return instruction",
                Span::default(),
            ));
        }
        Ok(())
    }

    fn valid_span(&self, span: Span) -> bool {
        span.source == SourceId::UNKNOWN
            || self.sources.iter().any(|source| source.id == span.source)
    }

    fn valid_signature(&self, signature: &FunctionSignature) -> bool {
        signature
            .parameters
            .as_ref()
            .is_none_or(|parameters| parameters.iter().all(|ty| self.valid_type(ty)))
            && self.valid_type(&signature.return_type)
    }

    fn valid_runtime_type(&self, runtime_type: &RuntimeType) -> bool {
        let valid_parameter =
            |parameter: &crate::ast::GenericParameter| self.valid_span(parameter.span);
        let valid_field = |field: &crate::ast::NamedField| {
            self.valid_span(field.span) && self.valid_type(&field.type_annotation)
        };
        match runtime_type {
            RuntimeType::Struct(value) => {
                value.generic_parameters.iter().all(valid_parameter)
                    && value.fields.iter().all(valid_field)
            }
            RuntimeType::Enum(value) => {
                value.generic_parameters.iter().all(valid_parameter)
                    && value.variants.iter().all(|variant| match variant {
                        crate::ast::EnumVariant::Unit { span, .. } => self.valid_span(*span),
                        crate::ast::EnumVariant::Tuple { fields, span, .. } => {
                            self.valid_span(*span)
                                && fields.iter().all(|field| self.valid_type(field))
                        }
                        crate::ast::EnumVariant::Record { fields, span, .. } => {
                            self.valid_span(*span) && fields.iter().all(valid_field)
                        }
                    })
            }
        }
    }

    fn valid_type(&self, ty: &Type) -> bool {
        match ty {
            Type::IntegerVariable(span) | Type::FloatVariable(span) => self.valid_span(*span),
            Type::Tuple(elements) => elements.iter().all(|element| self.valid_type(element)),
            Type::Str => false,
            Type::Reference { mutable, inner } => match inner.as_ref() {
                Type::Str => !*mutable,
                other => self.valid_type(other),
            },
            Type::Array { element, .. }
            | Type::ArrayParameter { element, .. }
            | Type::Slice(element)
            | Type::Option(element) => self.valid_type(element),
            Type::Function {
                parameters,
                return_type,
            } => {
                parameters
                    .as_ref()
                    .is_none_or(|parameters| parameters.iter().all(|ty| self.valid_type(ty)))
                    && self.valid_type(return_type)
            }
            Type::Result(ok, error) => self.valid_type(ok) && self.valid_type(error),
            Type::Named { arguments, .. } => {
                arguments.iter().all(|argument| self.valid_type(argument))
            }
            Type::BoundVariable { bounds, .. } => bounds.iter().all(|ty| self.valid_type(ty)),
            Type::Associated {
                base,
                trait_arguments,
                arguments,
                ..
            } => {
                self.valid_type(base)
                    && trait_arguments
                        .iter()
                        .all(|argument| self.valid_type(argument))
                    && arguments.iter().all(|argument| self.valid_type(argument))
            }
            _ => true,
        }
    }
}
