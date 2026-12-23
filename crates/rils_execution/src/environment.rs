use std::{cell::RefCell, collections::HashMap, rc::Rc};

use crate::declaration::{Binding, Declaration};
use crate::{types::Type, value::Value};

mod declarations;
mod generic_types;
mod signatures;
mod source_methods;
use declarations::TypeDeclarations;

pub type EnvironmentRef = Rc<RefCell<Environment>>;
pub type StorageRef = Rc<RefCell<StorageSlot>>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum StorageOrigin {
    Local,
    Constant,
    Static,
}

pub struct StorageSlot {
    value: Option<Value>,
    mutable: bool,
    type_annotation: Option<Type>,
    native_declaration: Option<crate::value::storage::NativeDeclaration>,
    references: usize,
    origin: StorageOrigin,
}

impl StorageSlot {
    pub fn uninitialized(mutable: bool) -> Self {
        Self {
            value: None,
            mutable,
            type_annotation: None,
            native_declaration: None,
            references: 0,
            origin: StorageOrigin::Local,
        }
    }

    pub fn from_module_value(value: Value, mutable: bool, constant: bool, ty: Type) -> Self {
        let mut slot = Self::uninitialized(mutable);
        slot.initialize(value);
        slot.origin = if constant {
            StorageOrigin::Constant
        } else {
            StorageOrigin::Static
        };
        slot.type_annotation = Some(ty);
        slot
    }

    pub fn initialize(&mut self, value: Value) {
        self.native_declaration = crate::value::storage::native_declaration(&value);
        self.type_annotation = match Type::of_value(&value) {
            Some(ty @ (Type::Option(_) | Type::Result(_, _))) => Some(ty),
            _ => self
                .native_declaration
                .as_ref()
                .map(|declaration| declaration.rils_type().clone()),
        };
        self.value = Some(value);
    }

    pub fn clear(&mut self) {
        self.value = None;
        self.native_declaration = None;
        self.type_annotation = None;
    }

    pub fn read(&self) -> Result<Value, AccessError> {
        let value = self.value.as_ref().ok_or(AccessError::Moved)?;
        Ok(if self.origin == StorageOrigin::Constant {
            value
                .clone_owned()
                .expect("constant data can be duplicated")
        } else {
            value.clone()
        })
    }

    /// Inspect the stored value without cloning its handle or payload.
    pub fn with_value<R>(
        &self,
        callback: impl FnOnce(&Value) -> Result<R, String>,
    ) -> Result<R, String> {
        if self.origin == StorageOrigin::Constant {
            let value = self
                .value
                .as_ref()
                .ok_or("constant has no value")?
                .clone_owned()?;
            return callback(&value);
        }
        callback(
            self.value
                .as_ref()
                .ok_or("reference target has been moved")?,
        )
    }

    pub(crate) fn with_value_mut<R>(
        &mut self,
        callback: impl FnOnce(&mut Value) -> Result<R, String>,
    ) -> Result<R, String> {
        callback(
            self.value
                .as_mut()
                .ok_or("reference target has been moved")?,
        )
    }

    pub fn take(&mut self) -> Result<Value, AccessError> {
        let value = self.value.as_ref().ok_or(AccessError::Moved)?;
        if value.is_partially_moved() {
            return Err(AccessError::PartiallyMoved);
        }
        if self.origin == StorageOrigin::Constant || value.is_copy() {
            return Ok(value
                .clone_owned()
                .expect("Copy values can always be duplicated"));
        }
        if self.origin == StorageOrigin::Static {
            return Err(AccessError::StaticMove);
        }
        if self.references > 0 {
            return Err(AccessError::Borrowed);
        }
        if value.has_active_references() {
            return Err(AccessError::Borrowed);
        }
        self.value.take().ok_or(AccessError::Moved)
    }

    /// Unconditionally extracts the stored value when dismantling a temporary bridge slot.
    #[inline]
    pub fn into_inner_value(self) -> Option<Value> {
        self.value
    }

