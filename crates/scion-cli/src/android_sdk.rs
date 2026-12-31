//! The packages of Google's Android SDK that get into an app or run while it is packaged: one version of each, held to a
//! checksum that is in this repository.
//!
//! Scion downloads none of them. `sdkmanager` does, or Android Studio, and both check a download against a SHA-1 from an
//! index on the same server. So what is installed is compared here, file by file, before any of it is used. It is
//! compared again when a file in it changes.

use std::fs;
use std::path::{Path, PathBuf};

use crate::paths::scion_home;
use crate::supply_chain::tree_sha256;

/// One line for each: `<package> <system> <files> <sha256>`.
const PACKAGES: &str = include_str!("../bundled/android-sdk/packages.sha256");

/// `aapt2`, `d8`, `zipalign` and `apksigner` come from here, and Gradle is told to take it too.
pub(crate) const BUILD_TOOLS: &str = "37.0.0";

/// The platform an app is compiled against.
pub(crate) const PLATFORM: &str = "android-36";

/// The NDK that this repository is built and accepted with. Its compiler and its C library get into an app.
pub(crate) const NDK: &str = "ndk;30.0.16248370";

/// What `sdkmanager` adds to a package by itself.
const ADDED: &str = "package.xml";

/// The path of the build tool `tool` in `sdk`, after its package was compared.
pub fn tool(sdk: &Path, tool: &str) -> Result<PathBuf, String> {
    let path = held(sdk, &build_tools())?.join(tool);
    if path.is_file() { Ok(path) } else { Err(format!("{} has no {tool}", build_tools())) }
}

/// The `android.jar` that an app is compiled against, after its package was compared.
pub fn platform_jar(sdk: &Path) -> Result<PathBuf, String> {
    Ok(held(sdk, &platform())?.join("android.jar"))
}

/// The linker of the [`NDK`] for `abi`. On macOS what a build uses of the NDK is compared as the packages above are. For the other
/// systems this repository has no digest of it, and the version alone is held.
pub fn ndk_linker(sdk: &Path, abi: &str) -> Result<PathBuf, String> {
    let (_, _, clang) = crate::paths::android_abi_spec(abi).ok_or_else(|| format!("unsupported Android ABI '{abi}'"))?;
    let host = match std::env::consts::OS {
        "macos" => "darwin-x86_64",
        "windows" => "windows-x86_64",
        _ => "linux-x86_64",
    };
    let used = format!("{NDK};toolchains;llvm;prebuilt;{host}");
    let dir = if expected(&used).is_ok() { held(sdk, &used)? } else { present(sdk, &used)? };
    let linker = dir.join("bin").join(clang);
    if linker.is_file() { Ok(linker) } else { Err(format!("{NDK} has no {clang}")) }
}

/// `build-tools;37.0.0`, as `sdkmanager` names it.
pub(crate) fn build_tools() -> String {
    format!("build-tools;{BUILD_TOOLS}")
}

/// `platforms;android-36`.
pub(crate) fn platform() -> String {
    format!("platforms;{PLATFORM}")
}

/// Fails unless everything that Gradle takes from `sdk` is there and is what it should be. Gradle's Android plugin would
/// load what is missing by itself, held to nothing in a repository.
pub(crate) fn require_for_gradle(sdk: &Path) -> Result<(), String> {
    held(sdk, &build_tools())?;
    held(sdk, &platform()).map(|_| ())
}

/// The SHA-256 of the list itself, and what is taken of it.
pub(crate) fn tools() -> String {
    format!("{BUILD_TOOLS} {PLATFORM} {}", scion_ota::sha256_hex(PACKAGES.as_bytes()))
}

/// The command that installs `package`.
pub(crate) fn install(package: &str) -> String {
    format!("sdkmanager \"{package}\"")
}

/// The digest that `package` has on this system.
fn expected(package: &str) -> Result<&'static str, String> {
    let row = PACKAGES.lines().filter(|line| !line.starts_with('#')).find_map(|line| {
        let [name, system, _, sha256] = line.split(' ').collect::<Vec<_>>()[..] else { return None };
        (name == package && (system == "any" || system == std::env::consts::OS)).then_some(sha256)
    });
    row.ok_or_else(|| format!("Scion has no checksum of {package} for {}, so it cannot be used here", std::env::consts::OS))
}

