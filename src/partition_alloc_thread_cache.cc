// This bridge shares PA's revision, build flags and C++ ABI with the
// allocator in the archive. No C++ layout crosses the Rust boundary.
#include <cstddef>
#include <cstdint>
#include <cstdlib>
#include <new>

#include "partition_alloc/partition_alloc.h"
#include "partition_alloc/partition_alloc_check.h"
#include "partition_alloc/partition_alloc_config.h"
#include "partition_alloc/partition_alloc_constants.h"
#include "partition_alloc/thread_cache.h"

#if !defined(MOLI_V8_IN_TREE) || !PA_CONFIG(THREAD_CACHE_SUPPORTED)
#error "The Moli bridge requires GN and PartitionAlloc thread cache support"
#endif

#if PA_BUILDFLAG(IS_WIN)
#include "partition_alloc/partition_address_space.h"
#endif
#include "partition_alloc/shim/allocator_shim.h"
#include "partition_alloc/shim/allocator_shim_default_dispatch_to_partition_alloc.h"

#if !PA_BUILDFLAG(USE_ALLOCATOR_SHIM) || !PA_BUILDFLAG(USE_PARTITION_ALLOC_AS_MALLOC)
#error "Standalone Moli requires the PA malloc shim"
#endif

#if PA_BUILDFLAG(IS_WIN)
// Rust's System uses HeapAlloc. Route it to the same PA shim as the CRT.
extern "C" void* moli_v8_pa_alloc_v1(std::size_t size, std::size_t alignment) {
  if (alignment <= partition_alloc::internal::kAlignment)
    return allocator_shim::UncheckedAlloc(size);
  return allocator_shim::UncheckedAlignedAlloc(size, alignment);
}

extern "C" void moli_v8_pa_free_v1(void* ptr, std::size_t alignment) {
  if (alignment <= partition_alloc::internal::kAlignment)
    allocator_shim::UncheckedFree(ptr);
  else
    allocator_shim::UncheckedAlignedFree(ptr);
}

namespace {
// Verify actual final-link resolution, including operator new from the
// C++ runtime. Volatile function pointers prevent allocation elision.
bool CheckNativeHeap() {
  void* (*volatile allocate)(std::size_t) = &std::malloc;
  void* (*volatile cpp_allocate)(std::size_t) = &::operator new;
  void* c_block = allocate(64);
  void* cpp_block = cpp_allocate(64);
  const bool ok = partition_alloc::IsManagedByPartitionAlloc(
                      reinterpret_cast<std::uintptr_t>(c_block)) &&
                  partition_alloc::IsManagedByPartitionAlloc(
                      reinterpret_cast<std::uintptr_t>(cpp_block));
  std::free(c_block);
  ::operator delete(cpp_block);
  return ok;
}
}  // namespace
#endif

// Call once on the main thread before starting workers.
extern "C" bool moli_v8_pa_enable_v1() {
  using Malloc = allocator_shim::internal::PartitionAllocMalloc;
#if PA_BUILDFLAG(IS_MAC)
  // The Apple shim installs its malloc zone in a startup constructor.
  // Never take ownership when another image already registered the zone.
  if (!allocator_shim::IsDefaultAllocatorPartitionRootInitialized()) return false;
#endif
  if (Malloc::AllocatorConfigurationFinalized()) return false;

  // Match MainPartitionConstructor::New in the pinned PA checkout. Never
  // infer BRP from extras_size, which can also contain a partition cookie.
  constexpr bool kBrp = PA_BUILDFLAG(ENABLE_BACKUP_REF_PTR_SUPPORT) &&
                        !PA_BUILDFLAG(FORCE_DISABLE_BACKUP_REF_PTR_FEATURE);
  using Options = partition_alloc::PartitionOptions;
  const Options defaults{};
  const auto extras = allocator_shim::GetMainPartitionRootExtrasSize();

  // Startup roots have an invalid thread_cache_index. ConfigurePartitions
  // publishes replacement roots with distinct valid indices and keeps old
  // allocations releasable. Bucket distribution is initially neutral.
  allocator_shim::ConfigurePartitions(
      allocator_shim::EnableBrp(kBrp), defaults.backup_ref_ptr_extra_extras_size,
      allocator_shim::EnableMemoryTagging(defaults.memory_tagging.enabled ==
                                         Options::kEnabled),
      defaults.memory_tagging.reporting_mode,
      allocator_shim::BucketDistribution::kNeutral,
      defaults.scheduler_loop_quarantine_global_config,
      defaults.scheduler_loop_quarantine_thread_local_config,
      defaults.scheduler_loop_quarantine_for_sanitized_object_config,
      allocator_shim::EventuallyZeroFreedMemory(
          defaults.eventually_zero_freed_memory == Options::kEnabled),
      allocator_shim::EnableTighterAlignedAllocBound(
          defaults.tighter_aligned_alloc_bound == Options::kEnabled));
  PA_CHECK(extras == allocator_shim::GetMainPartitionRootExtrasSize());

  for (std::size_t i = 0; i < allocator_shim::kNumPartitions; ++i) {
    Malloc::Allocator(i)->EnableThreadCacheIfSupported();
  }
  // Match the Chromium foreground renderer limit of 32 KiB.
  partition_alloc::ThreadCache::SetLargestCachedSize(
      partition_alloc::kThreadCacheLargeSizeThreshold);
  if (!Malloc::Allocator(0)->thread_cache_for_testing()) return false;
#if PA_BUILDFLAG(IS_WIN)
  return CheckNativeHeap();
#else
  return true;
#endif
}

extern "C" std::int64_t moli_v8_pa_next_purge_us_v1() {
  return partition_alloc::ThreadCache::
      GetPeriodicPurgeNextIntervalInMicroseconds();
}

extern "C" void moli_v8_pa_periodic_purge_v1() {
  partition_alloc::ThreadCache::RunPeriodicPurge();
}

extern "C" void moli_v8_pa_purge_all_v1() {
  partition_alloc::ThreadCache::PurgeAllThread();
}
