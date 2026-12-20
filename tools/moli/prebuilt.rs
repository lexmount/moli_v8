// Download a matched release pair with the rusty_v8 cache and checksum code.
use super::*;

const TARGETS: &str = include_str!("targets.txt");
pub(super) const TAG: &str = include_str!("release-tag");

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

fn checksum<'a>(manifest: &'a str, name: &str) -> &'a str {
  let mut matches = manifest.lines().filter_map(|line| {
    let (digest, file) = line.split_once("  ")?;
    (file == name).then_some(digest)
  });
  let digest = matches
    .next()
    .unwrap_or_else(|| panic!("Missing {name} in SHA256SUMS"));
  assert!(
    matches.next().is_none()
      && digest.len() == 64
      && digest.bytes().all(|b| b.is_ascii_hexdigit()),
    "Invalid SHA256SUMS entry for {name}"
  );
  digest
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

pub(super) fn install() -> bool {
  let target = env::var("TARGET").unwrap();
  let features = prebuilt_features_suffix();
  let required = requires_moli_archive();
  if prebuilt_profile() != "release" || !supported(&target, &features) {
    assert!(
      !required,
      "No Moli V8 release for {target} with features {features}"
    );
    return false;
  }

  // A directory containing release assets is also usable offline.
  let local = env::var_os("RUSTY_V8_ARCHIVE").map(PathBuf::from);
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
      assert!(
        local.as_ref().is_some_and(|p| p.is_file())
          && env::var_os("RUSTY_V8_SRC_BINDING_PATH").is_some()
          && pinned_archive_sha256().is_some(),
        "Supply a Moli release directory in RUSTY_V8_ARCHIVE or an archive, its SHA-256 and matching bindings"
      );
    }
    return false;
  }

  let tag = TAG.trim();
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
    if required || local.is_some() {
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
  let archive = format!("{}.gz", static_lib_name(&suffix));
  let digest = checksum(&sums, &archive);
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
    Some(checksum(&sums, &binding)),
  );
  println!(
    "cargo:rustc-env=RUSTY_V8_SRC_BINDING_PATH={}",
    binding_path.display()
  );
  println!("cargo:rustc-link-search=native={}", out.display());
  if !env_bool("RUSTY_V8_SKIP_DOWNLOAD") {
    download_artifact(
      &[url(&archive)],
      &out.join(static_lib_name("")),
      Some(&format!("{tag}/{archive}")),
      Some(digest),
    );
  }
  true
}

#[cfg(test)]
mod tests {
  use super::*;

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
  fn exact_filename() {
    let hash = "a".repeat(64);
    let sums = format!("{}  file.gz\n{hash}  file\n", "f".repeat(64));
    assert_eq!(checksum(&sums, "file"), hash);
  }

  #[test]
  #[should_panic(expected = "Invalid SHA256SUMS")]
  fn reject_duplicate_digest() {
    checksum(&format!("{}  file\n", "a".repeat(64)).repeat(2), "file");
  }
}