/// The directory of `package` in `sdk`, if every file in it is the one that Google released.
fn held(sdk: &Path, package: &str) -> Result<PathBuf, String> {
    held_to(sdk, package, expected(package)?, &scion_home().join("cache/android-sdk"))
}

/// The directory of `package` in `sdk`. It can be a part of a package, and then the whole is what gets installed.
fn present(sdk: &Path, package: &str) -> Result<PathBuf, String> {
    let dir = package.split(';').fold(sdk.to_path_buf(), |at, part| at.join(part));
    let package = whole(package);
    if !dir.is_dir() {
        return Err(format!(
            "{package} is not in the Android SDK at {}, and Scion builds with no other version. Install it: {}",
            sdk.display(),
            install(&package)
        ));
    }
    Ok(dir)
}

/// The package that `package` is a part of, or itself.
fn whole(package: &str) -> String {
    package.split(';').take(2).collect::<Vec<_>>().join(";")
}

fn held_to(sdk: &Path, package: &str, sha256: &str, seen: &Path) -> Result<PathBuf, String> {
    let dir = present(sdk, package)?;
    let package = whole(package);
    // Hashing takes seconds, and looking at sizes and times does not.
    let state = format!("{sha256} {}", state(&dir)?);
    let mark = seen.join(&scion_ota::sha256_hex(dir.display().to_string().as_bytes())[..24]);
    if fs::read_to_string(&mark).is_ok_and(|text| text == state) {
        return Ok(dir);
    }
    let found = tree_sha256(&dir, &[ADDED])?;
    if found != sha256 {
        return Err(format!(
            "{package} in {} is not what Google released: a file in it was changed, added or lost (its digest is {found}, and Scion's list \
             has {sha256}). Nothing of it was used. Remove that directory and install it again: {}",
            dir.display(),
            install(&package)
        ));
    }
    let written = fs::create_dir_all(seen).and_then(|()| fs::write(&mark, state));
    written.map_err(|e| format!("cannot write {}: {e}", mark.display()))?;
    Ok(dir)
}