    /// Returns a raw reference to the stored value without traversing children.
    #[inline]
    pub fn peek_raw(&self) -> Option<&Value> {
        self.value.as_ref()
    }

    pub fn is_mutable(&self) -> bool {
        self.mutable
    }

    pub fn is_local(&self) -> bool {
        self.origin == StorageOrigin::Local
    }

    pub fn add_reference(&mut self) {
        self.references += 1;
    }

    pub fn remove_reference(&mut self) {
        self.references = self.references.saturating_sub(1);
    }

    pub fn assign(&mut self, mut value: Value) -> Result<(), AssignError> {
        if !self.mutable {
            return Err(AssignError::Immutable);
        }
        if self
            .value
            .as_ref()
            .is_some_and(Value::has_active_references)
        {
            return Err(AssignError::BorrowedTarget);
        }
        if let Some(expected) = &self.type_annotation {
            value = crate::value::storage::constrain_assignment(
                value,
                expected,
                self.native_declaration.clone(),
            )
            .map_err(|_| AssignError::TypeMismatch(expected.clone()))?;
        }
        if let Some(declaration) = crate::value::storage::native_declaration(&value) {
            self.native_declaration = Some(declaration);
        }
        self.value = Some(value);
        Ok(())
    }

    pub fn assign_through_reference(&mut self, mut value: Value) -> Result<(), AssignError> {
        if self
            .value
            .as_ref()
            .is_some_and(Value::has_active_references)
        {
            return Err(AssignError::BorrowedTarget);
        }
        if let Some(expected) = &self.type_annotation {
            value = crate::value::storage::constrain_assignment(
                value,
                expected,
                self.native_declaration.clone(),
            )
            .map_err(|_| AssignError::TypeMismatch(expected.clone()))?;
        }
        if let Some(declaration) = crate::value::storage::native_declaration(&value) {
            self.native_declaration = Some(declaration);
        }
        self.value = Some(value);
        Ok(())
    }
}

pub struct Environment {
    values: HashMap<String, StorageRef>,
    guard_refs: HashMap<String, Rc<crate::value::ReferenceValue>>,
    def_spans: HashMap<crate::source::Span, StorageRef>,
    names: HashMap<String, Declaration>,
    type_bindings: HashMap<String, Type>,
    type_bounds: HashMap<String, Vec<Type>>,
    parent: Option<EnvironmentRef>,
    root_boundary: bool,
    module: bool,
    module_path: Vec<String>,
    declarations: Rc<TypeDeclarations>,
    captured_by_function: bool,
    required_bindings: Option<ModuleCaptures>,
}

struct ModuleCaptures {
    first_let: Rc<HashMap<String, usize>>,
    function_index: usize,
}

impl Environment {
    /// Only a prepared module function can run before its lexical lets have executed.
    /// Its signature scope sits immediately inside the module defining those bindings.
    pub fn require_module_bindings(
        &mut self,
        first_let: Rc<HashMap<String, usize>>,
        function_index: usize,
    ) {
        self.required_bindings = Some(ModuleCaptures {
            first_let,
            function_index,
        });
    }

    fn binding_parent(&self, name: &str) -> Result<&EnvironmentRef, AccessError> {
        let parent = self.parent.as_ref().ok_or(AccessError::Undefined)?;
        if self.module
            && self
                .declarations
                .inaccessible_module_let(name, &parent.borrow().module_path, &self.module_path)
                .is_some()
        {
            return Err(AccessError::Undefined);
        }
        if self.required_bindings.as_ref().is_some_and(|captures| {
            captures
                .first_let
                .get(name)
                .is_some_and(|index| *index < captures.function_index)
        }) && !parent.borrow().contains_local(name)
        {
            return Err(AccessError::Uninitialized);
        }
        Ok(parent)
    }

    pub fn set_type_bindings(&mut self, bindings: HashMap<String, Type>) {
        self.type_bindings = bindings;
    }

