// This bridge shares PA's revision, build flags and C++ ABI with the
// allocator in the archive. No C++ layout crosses the Rust boundary.
#include <cstddef>
#include <cstdint>

#include "partition_alloc/partition_alloc.h"
#include "partition_alloc/partition_alloc_check.h"
#include "partition_alloc/partition_alloc_config.h"
#include "partition_alloc/partition_alloc_constants.h"
#include "partition_alloc/thread_cache.h"

#if !defined(MOLI_V8_IN_TREE) || !PA_CONFIG(THREAD_CACHE_SUPPORTED)
#error "The Moli bridge requires GN and PartitionAlloc thread cache support"
#endif

#if PA_BUILDFLAG(IS_ANDROID)
#include <unistd.h>
#endif

namespace {
void ConfigureRendererCache() {
  auto limit = partition_alloc::kThreadCacheLargeSizeThreshold;
#if PA_BUILDFLAG(IS_ANDROID)
  // Chromium leaves the small bucket limit on devices below 3.2 GiB.
  const auto pages = sysconf(_SC_PHYS_PAGES);
  const auto page_size = sysconf(_SC_PAGESIZE);
  if (pages <= 0 || page_size <= 0 ||
      static_cast<double>(pages) * page_size < 3.2 * (1ULL << 30)) {
    limit = partition_alloc::kThreadCacheDefaultSizeThreshold;
  }
#endif
  partition_alloc::ThreadCache::SetLargestCachedSize(limit);
}
}  // namespace

#if defined(MOLI_PA_PRIVATE_ROOT)
#if PA_BUILDFLAG(USE_ALLOCATOR_SHIM) || PA_BUILDFLAG(USE_PARTITION_ALLOC_AS_MALLOC)
#error "A private PA root must not interpose on the host allocator"
#endif
#include "partition_alloc/partition_alloc_base/no_destructor.h"

namespace {
// These targets have no PA malloc shim. Index 0 belongs to this partition.
// Never tear down the root: Rust destructors can run after C++ exit handlers.
partition_alloc::PartitionRoot& RustRoot() {
  static partition_alloc::internal::base::NoDestructor<partition_alloc::PartitionRoot>
      root([] {
        partition_alloc::PartitionOptions options;
        options.thread_cache_index = 0;
#if !PA_BUILDFLAG(IS_WIN)
        // An SDK can be entered concurrently on any thread. Enable caching
        // before publishing its root, without reconfiguring the host.
        options.thread_cache = partition_alloc::PartitionOptions::kEnabled;
#endif
        return options;
      }());
  return *root;
}
}  // namespace

extern "C" void* moli_v8_pa_alloc_v1(std::size_t size, std::size_t alignment) {
  constexpr auto flags = partition_alloc::AllocFlags::kReturnNull;
  if (alignment <= partition_alloc::internal::kAlignment)
    return RustRoot().Alloc<flags>(size, "Rust");
  // Rust routes greater alignments through System for both alloc and free.
  static_assert(partition_alloc::internal::kMaxSupportedAlignment >= 512 * 1024);
  if (alignment > 512 * 1024) return nullptr;
  return RustRoot().AlignedAlloc<flags>(alignment, size);
}

extern "C" void moli_v8_pa_free_v1(void* ptr) {
  RustRoot().Free(ptr);
}

extern "C" bool moli_v8_pa_enable_v1() {
  auto& root = RustRoot();
#if PA_BUILDFLAG(IS_WIN)
  // Windows CLI owns startup. Support disabling the cache for A/B tests.
  root.EnableThreadCacheIfSupported();
#endif
  ConfigureRendererCache();
  // Verify allocation went through the live thread cache on this thread.
  void* probe = root.Alloc(64, "Rust PA startup");
  root.Free(probe);
  return root.thread_cache_for_testing() != nullptr;
}

#else
#include "partition_alloc/shim/allocator_shim.h"
#include "partition_alloc/shim/allocator_shim_default_dispatch_to_partition_alloc.h"

#if !PA_BUILDFLAG(USE_ALLOCATOR_SHIM) || !PA_BUILDFLAG(USE_PARTITION_ALLOC_AS_MALLOC)
#error "Standalone Moli requires the PA malloc shim"
#endif

// The process owner calls this once, on the startup thread. No other
// allocator configurator may run before, during or after this call.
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
  ConfigureRendererCache();
  return Malloc::Allocator(0)->thread_cache_for_testing() != nullptr;
}
#endif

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
