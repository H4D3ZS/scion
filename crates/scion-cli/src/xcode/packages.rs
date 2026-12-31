//! The Swift packages that iOS adapters use. Scion declares and pins, and Xcode resolves: a manifest names each
//! with one exact version, and the app keeps Xcode's `Package.resolved`, which has the commit of every package
//! and of what those pull in. A build takes what is in that file, or does not begin.
//!
//! ```toml
//! [ios]
//! swift_packages = ["https://github.com/stripe/stripe-ios 24.1.2 StripePaymentSheet"]
//! ```

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::{Objects, quote};
use crate::release::run_logged;

/// What Xcode calls its lock file, and what the app keeps it as, beside its `scion.toml`.
pub(crate) const LOCK: &str = "Package.resolved";

/// Where Xcode looks for it in a project.
pub(super) const IN_PROJECT: &str = "project.xcworkspace/xcshareddata/swiftpm/Package.resolved";

/// One package that an adapter uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SwiftPackage {
    pub url: String,
    pub version: String,
    /// The library products the adapter imports from.
    pub products: Vec<String>,
}

impl SwiftPackage {
    /// Reads `<https url> <version> <product>[,<product>]`.
    pub(crate) fn parse(line: &str) -> Result<Self, String> {
        let fail = |why: &str| format!("swift_packages has \"{line}\": {why}");
        let [url, version, products] = line.split_whitespace().collect::<Vec<_>>()[..] else {
            return Err(fail("it has to be \"<https url> <exact version> <product>[,<product>]\""));
        };
        crate::supply_chain::validate_fetch_url(url).map_err(|e| fail(&e))?;
        let core = version.split(['-', '+']).next().unwrap_or_default();
        let is_exact = core.split('.').count() == 3
            && core.split('.').all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
            && version.bytes().all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b));
        if !is_exact {
            return Err(fail("the version has to be one exact version, such as 24.1.2"));
        }
        let products: Vec<String> = products.split(',').map(str::to_string).collect();
        let is_name = |name: &String| !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b));
        if !products.iter().all(is_name) {
            return Err(fail("a product has a name of letters, digits, - and _"));
        }
        Ok(Self { url: url.to_string(), version: version.to_string(), products })
    }

    /// Two ways to write one address are one package.
    fn location(&self) -> String {
        location(&self.url)
    }
}

fn location(url: &str) -> String {
    url.trim_end_matches('/').trim_end_matches(".git").to_ascii_lowercase()
}

/// `packages`, each once with the products of all who use it. Two versions of one are an error: an app has one.
pub(crate) fn merged<'a>(packages: impl Iterator<Item = &'a SwiftPackage>) -> Result<Vec<SwiftPackage>, String> {
    let mut all: Vec<SwiftPackage> = Vec::new();
    for package in packages {
        match all.iter_mut().find(|known| known.location() == package.location()) {
            None => all.push(package.clone()),
            Some(known) if known.version != package.version => {
                return Err(format!(
                    "two plugins of this app need {} in different versions, {} and {}",
                    package.url, known.version, package.version
                ));
            }
            Some(known) => {
                let new: Vec<String> = package.products.iter().filter(|name| !known.products.contains(name)).cloned().collect();
                known.products.extend(new);
            }
        }
    }
    Ok(all)
}

/// The app's lock file, if it has every one of `packages` in the version that is declared.
pub(crate) fn locked(project_root: &Path, packages: &[SwiftPackage]) -> Result<Vec<u8>, String> {
    let path = project_root.join(LOCK);
    let fix = "Run `scion plugin lock` and commit the file";
    let bytes = fs::read(&path).map_err(|_| {
        format!("the app has Swift packages and no {LOCK}, which pins what they and their dependencies are. {fix}")
    })?;
    let resolved: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|e| format!("{} cannot be read: {e}. {fix}", path.display()))?;
    let pins = resolved["pins"].as_array().map(Vec::as_slice).unwrap_or_default();
    for package in packages {
        let pin = pins.iter().find(|pin| pin["location"].as_str().is_some_and(|at| location(at) == package.location()));
        let state = pin.map(|pin| &pin["state"]);
        let has_commit = state.is_some_and(|state| state["revision"].as_str().is_some_and(|it| it.len() >= 40));
        match state.and_then(|state| state["version"].as_str()) {
            Some(version) if version == package.version && has_commit => {}
            Some(version) if version != package.version => {
                return Err(format!("{LOCK} has {} {version}, and a plugin needs {}. {fix}", package.url, package.version));
            }
            _ => return Err(format!("{LOCK} does not pin {} {}. {fix}", package.url, package.version)),
        }
    }
    Ok(bytes)
}

