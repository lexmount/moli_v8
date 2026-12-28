// Download a matched release pair with the rusty_v8 cache and checksum code.
use super::*;

const TARGETS: &str = include_str!("targets.txt");
const ENGINE: &str = include_str!("engine-tag");
const TAG: &str = include_str!("release-tag");

pub(super) fn allocator(target: &str) -> Option<&'static str> {
  TARGETS.lines().find_map(|line| {
    let mut fields = line.split_whitespace();
    (fields.next()? == target).then(|| fields.nth(2)).flatten()
  })
}

pub(super) fn emit_allocator(target: &str) {
  println!("cargo:rustc-cfg=moli_v8_pa_thread_cache_v1");
  if target.ends_with("-windows-msvc")
    || target.contains("-apple-ios")
    || allocator(target) == Some("private")
  {
    println!("cargo:rustc-cfg=moli_v8_pa_rust_allocator");
  }
}

fn supported(target: &str, suffix: &str) -> bool {
  let variant = match suffix {
    "" => "default",
    "_ptrcomp" => "ptrcomp",
    _ => return false,
  };
  TARGETS.lines().any(|line| {
    let mut fields = line.split_whitespace();
    fields.next() == Some(target) && fields.nth(1) == Some(variant)
  })
}

fn checksum<'a>(manifest: &'a str, name: &str) -> Option<&'a str> {
  let mut matches = manifest.lines().filter_map(|line| {
    let (digest, file) = line.split_once("  ")?;
    (file == name).then_some(digest)
  });
  let digest = matches.next()?;
  assert!(
    matches.next().is_none()
      && digest.len() == 64
      && digest.bytes().all(|b| b.is_ascii_hexdigit()),
    "Invalid SHA256SUMS entry for {name}"
  );
  Some(digest)
}

// Select from the manifest before fetching. Older tags only published gzip.
fn release_archive<'a>(manifest: &'a str, library: &str) -> (String, &'a str) {
  for ext in ["zst", "gz"] {
    let name = format!("{library}.{ext}");
    if let Some(digest) = checksum(manifest, &name) {
      return (name, digest);
    }
  }
  panic!("Missing archive for {library} in SHA256SUMS");
}

fn has_pa_thread_cache_v1(target: &str, bindings: &str) -> bool {
  allocator(target).is_some_and(|mode| {
    let marker = format!("// moli-v8: pa-thread-cache-v1 {mode}");
    bindings.lines().next_back() == Some(marker.as_str())
  })
}

pub(super) fn requires_moli_archive() -> bool {
  matches!(
    env::var("CARGO_CFG_TARGET_OS").as_deref(),
    Ok("ios" | "android")
  ) || env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("ohos")
    || env::var("TARGET").as_deref() == Ok("armv7-unknown-linux-gnueabihf")
    // Upstream has no compressed archive to fall back to on these desktops.
    || (env::var_os("CARGO_FEATURE_V8_ENABLE_POINTER_COMPRESSION").is_some()
      && matches!(
        env::var("TARGET").as_deref(),
        Ok("aarch64-unknown-linux-gnu" | "x86_64-pc-windows-msvc" | "aarch64-pc-windows-msvc")
      ))
}

// Neither option appears in release filenames. Checks change the size of
// HandleScope, and shared-cage libraries cannot create new isolate groups.
// Only an explicit archive can supply a custom build of either variant.
fn check_prebuilt_features(
  target: &str,
  archive: Option<&Path>,
  checks: bool,
  multi_cage: bool,
) {
  let feature = if checks {
    // Both iOS SDKs require the HandleScope layout verified by check-ios.sh,
    // including when the archive and binding are supplied as separate files.
    assert!(
      !matches!(target, "aarch64-apple-ios" | "aarch64-apple-ios-sim"),
      "Prebuilt iOS V8 requires v8_enable_v8_checks to be disabled"
    );
    "v8_enable_v8_checks"
  } else if multi_cage {
    "v8_enable_multi_cage"
  } else {
    return;
  };
  assert!(
    archive.is_some_and(|p| p.is_file() || is_remote_url(&p.to_string_lossy())),
    "{feature} requires V8_FROM_SOURCE=1 or a matching custom archive file \
     in RUSTY_V8_ARCHIVE. Published V8 archives disable checks and use a \
     shared cage when pointer compression is enabled."
  );
}

fn watch_override(key: &str, path: Option<&Path>) {
  let path =
    path.unwrap_or_else(|| panic!("Missing {key} for custom V8 build"));
  assert!(
    path.is_absolute() && path.is_file(),
    "{key} requires an absolute path to an existing file, got {path:?}"
  );
  println!("cargo:rerun-if-changed={}", path.display());
}

