//! Android App Bundles without Gradle: packs the base module, has bundletool make the bundle, and
//! checks the bundle together with the APKs Google Play would make from it.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, SystemTime};

use crate::bundletool::Bundletool;
use crate::release::{run_logged, unzip};
use crate::release_audit::{AuditedBinary, audit_android_binaries, files_under, relative};
use crate::store_audit::{Audit, audit_android_manifest};

/// 1 January 1980 UTC, the earliest time a ZIP archive can hold.
const ZIP_EPOCH: Duration = Duration::from_secs(315_532_800);

/// Zips the module laid out in `dir`. The same files give the same bytes, whenever and in whatever
/// order they were written.
fn pack_module(dir: &Path, module: &Path) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("failed to pack {}: {e}", dir.display());
    let mut names = Vec::new();
    for path in files_under(dir)? {
        let file = fs::File::options().write(true).open(&path).map_err(fail)?;
        file.set_modified(SystemTime::UNIX_EPOCH + ZIP_EPOCH).map_err(fail)?;
        names.push(relative(&path, dir));
    }
    names.sort();
    let module = std::path::absolute(module).map_err(fail)?;
    run_logged(
        Command::new("zip")
            .args(["-q", "-X", "-D"])
            .arg(module)
            .args(names)
            .env("TZ", "UTC")
            .current_dir(dir),
        "zip",
    )
}

/// Builds the unsigned bundle `aab` from the base module laid out in `module_dir`.
pub(crate) fn build(tool: &Bundletool, module_dir: &Path, aab: &Path) -> Result<(), String> {
    let module = aab.with_file_name("base.zip");
    pack_module(module_dir, &module)?;
    tool.run(&[
        "build-bundle".to_string(),
        format!("--modules={}", module.display()),
        format!("--output={}", aab.display()),
    ])?;
    let _ = fs::remove_file(module);
    Ok(())
}

/// Checks a finished bundle: that bundletool accepts it, that its manifest follows the store's rules,
/// and that the APKs made from it hold the native and dex code of `bundled`, which passed the audit,
/// and no other. Uses `work` for temporary files.
pub(crate) fn audit_bundle(
    tool: &Bundletool,
    aab: &Path,
    own_library: &str,
    has_vendor_code: bool,
    bundled: &[AuditedBinary],
    work: &Path,
) -> Result<Audit, String> {
    let bundle = format!("--bundle={}", aab.display());
    tool.run(&["validate".to_string(), bundle.clone()])?;
    let manifest = tool.run(&["dump".to_string(), "manifest".to_string(), bundle.clone()])?;
    let mut audit = audit_android_manifest(&manifest);

    let set = work.join("bundle.apks");
    let _ = fs::remove_file(&set);
    fs::create_dir_all(work).map_err(|e| format!("failed to create {}: {e}", work.display()))?;
    tool.run(&["build-apks".to_string(), bundle, format!("--output={}", set.display())])?;
    let unpacked = work.join("apks");
    unzip(&set, &unpacked)?;
    let _ = fs::remove_file(&set);
    audit.errors.extend(audit_apk_set(&unpacked, own_library, has_vendor_code, bundled)?);
    let _ = fs::remove_dir_all(&unpacked);
    Ok(audit)
}