    pub fn type_bindings(&self) -> HashMap<String, Type> {
        let mut bindings = self
            .parent
            .as_ref()
            .map(|parent| parent.borrow().type_bindings())
            .unwrap_or_default();
        bindings.retain(|name, _| !self.type_bounds.contains_key(name));
        bindings.extend(self.type_bindings.clone());
        bindings
    }

    pub fn visible_host_definitions(&self) -> Vec<Rc<crate::value::HostType>> {
        self.declarations.host_definitions()
    }

    pub fn visible_type_definitions(
        &self,
    ) -> (
        Vec<Rc<crate::value::StructType>>,
        Vec<Rc<crate::value::EnumType>>,
    ) {
        self.declarations.definitions()
    }

    pub fn cached_native_context(&self) -> crate::runtime_builtins::NativeOwnedContext {
        self.declarations.cached_native_context()
    }

    pub fn invalidate_layout_cache(&self) {
        self.declarations.invalidate_layout_cache();
    }

    pub fn global() -> EnvironmentRef {
        Rc::new(RefCell::new(Self {
            values: HashMap::new(),
            guard_refs: HashMap::new(),
            def_spans: HashMap::new(),
            names: HashMap::new(),
            type_bindings: HashMap::new(),
            type_bounds: HashMap::new(),
            parent: None,
            root_boundary: true,
            module: false,
            module_path: Vec::new(),
            declarations: Rc::default(),
            captured_by_function: false,
            required_bindings: None,
        }))
    }

    pub fn child(parent: EnvironmentRef) -> EnvironmentRef {
        let module_path = parent.borrow().module_path.clone();
        let declarations = parent.borrow().declarations.clone();
        Rc::new(RefCell::new(Self {
            values: HashMap::new(),
            guard_refs: HashMap::new(),
            def_spans: HashMap::new(),
            names: HashMap::new(),
            type_bindings: HashMap::new(),
            type_bounds: HashMap::new(),
            parent: Some(parent),
            root_boundary: false,
            module: false,
            module_path,
            declarations,
            captured_by_function: false,
            required_bindings: None,
        }))
    }

    pub fn owns_storage(&self, target: &StorageRef) -> bool {
        self.values.values().any(|slot| Rc::ptr_eq(slot, target))
    }

    pub fn module_child(parent: EnvironmentRef) -> EnvironmentRef {
        let child = Self::child(parent);
        child.borrow_mut().module = true;
        child
    }

    pub fn named_module_child(parent: EnvironmentRef, name: &str) -> EnvironmentRef {
        let child = Self::module_child(parent);
        child.borrow_mut().module_path.push(name.to_owned());
        child
    }

    pub fn scoped_member_visible(&self, name: &str, caller: &Self) -> bool {
        self.declarations
            .scoped_member_visible(&self.module_path, name, &caller.module_path)
    }

    pub fn scoped_member_names(&self, caller: &Self) -> Vec<String> {
        self.declarations
            .scoped_member_names(&self.module_path, &caller.module_path)
    }

    pub fn qualified_type_name(&self, name: &str) -> String {
        rils_frontend::semantic::source_type_path(&self.module_path, name)
    }

    /// A retained function may resolve a path introduced by a later Engine evaluation.
    pub fn inaccessible_module_let(&self, path: &str) -> Option<String> {
        self.declarations
            .inaccessible_module_let(path, &self.module_path, &self.module_path)
    }

    pub fn is_direct_module_let(&self, path: &str) -> bool {
        self.declarations
            .is_direct_module_let(path, &self.module_path)
    }

    /// User declarations have their own root while sharing fallback bindings
    /// and the canonical declaration registry with the enclosing environment.
    pub fn root_with_parent(parent: EnvironmentRef) -> EnvironmentRef {
        let root = Self::child(parent);
        root.borrow_mut().root_boundary = true;
        root
    }