fn plugin_lto(flags: &str) -> bool {
  flags
    .split('\x1f')
    .filter_map(|flag| {
      let option = flag.strip_prefix("-C").unwrap_or(flag);
      match option {
        "linker-plugin-lto" => Some(true),
        "linker-plugin-lto=no"
        | "linker-plugin-lto=off"
        | "linker-plugin-lto=false" => Some(false),
        _ => option.strip_prefix("linker-plugin-lto=").map(|_| true),
      }
    })
    .next_back()
    .unwrap_or(false)
}

fn select_bitcode(available: bool, required: bool, flags: &str) -> bool {
  let enabled = available && plugin_lto(flags);
  assert!(
    !required || enabled,
    "Moli requires an LLVM 23 ThinLTO archive and -C linker-plugin-lto. \
     RUSTFLAGS or CARGO_ENCODED_RUSTFLAGS replaces target rustflags. \
     Unset the override or use target-specific Cargo rustflags."
  );
  enabled
}

fn check_llvm() {
  let rustc = env::var_os("RUSTC").unwrap();
  let version = Command::new(rustc)
    .arg("-vV")
    .output()
    .expect("run rustc -vV");
  assert!(version.status.success());
  let version = String::from_utf8(version.stdout).unwrap();
  let llvm = version
    .lines()
    .find_map(|line| line.strip_prefix("LLVM version: "))
    .and_then(|v| v.split('.').next())
    .expect("rustc LLVM version");
  assert_eq!(llvm, "23", "The Moli V8 ThinLTO archive requires LLVM 23");
}

pub(super) fn install() -> bool {
  install_for(&env::var("TARGET").unwrap(), false)
}