/// Arguments that keep `xcodebuild` to the lock file of the app at `project_root`, if it has one.
pub(crate) fn only_locked(project_root: &Path) -> &'static [&'static str] {
    if project_root.join(LOCK).is_file() { &["-onlyUsePackageVersionsFromResolvedFile"] } else { &[] }
}

/// Puts the lock file where Xcode looks for it in `project`, or takes away the one of an app that has no package
/// any more.
pub(super) fn write_lock(project: &Path, lock: Option<&[u8]>) -> Result<(), String> {
    let path = project.join(IN_PROJECT);
    match lock {
        Some(bytes) => super::write_file(&path, bytes),
        None => {
            let _ = fs::remove_file(path);
            Ok(())
        }
    }
}

/// Has Xcode resolve the packages of `project`, a generated one without a lock file, and returns the one it makes.
pub(super) fn resolve(project: &Path, work: &Path) -> Result<Vec<u8>, String> {
    let mut xcodebuild = Command::new("xcodebuild");
    xcodebuild.arg("-resolvePackageDependencies").arg("-project").arg(project).args(["-scheme", super::SCHEME]);
    xcodebuild.arg("-clonedSourcePackagesDirPath").arg(work.join("packages")).arg("-derivedDataPath").arg(work.join("derived"));
    run_logged(&mut xcodebuild, "xcodebuild -resolvePackageDependencies")?;
    let made: PathBuf = project.join(IN_PROJECT);
    fs::read(&made).map_err(|e| format!("Xcode resolved the packages and wrote no {}: {e}", made.display()))
}

/// Has Xcode load the packages of `project` as its lock file has them, those among them that no plugin names itself. It fails
/// where the file lacks one.
pub(super) fn resolve_locked(project: &Path) -> Result<(), String> {
    let mut xcodebuild = Command::new("xcodebuild");
    xcodebuild.args(["-resolvePackageDependencies", "-onlyUsePackageVersionsFromResolvedFile", "-project"]).arg(project).args(["-scheme", super::SCHEME]);
    run_logged(&mut xcodebuild, "xcodebuild -resolvePackageDependencies")
        .map_err(|e| format!("{LOCK} does not have every package. Run `scion plugin lock` and commit the file.\n{e}"))
}

/// Address, version and commit of each package in a lock file.
fn pins(lock: &[u8]) -> Vec<(String, String, String)> {
    let resolved: serde_json::Value = serde_json::from_slice(lock).unwrap_or_default();
    let text = |value: &serde_json::Value| value.as_str().unwrap_or_default().to_string();
    let pins = resolved["pins"].as_array().cloned().unwrap_or_default();
    pins.iter().map(|pin| (location(&text(&pin["location"])), text(&pin["state"]["version"]), text(&pin["state"]["revision"]))).collect()
}

/// One line for each package that `after` has and `before` does not, for a person: who has it, its version and its commit.
pub(super) fn new_in(before: &[u8], after: &[u8]) -> Vec<String> {
    let known = pins(before);
    pins(after).into_iter().filter(|pin| !known.contains(pin)).map(|(at, version, commit)| format!("{at} {version}, commit {commit}")).collect()
}

/// Refuses `after`, a new lock file, if it has a version that `before` has too and that is another commit now. A tag can be moved,
/// and a version that was released does not change.
pub(super) fn unmoved(before: &[u8], after: &[u8]) -> Result<(), String> {
    let known = pins(before);
    for (at, version, revision) in pins(after) {
        if let Some((.., old)) = known.iter().find(|(place, tag, old)| *place == at && *tag == version && *old != revision) {
            return Err(format!(
                "{at} {version} is another commit than the one that is locked: {revision}, and it was {old}. A version that was released \
                 does not change, so its tag was moved. Nothing was locked. If you know why, delete {LOCK} and lock again"
            ));
        }
    }
    Ok(())
}

/// What a project needs of its packages.
#[derive(Default)]
pub(super) struct Rendered {
    /// The packages, for the project object.
    pub(super) references: Vec<String>,
    /// The products, for the targets that use them.
    pub(super) products: Vec<String>,
    /// The products again, for the link phase of the app.
    pub(super) links: Vec<String>,
}

