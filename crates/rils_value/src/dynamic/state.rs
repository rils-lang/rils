//! Sparse ownership state, kept outside the value's physical payload.
use std::collections::BTreeMap;

use super::DynamicPathStep;

#[derive(Clone, Default)]
pub(super) enum InitState {
    #[default]
    Empty,
    Full,
    Partial {
        prefix: Option<usize>,
        start: usize,
        children: BTreeMap<DynamicPathStep, Self>,
    },
}

impl InitState {
    pub(super) fn is_live(&self) -> bool {
        !matches!(self, Self::Empty)
    }

    pub(super) fn is_full(&self) -> bool {
        matches!(self, Self::Full)
    }

    /// A conservative proof for an aggregate prefix, without creating views.
    /// Nested sequences still require their own ownership checks.
    pub(super) fn has_complete_prefix(&self, length: usize) -> bool {
        match self {
            Self::Full => true,
            Self::Empty => false,
            Self::Partial {
                prefix,
                start,
                children,
            } => {
                if prefix.is_some_and(|end| *start != 0 || length > end) {
                    return length == 0;
                }
                children.iter().all(|(step, child)| match step {
                    DynamicPathStep::Field(index) if *index < length => child.is_full(),
                    _ => true,
                })
            }
        }
    }

    pub(super) fn child(&self, step: DynamicPathStep) -> &Self {
        match self {
            Self::Partial {
                prefix,
                start,
                children,
            } => children
                .get(&step)
                .unwrap_or_else(|| Self::default_child(*prefix, *start, step)),
            state => state,
        }
    }

    /// Prove that every top-level field in a range is live. A partially moved
    /// child still owns a slot; only an Empty exception invalidates this proof.
    /// Ranges outside the default live interval may need a per-slot fallback.
    pub(super) fn has_live_fields(&self, range: std::ops::Range<usize>) -> bool {
        if range.is_empty() {
            return true;
        }
        match self {
            Self::Full => true,
            Self::Empty => false,
            Self::Partial {
                prefix,
                start,
                children,
            } => {
                prefix.is_none_or(|end| *start <= range.start && range.end <= end)
                    && children
                        .range(
                            DynamicPathStep::Field(range.start)..DynamicPathStep::Field(range.end),
                        )
                        .all(|(_, child)| child.is_live())
            }
        }
    }

    /// A missing exception denotes a fully initialized child. Callers validate
    /// the physical path before changing its ownership state.
    pub(super) fn replace(&mut self, path: &[DynamicPathStep], value: Self) -> Self {
        let Some((&step, rest)) = path.split_first() else {
            return std::mem::replace(self, value);
        };
        assert!(self.is_live(), "cannot initialize through a moved parent");
        if matches!(self, Self::Full) {
            if rest.is_empty() && value.is_full() {
                return Self::Full;
            }
            *self = Self::Partial {
                prefix: None,
                start: 0,
                children: BTreeMap::new(),
            };
        }
        let Self::Partial {
            prefix,
            start,
            children,
        } = self
        else {
            unreachable!()
        };
        if rest.is_empty()
            && let (Some(length), DynamicPathStep::Field(index)) = (prefix.as_mut(), step)
        {
            if index == *length && value.is_full() && !children.contains_key(&step) {
                *length += 1;
                return Self::Empty;
            }
            if index.checked_add(1) == Some(*start)
                && value.is_full()
                && !children.contains_key(&step)
            {
                *start -= 1;
                return Self::Empty;
            }
            if index == *start
                && index < *length
                && !value.is_live()
                && !children.contains_key(&step)
            {
                *start += 1;
                return Self::Full;
            }
            if index.checked_add(1) == Some(*length)
                && !value.is_live()
                && !children.contains_key(&step)
            {
                *length -= 1;
                return Self::Full;
            }
        }
        let default = Self::default_child(*prefix, *start, step);
        let child = children.entry(step).or_insert_with(|| default.clone());
        let previous = child.replace(rest, value);
        if (child.is_full() && default.is_full()) || (!child.is_live() && !default.is_live()) {
            children.remove(&step);
        }
        if let Some(length) = prefix {
            while children
                .get(&DynamicPathStep::Field(*length))
                .is_some_and(Self::is_full)
            {
                children.remove(&DynamicPathStep::Field(*length));
                *length += 1;
            }
            while *length > *start
                && children
                    .get(&DynamicPathStep::Field(*length - 1))
                    .is_some_and(|state| !state.is_live())
            {
                *length -= 1;
                children.remove(&DynamicPathStep::Field(*length));
            }
            while *start > 0
                && children
                    .get(&DynamicPathStep::Field(*start - 1))
                    .is_some_and(Self::is_full)
            {
                *start -= 1;
                children.remove(&DynamicPathStep::Field(*start));
            }
            while *start < *length
                && children
                    .get(&DynamicPathStep::Field(*start))
                    .is_some_and(|state| !state.is_live())
            {
                children.remove(&DynamicPathStep::Field(*start));
                *start += 1;
            }
        } else if children.is_empty() {
            *self = Self::Full;
        }
        previous
    }