pub(super) fn install_for(target: &str, bindings_only: bool) -> bool {
  let local = env::var_os("RUSTY_V8_ARCHIVE").map(PathBuf::from);
  check_prebuilt_features(
    target,
    local.as_deref(),
    env::var_os("CARGO_FEATURE_V8_ENABLE_V8_CHECKS").is_some(),
    multi_cage_requested(),
  );
  let features = prebuilt_features_suffix();
  let required = requires_moli_archive();
  if prebuilt_profile() != "release" || !supported(target, &features) {
    assert!(
      !required,
      "No Moli V8 release for {target} with features {features}"
    );
    return false;
  }

  // A directory containing release assets is also usable offline.
  let custom = local
    .as_ref()
    .is_some_and(|p| !p.join("SHA256SUMS").is_file())
    || [
      "RUSTY_V8_SRC_BINDING_PATH",
      "RUSTY_V8_SRC_BINDING_URL",
      "RUSTY_V8_MIRROR",
      "RUSTY_V8_MIRROR_TAG",
    ]
    .iter()
    .any(|key| env::var_os(key).is_some());
  if custom {
    // Explicit overrides keep the upstream resolver. Cross builds need a
    // complete Moli archive, including the GN-built bridges.
    if required {
      let binding = env::var_os("RUSTY_V8_SRC_BINDING_PATH").map(PathBuf::from);
      watch_override("RUSTY_V8_ARCHIVE", local.as_deref());
      watch_override("RUSTY_V8_SRC_BINDING_PATH", binding.as_deref());
      assert!(
        pinned_archive_sha256().is_some(),
        "Set RUSTY_V8_ARCHIVE_SHA256 for the custom V8 archive"
      );
    }
    return false;
  }

  // The producer and consumers without linker plugin LTO can use the
  // already published native engine. Only the mixed archive ships on a
  // bindings-only release. Never fall back after a failed verification.
  let bitcode = !bindings_only
    && select_bitcode(
      TAG.trim() != ENGINE.trim() || local.is_some(),
      env_bool("MOLI_V8_REQUIRE_THINLTO"),
      &env::var("CARGO_ENCODED_RUSTFLAGS").unwrap_or_default(),
    );
  let tag = if bitcode { TAG.trim() } else { ENGINE.trim() };
  if bitcode {
    check_llvm();
  }
  let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
  let url = |file: &str| match &local {
    Some(dir) => {
      let path = dir.join(file);
      println!("cargo:rerun-if-changed={}", path.display());
      path.to_string_lossy().into_owned()
    }
    None => format!(
      "https://github.com/lexmount/moli_v8/releases/download/{tag}/{file}"
    ),
  };
  let manifest = out.join("SHA256SUMS");
  if let Err(err) = try_download_artifact(
    &[url("SHA256SUMS")],
    &manifest,
    Some(&format!("{tag}/SHA256SUMS")),
    None,
  ) {
    // While a new release is building, desktop targets can still consume
    // the upstream archive and compile just the small bridge translation units.
    if required || local.is_some() || bitcode || bindings_only {
      panic!("Cannot load Moli V8 release {tag}: {err}");
    }
    println!(
      "cargo:warning=Moli V8 {tag} unavailable, using the upstream desktop archive"
    );
    return false;
  }

  let sums = fs::read_to_string(manifest).expect("read Moli V8 SHA256SUMS");
  let suffix = format!("{features}_release_{target}");
  let binding = format!("src_binding{suffix}.rs");
  let library = if bitcode {
    static_lib_name(&format!("{features}_release_llvm23_{target}"))
  } else {
    static_lib_name(&suffix)
  };
  let (archive, digest) = release_archive(&sums, &library);
  let binding_digest = checksum(&sums, &binding)
    .unwrap_or_else(|| panic!("Missing {binding} in SHA256SUMS"));
  if let Some(pin) = pinned_archive_sha256() {
    assert!(
      pin.eq_ignore_ascii_case(digest),
      "Unexpected SHA-256 for {archive}"
    );
  }
  let binding_path = out.join("src_binding.rs");
  download_artifact(
    &[url(&binding)],
    &binding_path,
    Some(&format!("{tag}/{binding}")),
    Some(binding_digest),
  );
  println!(
    "cargo:rustc-env=RUSTY_V8_SRC_BINDING_PATH={}",
    binding_path.display()
  );
  println!("cargo:rustc-link-search=native={}", out.display());
  if !env_bool("RUSTY_V8_SKIP_DOWNLOAD") {
    // Keep the verified native input separate from the mixed archive so a
    // subsequent regular build can never pick up an LLVM bitcode object.
    let out = if bindings_only {
      let native = out.join("native");
      fs::create_dir_all(&native).unwrap();
      native
    } else {
      out
    };
    download_artifact(
      &[url(&archive)],
      &out.join(static_lib_name("")),
      Some(&format!("{tag}/{archive}")),
      Some(digest),
    );
  }
  // The release script writes this marker only after checking the
  // archive's public C symbols. Both files are covered by SHA256SUMS.
  if !bindings_only
    && pa_bridge_requested()
    && !env_bool("RUSTY_V8_SKIP_DOWNLOAD")
  {
    let available = has_pa_thread_cache_v1(
      target,
      &fs::read_to_string(&binding_path)
        .expect("read verified Moli V8 bindings"),
    );
    assert!(
      available || !env_bool("MOLI_V8_REQUIRE_THINLTO"),
      "Missing or incompatible PartitionAlloc bridge for {target}"
    );
    if available {
      emit_allocator(target);
    }
  }
  true
}

#[cfg(test)]
mod tests {
  use super::*;

  const LINUX: &str = "x86_64-unknown-linux-gnu";

  #[test]
  fn plugin_lto_selection() {
    assert!(!plugin_lto(""));
    assert!(!plugin_lto("-Clto=thin"));
    assert!(plugin_lto("-Clinker-plugin-lto"));
    assert!(plugin_lto("-C\x1flinker-plugin-lto=yes"));
    assert!(!plugin_lto("-Clinker-plugin-lto\x1f-Clinker-plugin-lto=no"));
  }

  #[test]
  fn native_consumers_can_still_use_the_engine_archive() {
    assert!(!select_bitcode(true, false, "-Ctarget-cpu=native"));
    assert!(select_bitcode(true, true, "-Clinker-plugin-lto"));
  }

  #[test]
  #[should_panic(expected = "Moli requires an LLVM 23 ThinLTO archive")]
  fn required_lto_rejects_overridden_target_flags() {
    select_bitcode(true, true, "-Ctarget-cpu=native");
  }

  #[test]
  #[should_panic(expected = "Moli requires an LLVM 23 ThinLTO archive")]
  fn required_lto_rejects_a_native_only_release() {
    select_bitcode(false, true, "-Clinker-plugin-lto");
  }

  #[test]
  fn every_release_has_one_allocator() {
    assert_eq!(TARGETS.lines().count(), 12);
    for line in TARGETS.lines() {
      let target = line.split_whitespace().next().unwrap();
      let shim = target.contains("-apple-ios")
        || target.ends_with("-windows-msvc")
        || target.ends_with("-android")
        || target.ends_with("-apple-darwin")
        || target.ends_with("-linux-gnu")
        || target.ends_with("-linux-gnueabihf");
      assert_eq!(
        allocator(target),
        Some(if shim { "shim" } else { "private" })
      );
    }
    assert_eq!(allocator("unsupported"), None);
  }

