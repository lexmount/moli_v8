// Link the same static archive into a host SDK client and a process owner.
#include <assert.h>
#include <malloc/malloc.h>
#include <stdbool.h>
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
  void* native = malloc(64);
  malloc_zone_t* owner = malloc_zone_from_ptr(native);
  assert(owner);
  const char* name = malloc_get_zone_name(owner);
  assert((name && strcmp(name, "PartitionAlloc") == 0) == OWN_ZONE);
  free(native);
  void* sdk = moli_v8_pa_alloc_v1(97, 64);
  assert(sdk);
  moli_v8_pa_free_v1(sdk, 64);
  moli_v8_pa_periodic_purge_v1();
  return 0;
}
