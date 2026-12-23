use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

pub(crate) struct TrackingAllocator;

struct ThreadAllocationState {
    allocation_count: Cell<u64>,
    allocated_bytes: Cell<u64>,
    deallocated_bytes: Cell<u64>,
    live_bytes: Cell<u64>,
    peak_live_bytes: Cell<u64>,
}

thread_local! {
    static STATE: ThreadAllocationState = const {
        ThreadAllocationState {
            allocation_count: Cell::new(0),
            allocated_bytes: Cell::new(0),
            deallocated_bytes: Cell::new(0),
            live_bytes: Cell::new(0),
            peak_live_bytes: Cell::new(0),
        }
    };
}

unsafe impl GlobalAlloc for TrackingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let pointer = unsafe { System.alloc(layout) };
        if !pointer.is_null() {
            record_allocation(layout.size() as u64);
        }
        pointer
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) };
        record_deallocation(layout.size() as u64);
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let replacement = unsafe { System.realloc(pointer, layout, new_size) };
        if !replacement.is_null() {
            let old_size = layout.size() as u64;
            let new_size = new_size as u64;
            if new_size >= old_size {
                record_allocation(new_size - old_size);
            } else {
                record_deallocation(old_size - new_size);
            }
        }
        replacement
    }
}

pub(crate) struct MeasurementStart {
    allocation_count: u64,
    allocated_bytes: u64,
    deallocated_bytes: u64,
    live_bytes: u64,
}

#[derive(Clone, Copy)]
pub(crate) struct AllocationMetrics {
    pub(crate) allocation_count: u64,
    pub(crate) allocated_bytes: u64,
    pub(crate) deallocated_bytes: u64,
    pub(crate) peak_live_bytes: u64,
}

pub(crate) fn begin_measurement() -> MeasurementStart {
    STATE.with(|state| {
        let live_bytes = state.live_bytes.get();
        state.peak_live_bytes.set(live_bytes);
        MeasurementStart {
            allocation_count: state.allocation_count.get(),
            allocated_bytes: state.allocated_bytes.get(),
            deallocated_bytes: state.deallocated_bytes.get(),
            live_bytes,
        }
    })
}

pub(crate) fn finish_measurement(start: MeasurementStart) -> AllocationMetrics {
    STATE.with(|state| AllocationMetrics {
        allocation_count: state.allocation_count.get() - start.allocation_count,
        allocated_bytes: state.allocated_bytes.get() - start.allocated_bytes,
        deallocated_bytes: state.deallocated_bytes.get() - start.deallocated_bytes,
        peak_live_bytes: state.peak_live_bytes.get().saturating_sub(start.live_bytes),
    })
}

fn record_allocation(bytes: u64) {
    let _ = STATE.try_with(|state| {
        state
            .allocation_count
            .set(state.allocation_count.get().wrapping_add(1));
        state
            .allocated_bytes
            .set(state.allocated_bytes.get().wrapping_add(bytes));
        let live_bytes = state.live_bytes.get().wrapping_add(bytes);
        state.live_bytes.set(live_bytes);
        if live_bytes > state.peak_live_bytes.get() {
            state.peak_live_bytes.set(live_bytes);
        }
    });
}

fn record_deallocation(bytes: u64) {
    let _ = STATE.try_with(|state| {
        state
            .deallocated_bytes
            .set(state.deallocated_bytes.get().wrapping_add(bytes));
        state
            .live_bytes
            .set(state.live_bytes.get().saturating_sub(bytes));
    });
}