/// Adds `packages` to `objects`.
pub(super) fn render(objects: &mut Objects, packages: &[SwiftPackage]) -> Rendered {
    let mut made = Rendered::default();
    for package in packages {
        let reference = objects.add(
            &format!("package:{}", package.location()),
            "XCRemoteSwiftPackageReference",
            &format!(
                "repositoryURL = {}; requirement = {{ kind = exactVersion; version = {}; }};",
                quote(&package.url),
                quote(&package.version)
            ),
        );
        for product in &package.products {
            let id = objects.add(
                &format!("package-product:{}:{product}", package.location()),
                "XCSwiftPackageProductDependency",
                &format!("package = {reference}; productName = {};", quote(product)),
            );
            made.links.push(objects.add(
                &format!("build:link:package:{}:{product}", package.location()),
                "PBXBuildFile",
                &format!("productRef = {id};"),
            ));
            made.products.push(id);
        }
        made.references.push(reference);
    }
    made
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ship::TempDirGuard;

    const PAY: &str = "https://github.com/pay/pay-ios 24.1.2 PaySheet,PayCore";

    #[test]
    fn a_package_has_one_exact_version_and_a_safe_address() {
        let pay = SwiftPackage::parse(PAY).unwrap();
        assert_eq!((pay.version.as_str(), pay.products.len()), ("24.1.2", 2));
        for (line, why) in [
            ("https://github.com/pay/pay-ios", "it has to be"),
            ("http://github.com/pay/pay-ios 1.0.0 Pay", "https"),
            ("https://github.com/pay/pay-ios main Pay", "one exact version"),
            ("https://github.com/pay/pay-ios 24.1 Pay", "one exact version"),
            ("https://github.com/pay/pay-ios ^1.0.0 Pay", "one exact version"),
            ("https://github.com/pay/pay-ios 1.0.0 Pay\";", "a product has a name"),
            ("https://github.com/pay/pay-ios 1.0.0 Pay,", "a product has a name"),
        ] {
            let error = SwiftPackage::parse(line).unwrap_err();
            assert!(error.contains(why), "{line}: {error}");
        }
    }

    #[test]
    fn plugins_share_a_package_and_cannot_have_two_versions_of_it() {
        let pay = SwiftPackage::parse(PAY).unwrap();
        let same = SwiftPackage::parse("https://github.com/Pay/pay-ios.git 24.1.2 PayCore,PayCard").unwrap();
        let all = merged([&pay, &same].into_iter()).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].products, ["PaySheet", "PayCore", "PayCard"]);
        let other = SwiftPackage { version: "25.0.0".into(), ..pay.clone() };
        let error = merged([&pay, &other].into_iter()).unwrap_err();
        assert!(error.contains("24.1.2 and 25.0.0"), "{error}");
    }

    #[test]
    fn a_version_whose_tag_was_moved_is_not_locked_again() {
        let lock = |version: &str, revision: char| {
            format!(
                "{{\"pins\":[{{\"location\":\"https://github.com/pay/pay-ios.git\",\"state\":{{\"revision\":\"{}\",\"version\":\"{version}\"}}}}],\"version\":3}}",
                revision.to_string().repeat(40)
            )
            .into_bytes()
        };
        let first = lock("24.1.2", 'a');
        assert_eq!(unmoved(b"", &first), Ok(()), "a first lock");
        assert_eq!(unmoved(&first, &first), Ok(()));
        assert_eq!(new_in(b"", &first), [format!("https://github.com/pay/pay-ios 24.1.2, commit {}", "a".repeat(40))]);
        assert_eq!(new_in(&first, &first), Vec::<String>::new());
        assert_eq!(unmoved(&first, &lock("24.1.3", 'b')), Ok(()), "another version");
        let error = unmoved(&first, &lock("24.1.2", 'b')).unwrap_err();
        assert!(error.contains("pay-ios 24.1.2 is another commit") && error.contains("Nothing was locked"), "{error}");
    }

    #[test]
    fn a_build_takes_what_the_lock_file_pins_or_does_not_begin() {
        let app = TempDirGuard::new("swift_lock").unwrap();
        let packages = [SwiftPackage::parse(PAY).unwrap()];
        let refused = |why: &str| {
            let error = locked(app.path(), &packages).unwrap_err();
            assert!(error.contains(why) && error.contains("scion plugin lock"), "{error}");
        };
        refused("no Package.resolved");
        let write = |version: &str, revision: &str| {
            let text = format!(
                "{{\"pins\":[{{\"identity\":\"pay-ios\",\"kind\":\"remoteSourceControl\",\"location\":\"https://github.com/pay/pay-ios.git\",\
                 \"state\":{{\"revision\":\"{revision}\",\"version\":\"{version}\"}}}}],\"version\":3}}"
            );
            fs::write(app.path().join(LOCK), text).unwrap();
        };
        write("24.1.1", &"a".repeat(40));
        refused("has https://github.com/pay/pay-ios 24.1.1, and a plugin needs 24.1.2");
        write("24.1.2", "");
        refused("does not pin");
        fs::write(app.path().join(LOCK), "{}").unwrap();
        refused("does not pin");
        fs::write(app.path().join(LOCK), "no json").unwrap();
        refused("cannot be read");
        write("24.1.2", &"a".repeat(40));
        assert!(locked(app.path(), &packages).is_ok());
    }
}