    pub fn set_declaration_types(
        &self,
        resolver: rils_frontend::semantic::DeclarationTypeResolver,
    ) {
        self.declarations.set_resolver(resolver);
    }

    pub fn resolve_declaration_type(&self, ty: &Type) -> Type {
        self.declarations.resolve(ty, &self.module_path)
    }

    pub fn resolve_canonical_type(&self, ty: &Type) -> Type {
        self.declarations.resolve_canonical(ty)
    }

    pub fn canonical_declaration(&self, name: &str) -> Option<Declaration> {
        self.declarations.get(name)
    }

    pub fn imported_type(&self, path: &[String]) -> Option<Declaration> {
        self.declarations.imported_type(path, &self.module_path)
    }

    pub fn is_declared_type(&self, name: &str) -> bool {
        self.declarations.is_declared_type(name)
    }

    pub fn implements_declared_trait(&self, target: &Type, required: &Type) -> bool {
        self.declarations.trait_obligation(
            &self.resolve_declaration_type(target),
            &self.resolve_declaration_type(required),
        )
    }

    pub fn copy_policy(&self) -> crate::value::copy_policy::CopyPolicy {
        self.declarations.copy_policy()
    }

    pub fn declaration_types(
        &self,
    ) -> std::sync::Arc<rils_frontend::semantic::DeclarationTypeResolver> {
        self.declarations.resolver()
    }

    pub fn resolved_variant_path(&self, path: &[String]) -> Option<Vec<String>> {
        self.declarations
            .variant_path(&path.join("::"), &self.module_path)
    }

    pub fn copy_fields_eligible(&self, target: &Type) -> bool {
        let target = self.declarations.resolve(target, &self.module_path);
        self.declarations.copy_fields_eligible(&target)
    }

    pub fn declared_value_traits(&self, name: &str) -> std::collections::HashSet<String> {
        self.declarations.declared_value_traits(name)
    }

    pub fn inaccessible_type(&self, ty: &Type) -> Option<String> {
        self.declarations.inaccessible_type(ty, &self.module_path)
    }

    pub fn set_root_boundary(&mut self, boundary: bool) {
        self.root_boundary = boundary;
    }

    pub fn is_root_boundary(&self) -> bool {
        self.root_boundary
    }

    pub fn global_root(environment: &EnvironmentRef) -> EnvironmentRef {
        let mut current = environment.clone();
        loop {
            let parent = current.borrow().parent.clone();
            let Some(parent) = parent else {
                return current;
            };
            current = parent;
        }
    }

    pub fn root(environment: &EnvironmentRef) -> EnvironmentRef {
        let mut current = environment.clone();
        loop {
            if current.borrow().root_boundary {
                return current;
            }
            let parent = current.borrow().parent.clone();
            let Some(parent) = parent else {
                return current;
            };
            current = parent;
        }
    }

    /// Resolves a canonical definition path, including modules being initialized.
    /// Only module scopes can anchor the path; ordinary local scopes must not
    /// contribute bindings to a declaration's lexical environment.
    pub fn resolve_module_environment(
        environment: &EnvironmentRef,
        path: &[String],
    ) -> Option<EnvironmentRef> {
        let path = if path.first().is_some_and(|part| part == "crate") {
            &path[1..]
        } else {
            path
        };
        let mut current = environment.clone();
        let prefix = loop {
            let scope = current.borrow();
            if scope.module && !scope.module_path.is_empty() && path.starts_with(&scope.module_path)
            {
                break scope.module_path.len();
            }
            let parent = scope.parent.clone();
            if scope.root_boundary && scope.module_path.is_empty() {
                break 0;
            }
            drop(scope);
            let Some(parent) = parent else {
                break 0;
            };
            current = parent;
        };
        for segment in &path[prefix..] {
            // A canonical path must not fall back to a parent scope's names.
            let declaration = current.borrow().names.get(segment).cloned()?;
            let Declaration::Module(module) = declaration else {
                return None;
            };
            current = module.members.clone();
        }
        Some(current)
    }

