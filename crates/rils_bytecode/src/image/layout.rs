//! Link-time target-platform layout table and per-function linear frame plans.
//!
//! All sizes, alignments, field offsets, drop-flag bitmaps, and borrow-header
//! indices are computed exclusively at link time from the portable logical types
//! stored in `.rilbc` v9 (`SECTION_CANONICAL_TYPES`).

mod frame_plan;
mod table;

pub use frame_plan::{DropLocalEntry, FramePlan, SlotPlan};
pub use rils_native::LayoutId;
pub use table::{FieldLayout, LayoutFlags, LayoutTable, VariantCaseLayout, VmLayout, VmLayoutKind};
