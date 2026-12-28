// Link the same static archive into a host SDK client and a process owner.
#include <assert.h>
#include <mach/mach.h>
#include <malloc/malloc.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

extern void moli_v8_pa_install_apple_zone_v1(void);
extern bool moli_v8_pa_enable_v1(void);
extern void* moli_v8_pa_alloc_v1(size_t, size_t);
extern void moli_v8_pa_free_v1(void*, size_t);
extern void moli_v8_pa_periodic_purge_v1(void);

#if OWN_ZONE
__attribute__((constructor)) static void install(void) {
  moli_v8_pa_install_apple_zone_v1();
}
#endif

int main(void) {
  assert(moli_v8_pa_enable_v1());
  // malloc_zone_from_ptr can expose Apple's virtual default zone.
  // Inspect the registered zone table, as the PA installer does.
  vm_address_t* zones = NULL;
  unsigned count = 0;
  assert(malloc_get_all_zones(mach_task_self(), NULL, &zones, &count) ==
         KERN_SUCCESS);
  assert(count);
  malloc_zone_t* first = (malloc_zone_t*)zones[0];
  const char* name = first->zone_name;
  fprintf(stderr, "own=%d default=%s\n", OWN_ZONE, name ? name : "(unnamed)");
  assert((name && strcmp(name, "PartitionAlloc") == 0) == OWN_ZONE);

  void* native = malloc(64);
  assert(native && malloc_zone_from_ptr(native));
  void* sdk = moli_v8_pa_alloc_v1(97, 64);
  assert(sdk);
#if OWN_ZONE
  // PA implements claimed_address using IsManagedByPartitionAlloc.
  assert(first->version >= 10 && first->claimed_address);
  assert(first->claimed_address(first, native));
  assert(first->claimed_address(first, sdk));
#endif
  free(native);
  moli_v8_pa_free_v1(sdk, 64);
  moli_v8_pa_periodic_purge_v1();
  return 0;
}
