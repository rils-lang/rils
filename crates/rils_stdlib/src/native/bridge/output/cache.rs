//! A plan group owns entries; recursive dependencies only borrow the group.
use std::{
    any::{Any, TypeId},
    cell::{OnceCell, RefCell},
    collections::{HashMap, HashSet},
    rc::{Rc, Weak},
};

use super::{DynamicLayout, DynamicValue, NativeOutput, OutputContext, OutputPlan};

#[derive(Default)]
struct Group {
    entries: RefCell<HashMap<TypeId, Rc<dyn Any>>>,
    transaction: RefCell<Option<Vec<TypeId>>>,
}

struct Entry<T> {
    ready: OnceCell<Rc<OutputPlan<T>>>,
}

enum Link<T> {
    Ready(Rc<OutputPlan<T>>),
    Pending(Weak<Entry<T>>),
}

/// A prepared dependency, possibly reserved before its converter is ready.
/// External handles retain their entire group. During preparation dependencies
/// borrow that group; call `retain` when storing a dependency in a lazy result.
pub struct OutputRef<T> {
    link: Link<T>,
    group: Option<Weak<Group>>,
    owner: Option<Rc<Group>>,
}

impl<T> Clone for OutputRef<T> {
    fn clone(&self) -> Self {
        Self {
            link: match &self.link {
                Link::Ready(plan) => Link::Ready(plan.clone()),
                Link::Pending(entry) => Link::Pending(entry.clone()),
            },
            group: self.group.clone(),
            owner: self.owner.clone(),
        }
    }
}

impl<T> From<OutputPlan<T>> for OutputRef<T> {
    fn from(plan: OutputPlan<T>) -> Self {
        Self {
            link: Link::Ready(Rc::new(plan)),
            group: None,
            owner: None,
        }
    }
}

impl<T> OutputRef<T> {
    fn ready(&self) -> Result<Rc<OutputPlan<T>>, String> {
        match &self.link {
            Link::Ready(plan) => Ok(plan.clone()),
            Link::Pending(entry) => entry
                .upgrade()
                .ok_or("native output plan was released")?
                .ready
                .get()
                .cloned()
                .ok_or_else(|| "native output plan is not ready".into()),
        }
    }

    pub fn layout(&self) -> Result<Rc<DynamicLayout>, String> {
        Ok(self.ready()?.layout().clone())
    }

    pub fn encode(&self, value: T) -> Result<DynamicValue, String> {
        match &self.link {
            Link::Ready(plan) => plan.encode(value),
            Link::Pending(_) => self.ready()?.encode(value),
        }
    }

    /// Promote a preparation dependency before it escapes in a lazy value.
    pub fn retain(&self) -> Result<Self, String> {
        let mut retained = self.clone();
        let Some(group) = &self.group else {
            return Ok(retained);
        };
        let group = group
            .upgrade()
            .ok_or("native output plan group was released")?;
        if group.transaction.borrow().is_some() {
            return Err("cannot retain native output dependencies during preparation".into());
        }
        retained.owner = Some(group);
        Ok(retained)
    }

    pub fn same_plan(&self, other: &Self) -> bool {
        matches!((self.ready(), other.ready()), (Ok(left), Ok(right)) if Rc::ptr_eq(&left, &right))
    }
}

/// Reusable within one declaration context. Failed or panicking preparation
/// rolls back all entries created by that attempt, including cyclic children.
#[derive(Default)]
pub struct OutputPlans {
    group: Rc<Group>,
    registering: RefCell<Option<HashSet<TypeId>>>,
}

impl OutputPlans {
    pub fn register<T: NativeOutput>(&self, context: &impl OutputContext) -> Result<(), String> {
        let root = self.registering.borrow().is_none();
        let _registration = Registration {
            active: &self.registering,
            root,
        };
        if !self
            .registering
            .borrow_mut()
            .get_or_insert_with(HashSet::new)
            .insert(TypeId::of::<T>())
        {
            return Ok(());
        }
        T::register(context)
    }

    pub fn plan<T: NativeOutput>(
        &self,
        context: &impl OutputContext,
    ) -> Result<OutputRef<T>, String> {
        let key = TypeId::of::<T>();
        let external = self.group.transaction.borrow().is_none();
        let existing = self.group.entries.borrow().get(&key).cloned();
        let entry = if let Some(entry) = existing {
            entry
                .downcast::<Entry<T>>()
                .map_err(|_| "conflicting native output plan cache entry")?
        } else {
            if external {
                self.register::<T>(context)?;
            }
            let mut transaction = Transaction::new(&self.group);
            let entry = Rc::new(Entry {
                ready: OnceCell::new(),
            });
            self.group.entries.borrow_mut().insert(key, entry.clone());
            self.group
                .transaction
                .borrow_mut()
                .as_mut()
                .unwrap()
                .push(key);
            let plan = T::prepare(context)?;
            super::super::check_type::<T>(plan.layout())?;
            let _ = entry.ready.set(Rc::new(plan));
            transaction.committed = true;
            entry
        };
        Ok(OutputRef {
            link: match entry.ready.get() {
                Some(plan) => Link::Ready(plan.clone()),
                None => Link::Pending(Rc::downgrade(&entry)),
            },
            group: Some(Rc::downgrade(&self.group)),
            owner: external.then(|| self.group.clone()),
        })
    }
}

struct Registration<'a> {
    active: &'a RefCell<Option<HashSet<TypeId>>>,
    root: bool,
}
impl Drop for Registration<'_> {
    fn drop(&mut self) {
        if self.root {
            *self.active.borrow_mut() = None;
        }
    }
}

struct Transaction<'a> {
    group: &'a Group,
    start: usize,
    root: bool,
    committed: bool,
}

impl<'a> Transaction<'a> {
    fn new(group: &'a Group) -> Self {
        let mut active = group.transaction.borrow_mut();
        let root = active.is_none();
        let start = active.get_or_insert_with(Vec::new).len();
        Self {
            group,
            start,
            root,
            committed: false,
        }
    }
}

impl Drop for Transaction<'_> {
    fn drop(&mut self) {
        let removed = {
            let mut active = self.group.transaction.borrow_mut();
            let removed = if self.committed {
                Vec::new()
            } else {
                active.as_mut().unwrap().split_off(self.start)
            };
            if self.root {
                *active = None;
            }
            removed
        };
        // Drop converters outside the cache borrow (custom destructors may reenter).
        let removed = removed
            .into_iter()
            .filter_map(|key| self.group.entries.borrow_mut().remove(&key))
            .collect::<Vec<_>>();
        drop(removed);
    }
}