  #[test]
  fn moli_release_variants() {
    for line in TARGETS.lines() {
      let target = line.split_whitespace().next().unwrap();
      let compressed =
        target.starts_with("aarch64-") || target.starts_with("x86_64-");
      assert_eq!(supported(target, "_ptrcomp"), compressed, "{target}");
      assert_eq!(supported(target, ""), !compressed, "{target}");
    }
    assert!(!supported("aarch64-apple-ios", "_ptrcomp_sandbox"));
  }

  #[test]
  #[should_panic(expected = "v8_enable_v8_checks")]
  fn published_archives_have_checks_disabled() {
    check_prebuilt_features(LINUX, None, true, false);
  }

  #[test]
  #[should_panic(expected = "v8_enable_v8_checks")]
  fn ios_override_keeps_the_release_handle_scope_layout() {
    let file = env::current_exe().unwrap();
    check_prebuilt_features("aarch64-apple-ios", Some(&file), true, false);
  }

  #[test]
  #[should_panic(expected = "v8_enable_multi_cage")]
  fn offline_directory_cannot_provide_multi_cage() {
    check_prebuilt_features(LINUX, Some(&env::temp_dir()), false, true);
  }

  #[test]
  fn explicit_archives_can_use_custom_features() {
    let file = env::current_exe().unwrap();
    check_prebuilt_features(LINUX, Some(&file), true, false);
    check_prebuilt_features(LINUX, Some(&file), false, true);
    check_prebuilt_features(LINUX, Some(&env::temp_dir()), false, false);
  }

  #[test]
  #[should_panic(expected = "RUSTY_V8_SRC_BINDING_PATH")]
  fn missing_binding_file_is_rejected() {
    let missing = env::current_exe().unwrap().join("missing.rs");
    watch_override("RUSTY_V8_SRC_BINDING_PATH", Some(&missing));
  }

  #[test]
  #[should_panic(expected = "RUSTY_V8_ARCHIVE")]
  fn relative_archive_is_rejected() {
    watch_override("RUSTY_V8_ARCHIVE", Some(Path::new("Cargo.toml")));
  }

  #[test]
  fn exact_filename() {
    let hash = "a".repeat(64);
    let sums = format!("{}  file.gz\n{hash}  file\n", "f".repeat(64));
    assert_eq!(checksum(&sums, "file"), Some(hash.as_str()));
  }

  #[test]
  fn prefer_zstd_in_release_manifest() {
    let gzip = "a".repeat(64);
    let zstd = "b".repeat(64);
    for lib in ["librusty_v8.a", "rusty_v8.lib"] {
      let old = format!("{gzip}  {lib}.gz\n");
      let new = format!("{zstd}  {lib}.zst\n");
      assert_eq!(
        release_archive(&old, lib),
        (format!("{lib}.gz"), gzip.as_str())
      );
      for sums in [&new, &format!("{old}{new}")] {
        assert_eq!(
          release_archive(sums, lib),
          (format!("{lib}.zst"), zstd.as_str())
        );
      }
    }
  }

  #[test]
  #[should_panic(expected = "Invalid SHA256SUMS")]
  fn invalid_zstd_entry_cannot_downgrade_to_gzip() {
    release_archive(&format!("{}  x.gz\nbad  x.zst\n", "a".repeat(64)), "x");
  }

  #[test]
  #[should_panic(expected = "Invalid SHA256SUMS")]
  fn reject_duplicate_digest() {
    checksum(&format!("{}  file\n", "a".repeat(64)).repeat(2), "file");
  }

  #[test]
  fn pa_requires_the_exact_versioned_marker_at_the_end_of_the_bindings() {
    let marked = "bindings\n// moli-v8: pa-thread-cache-v1 shim\n";
    assert!(has_pa_thread_cache_v1(LINUX, marked));
    let ohos = "aarch64-unknown-linux-ohos";
    assert!(!has_pa_thread_cache_v1(ohos, marked));
    assert!(has_pa_thread_cache_v1(
      ohos,
      &marked.replace("shim", "private")
    ));
    assert!(!has_pa_thread_cache_v1(LINUX, "bindings\n"));
    assert!(!has_pa_thread_cache_v1(LINUX, &marked.replace("v1", "v10")));
    assert!(!has_pa_thread_cache_v1(
      LINUX,
      &format!("{marked}more bindings")
    ));
  }
}
