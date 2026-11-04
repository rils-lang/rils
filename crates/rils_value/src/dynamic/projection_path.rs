//! Short operation-scoped paths stay inline; arbitrarily deep paths can spill.
use std::ops::Deref;

use super::DynamicPathStep;

const INLINE_STEPS: usize = 4;

#[derive(Clone)]
pub(super) enum ProjectionPath {
    Inline {
        steps: [DynamicPathStep; INLINE_STEPS],
        length: usize,
    },
    Heap(Vec<DynamicPathStep>),
}

impl ProjectionPath {
    pub(super) fn new() -> Self {
        Self::Inline {
            steps: [DynamicPathStep::Some; INLINE_STEPS],
            length: 0,
        }
    }

    pub(super) fn appended(&self, step: DynamicPathStep) -> Self {
        if self.len() < INLINE_STEPS {
            let mut path = self.clone();
            path.push(step);
            path
        } else {
            // Reserve the appended step too: cloning a Vec then pushing would
            // allocate twice whenever the clone has exactly length capacity.
            let mut steps = Vec::with_capacity(self.len() + 1);
            steps.extend_from_slice(self);
            steps.push(step);
            Self::Heap(steps)
        }
    }

    pub(super) fn push(&mut self, step: DynamicPathStep) {
        self.extend_from_slice(&[step]);
    }

    pub(super) fn extend_from_slice(&mut self, suffix: &[DynamicPathStep]) {
        match self {
            Self::Inline { steps, length } if suffix.len() <= INLINE_STEPS - *length => {
                steps[*length..*length + suffix.len()].copy_from_slice(suffix);
                *length += suffix.len();
            }
            Self::Inline { steps, length } => {
                let mut heap = Vec::with_capacity((*length + suffix.len()).max(INLINE_STEPS * 2));
                heap.extend_from_slice(&steps[..*length]);
                heap.extend_from_slice(suffix);
                *self = Self::Heap(heap);
            }
            Self::Heap(steps) => steps.extend_from_slice(suffix),
        }
    }
}

impl From<&[DynamicPathStep]> for ProjectionPath {
    fn from(steps: &[DynamicPathStep]) -> Self {
        let mut path = Self::new();
        path.extend_from_slice(steps);
        path
    }
}

impl Deref for ProjectionPath {
    type Target = [DynamicPathStep];

    fn deref(&self) -> &Self::Target {
        match self {
            Self::Inline { steps, length } => &steps[..*length],
            Self::Heap(steps) => steps,
        }
    }
}
