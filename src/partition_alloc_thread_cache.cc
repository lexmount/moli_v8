// Built only by GN against the same PartitionAlloc revision, generated
// buildflags, libc++ and compiler as the linked malloc shim.
#include <features.h>
#include <cstddef>
#include <cstdint>

#include "partition_alloc/partition_alloc_check.h"
#include "partition_alloc/partition_alloc_config.h"
#include "partition_alloc/partition_root.h"
#include "partition_alloc/shim/allocator_shim_default_dispatch_to_partition_alloc.h"
#include "partition_alloc/thread_cache.h"

#if !defined(MOLI_V8_IN_TREE) || !defined(V8_ENABLE_PARTITION_ALLOC) || \
    !defined(__GLIBC__) || !defined(__linux__) || !defined(__x86_64__) || \
    !PA_BUILDFLAG(USE_ALLOCATOR_SHIM) || \
    !PA_BUILDFLAG(USE_PARTITION_ALLOC_AS_MALLOC) || \
    !PA_CONFIG(THREAD_CACHE_SUPPORTED)
#error "The Moli thread-cache bridge requires the standalone x64 Linux glibc PA malloc build"
#endif

// The process owner calls this once, on the startup thread. No other
// allocator configurator may run before, during or after this call.
extern "C" bool moli_v8_pa_enable_v1() {
  using Malloc = allocator_shim::internal::PartitionAllocMalloc;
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
  return true;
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
