//! Layout domains own nodes. Internal edges never own a domain.
use std::{
    any::Any,
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::{Rc, Weak},
};

use super::{DropKind, DynamicLayout, LayoutNode};
use rils_syntax::Type;

/// An immutable, owned declaration snapshot. Implementations must not capture
/// the layout context or runtime values; a context is supplied for each query.
pub trait LayoutSource: Any {
    fn layout(&self, ty: &Type, context: &LayoutContext) -> Result<Rc<DynamicLayout>, String>;

    /// Compare finite declaration contracts without instantiating descendants.
    /// Distinct custom sources are incompatible unless they establish this proof.
    fn equivalent(&self, _other: &dyn LayoutSource, _ty: &Type) -> bool {
        false
    }
}

#[derive(Clone)]
pub struct LayoutContext {
    domain: Rc<LayoutDomain>,
    source: Rc<dyn LayoutSource>,
}

impl LayoutContext {
    pub fn new(source: Rc<dyn LayoutSource>) -> Self {
        Self {
            domain: LayoutDomain::new(),
            source,
        }
    }

    pub fn resolve(&self, ty: &Type) -> Result<Rc<DynamicLayout>, String> {
        self.domain
            .resolve(self.domain.reserve(ty, Some(self.source.clone())))
    }

    pub fn defer(&self, ty: &Type) -> DeferredLayout {
        let index = self.domain.reserve(ty, Some(self.source.clone()));
        DeferredLayout {
            owner: self.domain.clone(),
            link: self.domain.link(index),
        }
    }

    pub fn domain(&self) -> &Rc<LayoutDomain> {
        &self.domain
    }
}

/// An external deferred handle owns its domain even before a node is ready.
pub struct DeferredLayout {
    owner: Rc<LayoutDomain>,
    pub(super) link: LayoutLink,
}

impl DeferredLayout {
    pub fn rils_type(&self) -> &Type {
        &self.link.ty
    }
    pub fn resolve(&self) -> Result<Rc<DynamicLayout>, String> {
        self.owner.resolve(self.link.index)
    }
}

#[derive(Clone)]
pub(super) struct LayoutLink {
    domain: Weak<LayoutDomain>,
    index: usize,
    ty: Rc<Type>,
}

impl LayoutLink {
    pub(super) fn rils_type(&self) -> &Type {
        &self.ty
    }
    pub(super) fn resolve(&self) -> Result<Rc<DynamicLayout>, String> {
        self.domain
            .upgrade()
            .ok_or("layout domain has been released")?
            .resolve(self.index)
    }
    pub(super) fn source(&self) -> Option<Rc<dyn LayoutSource>> {
        self.domain.upgrade()?.entry(self.index).source.clone()
    }
}

enum State {
    Pending,
    Resolving,
    Ready(Rc<LayoutNode>),
    Failed(String),
}

struct Entry {
    ty: Rc<Type>,
    source: Option<Rc<dyn LayoutSource>>,
    state: RefCell<State>,
    external: RefCell<Weak<DynamicLayout>>,
}

/// All cached nodes are released with the last external layout/context handle.
/// Ready inline edges retain node data only; delayed edges contain domain indices.
pub struct LayoutDomain {
    identity: u64,
    entries: RefCell<Vec<Rc<Entry>>>,
    types: RefCell<HashMap<(usize, Type), usize>>,
    imports: RefCell<HashMap<(u64, usize), usize>>,
}

impl LayoutDomain {
    fn new() -> Rc<Self> {
        thread_local! { static NEXT: Cell<u64> = const { Cell::new(1) }; }
        let identity = NEXT.with(|counter| {
            let identity = counter.get();
            counter.set(
                identity
                    .checked_add(1)
                    .expect("layout domain identities exhausted"),
            );
            identity
        });
        Rc::new(Self {
            identity,
            entries: RefCell::new(Vec::new()),
            types: RefCell::new(HashMap::new()),
            imports: RefCell::new(HashMap::new()),
        })
    }

    pub fn node_count(&self) -> usize {
        self.entries.borrow().len()
    }