/// Audits the APKs in an unzipped `.apks` set (SCION016), and returns what is wrong with them.
/// Warnings are left out: they are those of the bundle, which holds the same files.
fn audit_apk_set(
    set: &Path,
    own_library: &str,
    has_vendor_code: bool,
    bundled: &[AuditedBinary],
) -> Result<Vec<String>, String> {
    let is_apk = |path: &Path| path.extension().is_some_and(|ext| ext == "apk");
    let mut apks = files_under(set)?;
    apks.retain(|path| is_apk(path));
    if apks.is_empty() {
        return Err("bundletool made no APK from the bundle".to_string());
    }
    for apk in &apks {
        let packed = apk.with_extension("zip");
        fs::rename(apk, &packed).map_err(|e| format!("failed to unpack {}: {e}", apk.display()))?;
        unzip(&packed, apk)?;
        let _ = fs::remove_file(&packed);
    }
    let found = audit_android_binaries(set, own_library, has_vendor_code);
    let mut errors = found.audit.errors;
    let known: BTreeSet<&str> = bundled.iter().map(|binary| binary.sha256.as_str()).collect();
    for binary in found.binaries.iter().filter(|b| !known.contains(b.sha256.as_str())) {
        errors.push(format!("SCION016: {} is not in the bundle it was made from", binary.path));
    }
    Ok(errors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin::sha256_hex;
    use crate::ship::{TempDirGuard, inspect_zip_entries};

    fn write(root: &Path, name: &str, contents: &[u8]) {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }

    #[test]
    fn a_module_does_not_depend_on_when_or_in_what_order_it_was_written() {
        let dir = TempDirGuard::new("aab_module").unwrap();
        let files = ["manifest/AndroidManifest.xml", "dex/classes.dex", "lib/arm64-v8a/libapp.so"];
        let packed = |name: &str, files: &[&str], age: u64| {
            let root = dir.path().join(name);
            for file in files {
                write(&root, file, file.as_bytes());
                let written = fs::File::options().write(true).open(root.join(file)).unwrap();
                written.set_modified(SystemTime::now() - Duration::from_secs(age)).unwrap();
            }
            let zip = dir.path().join(format!("{name}.zip"));
            pack_module(&root, &zip).unwrap();
            (fs::read(&zip).unwrap(), inspect_zip_entries(&zip).unwrap())
        };
        let (first, entries) = packed("first", &files, 0);
        let reversed: Vec<&str> = files.iter().rev().copied().collect();
        assert_eq!(first, packed("second", &reversed, 86_400).0);
        // No entries for directories, which bundletool has no use for.
        assert_eq!(entries, ["dex/classes.dex", "lib/arm64-v8a/libapp.so", "manifest/AndroidManifest.xml"]);
    }

    #[test]
    fn an_apk_may_hold_only_what_was_audited_in_its_bundle() {
        let dir = TempDirGuard::new("aab_apks").unwrap();
        let library = b"\x7fELF not a real library";
        let dex = b"dex\n035\0Ljava/lang/Object;";
        let audited = |shipped_dex: &[u8], bundled_dex: &[u8]| {
            let (split, set) = (dir.path().join("split"), dir.path().join("set"));
            let _ = fs::remove_dir_all(&set);
            write(&split, "classes.dex", shipped_dex);
            write(&split, "lib/arm64-v8a/libapp.so", library);
            fs::create_dir_all(set.join("splits")).unwrap();
            let apk = set.join("splits/base-master.apk");
            pack_module(&split, &apk).unwrap();
            let bundled: Vec<AuditedBinary> = [&library[..], bundled_dex]
                .iter()
                .map(|bytes| AuditedBinary {
                    path: String::new(),
                    sha256: sha256_hex(bytes),
                    size_bytes: 0,
                    findings: Vec::new(),
                })
                .collect();
            audit_apk_set(&set, "libapp.so", false, &bundled).unwrap()
        };
        let about = |errors: &[String], text: &str| errors.iter().filter(|e| e.contains(text)).count();

        let same = audited(dex, dex);
        assert_eq!(about(&same, "is not in the bundle"), 0, "{same:?}");
        // The files inside the APK are read: this library cannot be parsed.
        assert!(about(&same, "base-master.apk/lib/arm64-v8a/libapp.so") > 0, "{same:?}");
        assert_eq!(about(&audited(dex, b"dex\nother"), "classes.dex is not in the bundle"), 1);
        let loader = b"dex\n035\0Ldalvik/system/DexClassLoader;";
        assert_eq!(about(&audited(loader, loader), "loads code at run time"), 1);

        let empty = dir.path().join("empty");
        fs::create_dir_all(&empty).unwrap();
        assert!(audit_apk_set(&empty, "libapp.so", false, &[]).is_err());
    }
}
