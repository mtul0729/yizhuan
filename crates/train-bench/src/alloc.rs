//! 基准进程的堆分配峰值统计；不依赖平台 API。
//!
//! 关闭 `alloc-stats` feature 时退化为空实现，用于排除计数分配器的
//! 原子竞争对并行耗时的影响。

#[cfg(feature = "alloc-stats")]
use std::alloc::{GlobalAlloc, Layout, System};
#[cfg(feature = "alloc-stats")]
use std::sync::atomic::{AtomicUsize, Ordering};

#[cfg(feature = "alloc-stats")]
static LIVE: AtomicUsize = AtomicUsize::new(0);
#[cfg(feature = "alloc-stats")]
static PEAK: AtomicUsize = AtomicUsize::new(0);

pub fn reset_peak() {
    #[cfg(feature = "alloc-stats")]
    PEAK.store(LIVE.load(Ordering::Relaxed), Ordering::Relaxed);
}

pub fn peak_bytes() -> usize {
    #[cfg(feature = "alloc-stats")]
    return PEAK.load(Ordering::Relaxed);
    #[cfg(not(feature = "alloc-stats"))]
    0
}

#[cfg(feature = "alloc-stats")]
fn add(bytes: usize) {
    if bytes == 0 {
        return;
    }
    let live = LIVE.fetch_add(bytes, Ordering::Relaxed) + bytes;
    let mut peak = PEAK.load(Ordering::Relaxed);
    while live > peak {
        match PEAK.compare_exchange_weak(peak, live, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => break,
            Err(observed) => peak = observed,
        }
    }
}

#[cfg(feature = "alloc-stats")]
fn sub(bytes: usize) {
    if bytes > 0 {
        LIVE.fetch_sub(bytes, Ordering::Relaxed);
    }
}

#[cfg(feature = "alloc-stats")]
pub struct CountingAllocator;

#[cfg(feature = "alloc-stats")]
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let pointer = unsafe { System.alloc(layout) };
        if !pointer.is_null() {
            add(layout.size());
        }
        pointer
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) };
        sub(layout.size());
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let next = unsafe { System.realloc(pointer, layout, new_size) };
        if !next.is_null() {
            if new_size >= layout.size() {
                add(new_size - layout.size());
            } else {
                sub(layout.size() - new_size);
            }
        }
        next
    }
}
