# Build the ARM64 musl objects on glibc. The consuming app links the OHOS SDK.
SYSROOT="$work/musl-sysroot"
# apt has no aarch64 musl, so use Alpine's static apk to install
# the aarch64 musl headers/libs + kernel headers into the sysroot.
# These foreign-arch packages are only extracted, never executed.
ALPINE=v3.21
MIRROR="https://dl-cdn.alpinelinux.org/alpine/${ALPINE}/main"
# Alpine's main repo only keeps the latest revision of each
# package, so resolve apk-tools-static's current version from the
# index rather than pinning a filename that would later 404.
APK_VER=$(curl -fsSL "${MIRROR}/x86_64/APKINDEX.tar.gz" \
  | tar -xzO APKINDEX \
  | awk -v RS='' -v FS='\n' '{p="";v="";for(i=1;i<=NF;i++){if($i~/^P:/)p=substr($i,3);if($i~/^V:/)v=substr($i,3)}if(p=="apk-tools-static")print v}')
curl -fsSLo "$work"/apk.apk \
  "${MIRROR}/x86_64/apk-tools-static-${APK_VER}.apk"
tar -xzf "$work"/apk.apk -C "$work" sbin/apk.static
mkdir -p "${SYSROOT}/etc/apk"
"$work"/sbin/apk.static --arch aarch64 -X "${MIRROR}" \
  --root "${SYSROOT}" --initdb --allow-untrusted \
  add musl-dev linux-headers
export RUSTY_V8_MUSL_SYSROOT="$SYSROOT"
# Shared pointer compression defaults to PartitionAlloc on Linux. Its ARM64
# hardware detection includes glibc's <sys/ifunc.h>, which musl does not ship.
export GN_ARGS='v8_enable_partition_alloc=false v8_enable_webassembly=true v8_enable_drumbrake=true v8_drumbrake_bounds_checks=true'