/// A digest of the names, sizes and times of the files in `dir`. The time of the last change of the entry is among them,
/// which no archive and no `touch` can set.
fn state(dir: &Path) -> Result<String, String> {
    let (mut rows, mut pending) = (Vec::new(), vec![dir.to_path_buf()]);
    while let Some(at) = pending.pop() {
        let fail = |e: std::io::Error| format!("cannot read {}: {e}", at.display());
        for entry in fs::read_dir(&at).map_err(fail)? {
            let entry = entry.map_err(fail)?;
            let about = entry.metadata().map_err(fail)?;
            if about.is_dir() {
                pending.push(entry.path());
                continue;
            }
            #[cfg(unix)]
            let changed = {
                use std::os::unix::fs::MetadataExt;
                (about.ctime(), about.ctime_nsec(), about.ino())
            };
            #[cfg(not(unix))]
            let changed = about.created().ok();
            rows.push(format!("{} {} {:?} {changed:?}\n", entry.path().display(), about.len(), about.modified().ok()));
        }
    }
    rows.sort();
    Ok(scion_ota::sha256_hex(rows.concat().as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ship::TempDirGuard;

    #[test]
    fn a_package_that_is_missing_or_changed_is_refused_by_name() {
        let dir = TempDirGuard::new("android_sdk").unwrap();
        let (sdk, seen) = (dir.path().join("sdk"), dir.path().join("seen"));
        let package = "build-tools;1.2.3";
        let at = sdk.join("build-tools/1.2.3");
        let held = |sha256: &str| held_to(&sdk, package, sha256, &seen);
        let error = held("").unwrap_err();
        assert!(error.contains("build-tools;1.2.3 is not in the Android SDK") && error.ends_with("Install it: sdkmanager \"build-tools;1.2.3\""), "{error}");

        fs::create_dir_all(at.join("lib")).unwrap();
        fs::write(at.join("apksigner"), "one").unwrap();
        fs::write(at.join("lib/apksigner.jar"), "jar").unwrap();
        let sha256 = tree_sha256(&at, &[]).unwrap();
        assert_eq!(held(&sha256), Ok(at.clone()));
        // What sdkmanager writes beside the files is not Google's archive.
        fs::write(at.join("package.xml"), "licence").unwrap();
        assert_eq!(held(&sha256), Ok(at.clone()));

        // The same size, and the time it had.
        let time = fs::metadata(at.join("apksigner")).unwrap().modified().unwrap();
        fs::write(at.join("apksigner"), "two").unwrap();
        fs::File::options().append(true).open(at.join("apksigner")).unwrap().set_modified(time).unwrap();
        let error = held(&sha256).unwrap_err();
        assert!(error.contains("is not what Google released") && error.contains("Nothing of it was used"), "{error}");
        fs::write(at.join("apksigner"), "one").unwrap();
        assert!(held(&sha256).is_ok());
        for more in ["extra.jar", "lib/package.xml"] {
            fs::write(at.join(more), "").unwrap();
            assert!(held(&sha256).is_err(), "{more} was not seen");
            fs::remove_file(at.join(more)).unwrap();
        }
        assert!(held(&sha256).is_ok());
        assert!(held(&"0".repeat(64)).is_err(), "the mark is of another list");
        // A part of a package is refused with the command for the whole.
        let error = held_to(&sdk, "ndk;1.0;toolchains;llvm", "", &seen).unwrap_err();
        assert!(error.starts_with("ndk;1.0 is not in the Android SDK") && error.ends_with("sdkmanager \"ndk;1.0\""), "{error}");
        fs::create_dir_all(sdk.join("ndk/9.9/toolchains/llvm")).unwrap();
        assert!(ndk_linker(&sdk, "arm64-v8a").unwrap_err().starts_with(&format!("{NDK} is not in")), "a newer one is another one");
    }

    #[test]
    fn the_list_has_what_every_system_needs_once() {
        let rows: Vec<Vec<&str>> = PACKAGES.lines().filter(|line| !line.starts_with('#')).map(|line| line.split(' ').collect()).collect();
        assert!(rows.iter().all(|row| row.len() == 4 && row[3].len() == 64 && row[2].parse::<u32>().is_ok()), "{rows:?}");
        let systems = |package: &str| rows.iter().filter(|row| row[0] == package).map(|row| row[1]).collect::<Vec<_>>();
        assert_eq!(systems(&build_tools()), ["linux", "macos", "windows"]);
        assert_eq!(systems(&platform()), ["any"]);
        assert_eq!(systems(&format!("{NDK};toolchains;llvm;prebuilt;darwin-x86_64")), ["macos"]);
        // scripts/setup installs what is asked for here, so nobody meets the refusal on a machine it prepared.
        let versions = fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts/setup/versions.env")).unwrap();
        let installed = versions.lines().find_map(|line| line.strip_prefix("ANDROID_PACKAGES=")).unwrap();
        for package in [build_tools(), platform(), NDK.to_string()] {
            assert!(installed.trim_matches('"').split(' ').any(|it| it == package), "{package} is not in versions.env: {installed}");
        }
    }

    /// The SDK on this machine, against the list.
    #[test]
    fn the_installed_packages_are_googles() {
        let Some(sdk) = crate::paths::find_android_sdk() else {
            assert!(std::env::var_os("SCION_REQUIRE_JVM").is_none(), "SCION_REQUIRE_JVM is set and there is no Android SDK");
            eprintln!("not executed: no Android SDK");
            return;
        };
        for made in [tool(&sdk, "aapt2"), platform_jar(&sdk), ndk_linker(&sdk, "arm64-v8a")] {
            match made {
                Ok(path) => assert!(path.is_file(), "{}", path.display()),
                Err(why) if why.contains("is not in the Android SDK") && std::env::var_os("SCION_REQUIRE_JVM").is_none() => eprintln!("not executed: {why}"),
                Err(why) => panic!("{why}"),
            }
        }
    }
}