    pub(super) fn take_child(&mut self, step: DynamicPathStep) -> Self {
        self.replace(&[step], Self::Empty)
    }

    /// Only for consuming traversal; the traversal cursor tracks visited children.
    pub(super) fn consume_child(&mut self, step: DynamicPathStep) -> Self {
        match self {
            Self::Partial {
                prefix,
                start,
                children,
            } => children
                .remove(&step)
                .unwrap_or_else(|| Self::default_child(*prefix, *start, step).clone()),
            Self::Full => Self::Full,
            Self::Empty => Self::Empty,
        }
    }

    fn default_child(prefix: Option<usize>, start: usize, step: DynamicPathStep) -> &'static Self {
        if let Some(length) = prefix {
            if !matches!(step, DynamicPathStep::Field(index) if index >= start && index < length) {
                return &Self::Empty;
            }
        }
        &Self::Full
    }

    pub(super) fn prefix(length: usize) -> Self {
        Self::Partial {
            prefix: Some(length),
            start: 0,
            children: BTreeMap::new(),
        }
    }

    pub(super) fn field_limit(&self, capacity: usize) -> usize {
        self.field_range(capacity).end
    }

    pub(super) fn field_range(&self, capacity: usize) -> std::ops::Range<usize> {
        match self {
            Self::Empty => 0..0,
            Self::Partial {
                prefix: Some(end),
                start,
                children,
            } => {
                let (mut first, mut last) = if start < end {
                    (*start, *end)
                } else {
                    (capacity, 0)
                };
                for (step, state) in children {
                    if let DynamicPathStep::Field(index) = step
                        && state.is_live()
                    {
                        first = first.min(*index);
                        last = last.max(index + 1);
                    }
                }
                first.min(last)..last.min(capacity)
            }
            _ => 0..capacity,
        }
    }

    /// Build the post-move sparse state before touching any payload bytes.
    pub(super) fn relocated(&self, source: std::ops::Range<usize>, destination: usize) -> Self {
        let Self::Partial {
            prefix: Some(prefix),
            start,
            children,
        } = self
        else {
            unreachable!("buffer state")
        };
        let end = destination + source.len();
        let mut output = Self::prefix((*prefix).max(end));
        let Self::Partial {
            children: moved,
            start: next_start,
            ..
        } = &mut output
        else {
            unreachable!()
        };
        *next_start = (*start).min(destination);
        for (&step, state) in children {
            let DynamicPathStep::Field(index) = step else {
                unreachable!("buffer field")
            };
            let target = if source.contains(&index) {
                destination + index - source.start
            } else if (destination..end).contains(&index) {
                continue;
            } else {
                index
            };
            moved.insert(DynamicPathStep::Field(target), state.clone());
        }
        let source_range = source.clone();
        for index in source {
            if !(destination..end).contains(&index) {
                output.replace(&[DynamicPathStep::Field(index)], Self::Empty);
            }
        }
        for index in destination..*start {
            if !(destination..end).contains(&index) {
                let step = DynamicPathStep::Field(index);
                let state = if source_range.contains(&index) {
                    Self::Empty
                } else {
                    self.child(step).clone()
                };
                output.replace(&[step], state);
            }
        }
        // The intervening region, if any, was not part of this move.
        for index in *prefix..destination {
            let step = DynamicPathStep::Field(index);
            // Existing sparse live slots in this gap are unrelated to the move.
            let state = if source_range.contains(&index) {
                Self::Empty
            } else {
                self.child(step).clone()
            };
            output.replace(&[step], state);
        }
        output
    }
}