    pub fn current_module(environment: &EnvironmentRef) -> Option<EnvironmentRef> {
        let mut current = Some(environment.clone());
        while let Some(candidate) = current {
            if candidate.borrow().module {
                return Some(candidate);
            }
            current = candidate.borrow().parent.clone();
        }
        None
    }

    /// Whether a lexical scope belongs to a module or one of its descendants.
    pub fn is_within(environment: &EnvironmentRef, owner: &EnvironmentRef) -> bool {
        let mut current = Some(environment.clone());
        while let Some(scope) = current {
            if Rc::ptr_eq(&scope, owner) {
                return true;
            }
            current = scope.borrow().parent.clone();
        }
        false
    }

    pub fn parent_module(environment: &EnvironmentRef) -> Option<EnvironmentRef> {
        let current = Self::current_module(environment)?;
        if current.borrow().root_boundary {
            return None;
        }
        let mut candidate = current.borrow().parent.clone();
        while let Some(environment) = candidate {
            if environment.borrow().module {
                return Some(environment);
            }
            if environment.borrow().root_boundary {
                return Some(environment);
            }
            candidate = environment.borrow().parent.clone();
        }
        Some(Self::root(&current))
    }

    pub fn define(
        &mut self,
        name: impl Into<String>,
        value: impl Into<Binding>,
        mutable: bool,
        type_annotation: Option<Type>,
    ) {
        let name = name.into();
        let value = match value.into() {
            Binding::Value(value) => {
                self.names.remove(&name);
                value
            }
            Binding::Declaration(declaration) => {
                assert!(
                    !mutable && type_annotation.is_none(),
                    "declarations have no mutable value slot"
                );
                self.declarations.register(&declaration);
                self.values.remove(&name);
                self.names.insert(name, declaration);
                return;
            }
        };
        let native_declaration = crate::value::storage::native_declaration(&value);
        let type_annotation = type_annotation.or_else(|| match Type::of_value(&value) {
            Some(inferred @ (Type::Option(_) | Type::Result(_, _))) => Some(inferred),
            _ => native_declaration
                .as_ref()
                .map(|declaration| declaration.rils_type().clone()),
        });
        self.values.insert(
            name,
            Rc::new(RefCell::new(StorageSlot {
                native_declaration,
                value: Some(value),
                mutable,
                type_annotation,
                references: 0,
                origin: StorageOrigin::Local,
            })),
        );
    }

    pub fn define_slot(&mut self, name: String, slot: StorageRef) {
        self.names.remove(&name);
        self.values.insert(name, slot);
    }

    pub fn record_def_span(&mut self, span: crate::source::Span, name: &str) {
        if let Some(slot) = self.values.get(name) {
            self.def_spans.insert(span, slot.clone());
        }
    }

    pub fn clear_by_def_span(&self, span: crate::source::Span) -> bool {
        if let Some(slot) = self.def_spans.get(&span) {
            if let Ok(mut guard) = slot.try_borrow_mut() {
                guard.clear();
            }
            return true;
        }
        if self.root_boundary {
            return false;
        }
        self.parent
            .as_ref()
            .is_some_and(|parent| parent.borrow().clear_by_def_span(span))
    }

    pub fn module_data_slot(
        &self,
        name: &str,
        context: &crate::runtime_builtins::NativeOwnedContext,
    ) -> Result<StorageRef, String> {
        self.declarations
            .module_data_slot(name, &self.module_path, context)
    }

    pub fn data_owner(&self, path: &str) -> Option<(Vec<String>, String)> {
        self.declarations.data_owner(path, &self.module_path)
    }

    pub fn get(&self, name: &str) -> Option<Value> {
        self.slot(name).and_then(|slot| slot.borrow().read().ok())
    }