    fn entry(&self, index: usize) -> Rc<Entry> {
        self.entries.borrow()[index].clone()
    }

    fn reserve(&self, ty: &Type, source: Option<Rc<dyn LayoutSource>>) -> usize {
        let key = source
            .as_ref()
            .map(|source| (Rc::as_ptr(source) as *const () as usize, ty.clone()));
        if let Some(index) = key
            .as_ref()
            .and_then(|key| self.types.borrow().get(key).copied())
        {
            return index;
        }
        let index = self.append(ty, source);
        if let Some(key) = key {
            self.types.borrow_mut().insert(key, index);
        }
        index
    }

    fn append(&self, ty: &Type, source: Option<Rc<dyn LayoutSource>>) -> usize {
        let mut entries = self.entries.borrow_mut();
        let index = entries.len();
        entries.push(Rc::new(Entry {
            ty: Rc::new(ty.clone()),
            source,
            state: RefCell::new(State::Pending),
            external: RefCell::new(Weak::new()),
        }));
        index
    }

    fn link(self: &Rc<Self>, index: usize) -> LayoutLink {
        LayoutLink {
            domain: Rc::downgrade(self),
            index,
            ty: self.entry(index).ty.clone(),
        }
    }

    fn handle(
        self: &Rc<Self>,
        index: usize,
        node: Rc<LayoutNode>,
        owned: bool,
    ) -> Rc<DynamicLayout> {
        let entry = self.entry(index);
        if owned && let Some(handle) = entry.external.borrow().upgrade() {
            return handle;
        }
        let handle = Rc::new(DynamicLayout {
            node,
            domain: Rc::downgrade(self),
            owner: owned.then(|| self.clone()),
            index,
        });
        if owned {
            *entry.external.borrow_mut() = Rc::downgrade(&handle);
        }
        handle
    }

    fn resolve(self: &Rc<Self>, index: usize) -> Result<Rc<DynamicLayout>, String> {
        let entry = self.entry(index);
        match &*entry.state.borrow() {
            State::Ready(node) => return Ok(self.handle(index, node.clone(), true)),
            State::Failed(error) => return Err(error.clone()),
            State::Resolving => {
                return Err(format!(
                    "recursive inline layout dependency for {}",
                    entry.ty
                ));
            }
            State::Pending => {}
        }
        let source = entry
            .source
            .clone()
            .ok_or("layout node has no declaration source")?;
        *entry.state.borrow_mut() = State::Resolving;
        let guard = ResolvingGuard(entry.clone());
        let context = LayoutContext {
            domain: self.clone(),
            source: source.clone(),
        };
        let result = source.layout(&entry.ty, &context).and_then(|layout| {
            if layout.rils_type() != entry.ty.as_ref() {
                return Err(format!(
                    "native layout provider returned {} for requested {}",
                    layout.rils_type(),
                    entry.ty
                ));
            }
            let origin = layout
                .domain
                .upgrade()
                .ok_or("layout domain has been released")?;
            self.imports
                .borrow_mut()
                .insert((origin.identity, layout.index), index);
            self.rehome(&layout.node)
        });
        match result {
            Ok(node) => {
                let node = Rc::new(node);
                *entry.state.borrow_mut() = State::Ready(node.clone());
                drop(guard);
                Ok(self.handle(index, node, true))
            }
            Err(error) => {
                *entry.state.borrow_mut() = State::Failed(error.clone());
                Err(error)
            }
        }
    }

    fn import(self: &Rc<Self>, layout: &DynamicLayout) -> Result<Rc<DynamicLayout>, String> {
        let origin = layout
            .domain
            .upgrade()
            .ok_or("layout domain has been released")?;
        if Rc::ptr_eq(self, &origin) {
            return Ok(self.handle(layout.index, layout.node.clone(), false));
        }
        let key = (origin.identity, layout.index);
        if let Some(index) = self.imports.borrow().get(&key).copied() {
            let entry = self.entry(index);
            return match &*entry.state.borrow() {
                State::Ready(node) => Ok(self.handle(index, node.clone(), false)),
                _ => Err("recursive inline layout import".into()),
            };
        }
        let source = origin.entry(layout.index).source.clone();
        let index = self.append(layout.rils_type(), source);
        self.imports.borrow_mut().insert(key, index);
        let node = Rc::new(self.rehome(&layout.node)?);
        *self.entry(index).state.borrow_mut() = State::Ready(node.clone());
        Ok(self.handle(index, node, false))
    }

