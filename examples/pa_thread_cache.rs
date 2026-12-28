// Run as a standalone example in a dedicated test build of moli_v8.
// Pass exactly one expected status, either "enabled" or "unavailable".
use std::sync::{Arc, Barrier};
use std::time::Duration;
use v8::partition_alloc::{EnableError, enable_thread_cache};

#[global_allocator]
static ALLOCATOR: v8::partition_alloc::Allocator =
  v8::partition_alloc::Allocator;

fn main() {
  let expected = std::env::args().nth(1).expect("expected bridge status");
  // Keep startup allocations live through the change of PA roots.
  let old: Vec<_> = (1..=128).map(|i| vec![i as u8; i * 9]).collect();
  std::hint::black_box(&old);
  // SAFETY: this example owns the process at single-threaded startup.
  let result = unsafe { enable_thread_cache() };
  if expected == "unavailable" {
    assert!(matches!(result, Err(EnableError::Unavailable)));
    return;
  }
  assert_eq!(expected, "enabled");
  let mut controller = result.expect("GN bridge must activate on this build");
  // SAFETY: still in the same single-threaded startup. The second call
  // must reject duplicate ownership without entering PA again.
  assert!(matches!(
    unsafe { enable_thread_cache() },
    Err(EnableError::AlreadyConfigured)
  ));
  for alignment in [16, 64, 4096, 512 * 1024, 1024 * 1024] {
    let layout = std::alloc::Layout::from_size_align(97, alignment).unwrap();
    // SAFETY: each valid nonzero layout is paired with its exact allocation.
    unsafe {
      let ptr = std::alloc::alloc_zeroed(layout);
      assert!(!ptr.is_null());
      assert_eq!(ptr.addr() % alignment, 0);
      assert_eq!(*ptr.add(96), 0);
      std::alloc::dealloc(ptr, layout);
    }
  }
  let barrier = Arc::new(Barrier::new(5));
  let workers: Vec<_> = (0..4)
    .map(|i| {
      for alignment in [16, 64, 4096, 512 * 1024, 1024 * 1024] {
        let layout =
          std::alloc::Layout::from_size_align(97, alignment).unwrap();
        // SAFETY: each valid nonzero layout is paired with its exact allocation.
        unsafe {
          let ptr = std::alloc::alloc_zeroed(layout);
          assert!(!ptr.is_null());
          assert_eq!(ptr.addr() % alignment, 0);
          assert_eq!(*ptr.add(96), 0);
          std::alloc::dealloc(ptr, layout);
        }
      }
      let barrier = Arc::clone(&barrier);
      std::thread::spawn(move || {
        // Cover small, renderer-sized and above-limit allocations.
        let size = [80, 4096, 32 * 1024 - 64, 64 * 1024][i];
        let values = vec![i as u8 + 1; size];
        std::hint::black_box(&values);
        barrier.wait();
        barrier.wait();
        let scratch = vec![i as u8; size];
        std::hint::black_box(scratch);
        values
      })
    })
    .collect();
  barrier.wait();
  controller.run_periodic_purge();
  let delay = controller.next_purge_delay();
  assert!((Duration::from_secs(1)..=Duration::from_secs(60)).contains(&delay));
  controller.request_purge();
  barrier.wait();
  for (i, worker) in workers.into_iter().enumerate() {
    let values = worker.join().unwrap();
    assert!(values.iter().all(|&byte| byte == i as u8 + 1));
  }
  std::thread::spawn(move || {
    for (i, mut bytes) in old.into_iter().enumerate() {
      assert!(bytes.iter().all(|byte| *byte == (i + 1) as u8));
      bytes.resize(4096, 7);
      assert_eq!(bytes[4095], 7);
    }
  })
  .join()
  .unwrap();
  controller.run_periodic_purge();
}