    pub fn get_declaration(&self, name: &str) -> Option<Declaration> {
        if self.values.contains_key(name) {
            return None;
        }
        self.names
            .get(name)
            .cloned()
            .or_else(|| {
                self.binding_parent(name)
                    .ok()
                    .and_then(|parent| parent.borrow().get_declaration(name))
            })
            .or_else(|| {
                name.contains("::")
                    .then(|| self.declarations.get(name))
                    .flatten()
            })
    }

    pub fn local_binding(&self, name: &str) -> Option<Binding> {
        if let Some(slot) = self.values.get(name) {
            return slot.borrow().read().ok().map(Binding::Value);
        }
        self.names.get(name).cloned().map(Binding::Declaration)
    }

    pub fn binding(&self, name: &str) -> Option<Binding> {
        if self.contains_local(name) {
            return self.local_binding(name);
        }
        self.binding_parent(name)
            .ok()
            .and_then(|parent| parent.borrow().binding(name))
            .or_else(|| {
                name.contains("::")
                    .then(|| self.declarations.get(name))
                    .flatten()
                    .map(Binding::Declaration)
            })
    }

    pub fn take(&self, name: &str) -> Result<Value, AccessError> {
        let slot = self.resolve_slot(name)?;
        slot.borrow_mut().take()
    }

    pub fn define_guard_ref(&mut self, name: String, reference: Rc<crate::value::ReferenceValue>) {
        self.guard_refs.insert(name, reference);
    }

    pub fn guard_ref(&self, name: &str) -> Option<Rc<crate::value::ReferenceValue>> {
        if let Some(reference) = self.guard_refs.get(name) {
            return Some(Rc::clone(reference));
        }
        if self.values.contains_key(name) || self.names.contains_key(name) {
            return None;
        }
        self.parent
            .as_ref()
            .and_then(|parent| parent.borrow().guard_ref(name))
    }

    pub fn slot(&self, name: &str) -> Option<StorageRef> {
        self.resolve_slot(name).ok()
    }

    fn resolve_slot(&self, name: &str) -> Result<StorageRef, AccessError> {
        if self.guard_refs.contains_key(name) {
            return Err(AccessError::Undefined);
        }
        if let Some(slot) = self.values.get(name) {
            return Ok(slot.clone());
        }
        if self.names.contains_key(name) {
            return Err(AccessError::Undefined);
        }
        self.binding_parent(name)?.borrow().resolve_slot(name)
    }

    pub fn contains_local(&self, name: &str) -> bool {
        self.values.contains_key(name) || self.names.contains_key(name)
    }

    pub fn assign(&mut self, name: &str, value: Value) -> Result<(), AssignError> {
        if self.names.contains_key(name) {
            return Err(AssignError::Immutable);
        }
        if let Some(slot) = self.values.get(name) {
            return slot.borrow_mut().assign(value);
        }
        if let Ok(parent) = self.binding_parent(name) {
            return parent.borrow_mut().assign(name, value);
        }
        Err(AssignError::Undefined)
    }

    pub fn has_local_reference(&self) -> bool {
        self.values.values().any(|slot| {
            slot.borrow()
                .value
                .as_ref()
                .is_some_and(Value::contains_reference)
        })
    }

    pub fn has_visible_reference(&self) -> bool {
        self.has_local_reference()
            || self
                .parent
                .as_ref()
                .is_some_and(|parent| parent.borrow().has_visible_reference())
    }

    /// Record a function declaration retaining this lexical environment chain. Moving
    /// its value into another binding or container does not undo the capture.
    pub fn mark_captured_by_function(&mut self) {
        self.captured_by_function = true;
        if let Some(parent) = &self.parent {
            parent.borrow_mut().mark_captured_by_function();
        }
    }

    pub fn is_captured_by_function(&self) -> bool {
        self.captured_by_function
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AccessError {
    StaticMove,
    Undefined,
    Uninitialized,
    Moved,
    Borrowed,
    PartiallyMoved,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AssignError {
    Undefined,
    Immutable,
    TypeMismatch(Type),
    OptionRequiresAnnotation,
    ReferenceEscape,
    BorrowedTarget,
}