    fn import_link(self: &Rc<Self>, link: &LayoutLink) -> Result<LayoutLink, String> {
        let origin = link
            .domain
            .upgrade()
            .ok_or("layout domain has been released")?;
        if Rc::ptr_eq(self, &origin) {
            return Ok(link.clone());
        }
        let source_entry = origin.entry(link.index);
        let index = if let Some(source) = &source_entry.source {
            self.reserve(&link.ty, Some(source.clone()))
        } else {
            self.import(origin.resolve(link.index)?.as_ref())?.index
        };
        Ok(self.link(index))
    }

    fn rehome(self: &Rc<Self>, node: &LayoutNode) -> Result<LayoutNode, String> {
        let mut node = node.clone();
        node.drop_kind = match &node.drop_kind {
            DropKind::Rust { .. } => node.drop_kind.clone(),
            DropKind::Option { item, item_offset } => DropKind::Option {
                item: self.import(item)?,
                item_offset: *item_offset,
            },
            DropKind::Array {
                item,
                length,
                stride,
            } => DropKind::Array {
                item: self.import(item)?,
                length: *length,
                stride: *stride,
            },
            DropKind::Record(record) => {
                let mut record = (**record).clone();
                for field in &mut record.fields {
                    field.layout = self.import(&field.layout)?;
                }
                DropKind::Record(Rc::new(record))
            }
            DropKind::Variant(variant) => {
                let mut variant = (**variant).clone();
                variant.alternatives = variant
                    .alternatives
                    .iter()
                    .map(|layout| self.import(layout))
                    .collect::<Result<_, _>>()?;
                DropKind::Variant(Rc::new(variant))
            }
            DropKind::Sequence { item, backend } => DropKind::Sequence {
                item: self.import_link(item)?,
                backend: *backend,
            },
        };
        Ok(node)
    }
}

struct ResolvingGuard(Rc<Entry>);
impl Drop for ResolvingGuard {
    fn drop(&mut self) {
        let mut state = self.0.state.borrow_mut();
        if matches!(*state, State::Resolving) {
            *state = State::Failed("layout resolution was interrupted".into());
        }
    }
}

impl DynamicLayout {
    pub(super) fn retain_handle(layout: Rc<Self>) -> Rc<Self> {
        if layout.owner.is_some() {
            layout
        } else {
            layout.retained()
        }
    }
    pub(super) fn from_node(node: LayoutNode) -> Rc<Self> {
        let domain = LayoutDomain::new();
        let index = domain.append(&node.rils_type, None);
        let node = Rc::new(
            domain
                .rehome(&node)
                .expect("layout operands retain their domains"),
        );
        *domain.entry(index).state.borrow_mut() = State::Ready(node.clone());
        domain.handle(index, node, true)
    }

    /// Retain this node's immutable layout domain independently of its current owner.
    pub fn retained(&self) -> Rc<Self> {
        let domain = self
            .owner
            .clone()
            .or_else(|| self.domain.upgrade())
            .expect("borrowed layout retains its domain");
        domain.handle(self.index, self.node.clone(), true)
    }

    pub fn domain(&self) -> Rc<LayoutDomain> {
        self.owner
            .clone()
            .or_else(|| self.domain.upgrade())
            .expect("live layout domain")
    }

    pub(super) fn link(&self) -> LayoutLink {
        self.domain().link(self.index)
    }
    /// Identity of immutable layout data, including the record's slot order.
    pub fn same_node(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.node, &other.node)
    }

    pub(super) fn identity(&self) -> (u64, usize) {
        (self.domain().identity, self.index)
    }
}
