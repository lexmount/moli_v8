//! PartitionAlloc for standalone CLI processes and embedded SDKs.
//!
//! Desktop apps own their PA malloc shim. Android wraps calls in the SDK
//! shared object. iOS and OHOS expose a private Rust heap for static SDKs.
//! See `tools/moli/partition-alloc.md` for startup and maintenance.

use std::time::Duration;

/// Install as the global allocator in the final Rust binary or SDK. The
/// shim handles system allocations on glibc and macOS. External archives
/// without the PA bridge keep using the system allocator.
#[cfg(not(moli_v8_pa_rust_allocator))]
pub use std::alloc::System as Allocator;

/// Route Rust to the Windows UCRT shim or a static SDK's private heap.
/// Only pass pointers allocated through this allocator back to it.
#[cfg(moli_v8_pa_rust_allocator)]
pub struct Allocator;

#[cfg(moli_v8_pa_rust_allocator)]
mod private {
  use super::Allocator;
  use std::alloc::{GlobalAlloc, Layout, System};
  use std::ffi::c_void;

  unsafe extern "C" {
    fn moli_v8_pa_alloc_v1(size: usize, alignment: usize) -> *mut c_void;
    fn moli_v8_pa_free_v1(ptr: *mut c_void, alignment: usize);
  }

  // Bounded by kMaxSupportedAlignment in the matching C++ bridge.
  const MAX_ALIGNMENT: usize = 512 * 1024;

  // SAFETY: both methods select the same heap solely from the allocation's
  // layout. The default realloc copies between allocations of equal alignment.
  // PA's thread-safe partition outlives all allocations and never unwinds.
  unsafe impl GlobalAlloc for Allocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
      if layout.align() > MAX_ALIGNMENT {
        // SAFETY: GlobalAlloc requires a valid, nonzero layout.
        return unsafe { System.alloc(layout) };
      }
      // SAFETY: the bridge supports this alignment and returns null on OOM.
      unsafe { moli_v8_pa_alloc_v1(layout.size(), layout.align()).cast() }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
      if layout.align() > MAX_ALIGNMENT {
        // SAFETY: alloc used System for this layout.
        unsafe { System.dealloc(ptr, layout) };
      } else {
        // SAFETY: alloc obtained this live pointer from the same root.
        unsafe { moli_v8_pa_free_v1(ptr.cast(), layout.align()) };
      }
    }
  }
}

/// Why this process did not acquire the thread cache.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EnableError {
  /// This target or the linked archive does not provide the GN-built bridge.
  Unavailable,
  /// The shim already has a memory policy or this API was already called.
  AlreadyConfigured,
}

/// Sole owner of the periodic purge schedule. Dropping this value does not
/// undo the process-wide configuration, which is permanent.
#[must_use = "long-running applications should schedule periodic purges"]
pub struct ThreadCache {
  // Only returned by a successful initialization. No PA address or C++
  // object layout crosses this ABI. Unsupported archives never link it.
  next_us: unsafe extern "C" fn() -> i64,
  periodic: unsafe extern "C" fn(),
  purge_all: unsafe extern "C" fn(),
}

/// Acquire maintenance ownership. On mobile the cache is initialized at
/// shared object load or at private partition creation.
///
/// # Safety
///
/// With a process-wide shim or a Windows CLI, call on the main thread
/// before starting workers. A mobile SDK must exclusively own its linked
/// PA instance and keep it loaded for the lifetime of its threads. Never
/// call from an allocator hook or a post-fork child. Do not run another
/// configurator or purge schedule against the same PA instance.
pub unsafe fn enable_thread_cache() -> Result<ThreadCache, EnableError> {
  #[cfg(not(moli_v8_pa_thread_cache_v1))]
  {
    Err(EnableError::Unavailable)
  }

  #[cfg(moli_v8_pa_thread_cache_v1)]
  {
    use std::sync::atomic::{AtomicBool, Ordering};
    unsafe extern "C" {
      fn moli_v8_pa_enable_v1() -> bool;
      fn moli_v8_pa_next_purge_us_v1() -> i64;
      fn moli_v8_pa_periodic_purge_v1();
      fn moli_v8_pa_purge_all_v1();
    }
    static CLAIMED: AtomicBool = AtomicBool::new(false);
    // SAFETY: the caller guarantees exclusive process ownership and a
    // single-threaded startup. The claim prevents repeated local attempts.
    if CLAIMED.swap(true, Ordering::AcqRel)
      || !unsafe { moli_v8_pa_enable_v1() }
    {
      return Err(EnableError::AlreadyConfigured);
    }
    Ok(ThreadCache {
      next_us: moli_v8_pa_next_purge_us_v1,
      periodic: moli_v8_pa_periodic_purge_v1,
      purge_all: moli_v8_pa_purge_all_v1,
    })
  }
}

impl ThreadCache {
  /// Return PA's next recommended delay. Apply a startup minimum before the
  /// first purge, as the initial interval may be zero. Read after each purge.
  pub fn next_purge_delay(&self) -> Duration {
    // SAFETY: this token exists only after cache initialization. Mutations
    // of the scheduling state require exclusive access to the token.
    let micros = unsafe { (self.next_us)() };
    Duration::from_micros(micros.max(0) as u64)
  }

  /// Perform one iteration of the adaptive, process-wide purge schedule.
  pub fn run_periodic_purge(&mut self) {
    // SAFETY: this is the only token and the call requires exclusive access.
    unsafe { (self.periodic)() }
  }

  /// Request a purge under memory pressure. Only this thread drains
  /// synchronously. Other threads observe a request on later activity.
  pub fn request_purge(&mut self) {
    // SAFETY: this is the only token and the call requires exclusive access.
    unsafe { (self.purge_all)() }
  }
}
