//! Optional process-wide control of the standalone PartitionAlloc malloc shim.
//! Enabling the `moli_pa_thread_cache` feature leaves allocator settings intact.
//! A process owner may opt in once using [`enable_thread_cache`]. This uses
//! Chromium's foreground renderer size limit for the entire process. See
//! `tools/moli/partition-alloc.md` for the matching archive and startup example.

use std::time::Duration;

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

/// Enable the thread cache in a standalone executable at process startup.
///
/// # Safety
///
/// The executable must exclusively own the linked PA malloc shim and its
/// thread cache indices for the whole process lifetime. Call from the main
/// thread before starting workers, creating V8 platforms or using any other
/// allocator configuration or cache maintenance API. Never call from an
/// allocator hook, a library loaded by another host, or a post-fork child.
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
