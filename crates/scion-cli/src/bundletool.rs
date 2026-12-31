//! Google's `bundletool`, which builds and checks Android App Bundles.
//!
//! It runs with the release's signing setup around it, so Scion starts only the pinned release, or
//! one the user named. It never downloads anything: [`INSTALL`] is for the user to run.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::paths::{find_jdk_tool, find_tool_in_path, scion_home};
use crate::plugin::sha256_file;

/// The release Scion is tested with.
pub const VERSION: &str = "1.18.3";

/// SHA-256 of that release's jar, as GitHub publishes it for the asset.
pub const SHA256: &str = "a099cfa1543f55593bc2ed16a70a7c67fe54b1747bb7301f37fdfd6d91028e29";

/// Names the bundletool to use, whatever its hash: a `.jar`, or a program.
pub const PATH_VAR: &str = "BUNDLETOOL_JAR";

/// Downloads the pinned release to where Scion looks for it, and checks it.
pub const INSTALL: &str = "mkdir -p ~/.scion/tools/bundletool/1.18.3 && \
cd ~/.scion/tools/bundletool/1.18.3 && \
curl -fLO https://github.com/google/bundletool/releases/download/1.18.3/bundletool-all-1.18.3.jar && \
echo 'a099cfa1543f55593bc2ed16a70a7c67fe54b1747bb7301f37fdfd6d91028e29  bundletool-all-1.18.3.jar' \
| shasum -a 256 -c";

/// A bundletool that may be started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bundletool {
    /// The jar, or the program [`PATH_VAR`] names.
    pub path: PathBuf,
    /// Whether it is the pinned release.
    pub is_pinned: bool,
}

impl Bundletool {
    /// What to say of one that is not the release that Scion names.
    pub(crate) fn unpinned(&self) -> Option<String> {
        (!self.is_pinned).then(|| format!("bundletool is {}, which {PATH_VAR} names, and not the release {VERSION} that Scion has the checksum of", self.path.display()))
    }

    /// What to say of it before a build, unless it is one that `for_a_store` refuses.
    pub(crate) fn allowed(&self, for_a_store: bool) -> Result<Option<String>, String> {
        match self.unpinned() {
            Some(unpinned) if for_a_store => Err(format!("{unpinned}. A build for a store takes only that one: unset {PATH_VAR}")),
            said => Ok(said),
        }
    }
}

/// Where the pinned release is kept.
pub fn installed_jar() -> PathBuf {
    let dir = scion_home().join("tools").join("bundletool").join(VERSION);
    dir.join(format!("bundletool-all-{VERSION}.jar"))
}

/// Finds bundletool: the one [`PATH_VAR`] names, the installed one, or the one on `PATH`.
pub fn find() -> Result<Bundletool, String> {
    let named = std::env::var_os(PATH_VAR).filter(|value| !value.is_empty());
    resolve(
        named.map(PathBuf::from).as_deref(),
        &installed_jar(),
        find_tool_in_path("bundletool").as_deref(),
        SHA256,
    )
}

fn resolve(
    named: Option<&Path>,
    installed: &Path,
    on_path: Option<&Path>,
    sha256: &str,
) -> Result<Bundletool, String> {
    if let Some(path) = named {
        if !path.is_file() {
            return Err(format!("{PATH_VAR} names {}, which is not a file", path.display()));
        }
        return Ok(Bundletool {
            path: path.to_path_buf(),
            is_pinned: sha256_file(path)? == sha256,
        });
    }
    let jar = if installed.is_file() {
        installed.to_path_buf()
    } else if let Some(program) = on_path {
        jar_behind(program).ok_or_else(|| {
            format!(
                "cannot tell which bundletool {} starts; set {PATH_VAR} to use it, or install \
                 {VERSION} with: {INSTALL}",
                program.display()
            )
        })?
    } else {
        return Err(format!("bundletool is not installed; install it with: {INSTALL}"));
    };
    let found = sha256_file(&jar)?;
    if found != sha256 {
        return Err(format!(
            "{} is not bundletool {VERSION}: its SHA-256 is {found}, not {sha256}. Set {PATH_VAR} to \
             use it anyway, or replace it with: {INSTALL}",
            jar.display()
        ));
    }
    Ok(Bundletool { path: jar, is_pinned: true })
}

/// The jar a `bundletool` on `PATH` runs: itself, or the one its launcher script names.
fn jar_behind(program: &Path) -> Option<PathBuf> {
    let bytes = fs::read(program).ok()?;
    if bytes.starts_with(b"PK") {
        return Some(program.to_path_buf());
    }
    String::from_utf8(bytes)
        .ok()?
        .split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '='))
        .filter(|word| word.ends_with(".jar"))
        .map(PathBuf::from)
        .find(|jar| jar.is_absolute() && jar.is_file())
}

impl Bundletool {
    /// Runs a bundletool command and returns what it prints. Scion's own standard output is for the
    /// JSON report.
    pub fn run(&self, args: &[String]) -> Result<String, String> {
        let mut command = if self.path.extension().is_some_and(|ext| ext == "jar") {
            let java = find_jdk_tool("java").ok_or("bundletool needs a Java runtime; set JAVA_HOME")?;
            let mut command = Command::new(java);
            command.arg("-jar").arg(&self.path);
            command
        } else {
            Command::new(&self.path)
        };
        let name = args.first().map(String::as_str).unwrap_or_default();
        let output = command
            .args(args)
            .output()
            .map_err(|e| format!("failed to run bundletool {name}: {e}"))?;
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        // No exit code: the system stopped the program, as when a Java runtime crashes.
        if output.status.code().is_none() {
            let program = command.get_program().to_string_lossy();
            return Err(format!(
                "bundletool {name}: {program} crashed ({}). Set JAVA_HOME to another JDK, such as 17 or 21",
                output.status
            ));
        }
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!("bundletool {name} failed: {} {}", stdout.trim(), stderr.trim()));
        }
        Ok(stdout)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin::sha256_hex;
    use crate::ship::TempDirGuard;

    #[test]
    fn the_install_command_fetches_what_the_code_accepts() {
        assert!(INSTALL.contains(SHA256));
        assert_eq!(INSTALL.matches(&format!("bundletool-all-{VERSION}.jar")).count(), 2);
        let dir = format!(".scion/tools/bundletool/{VERSION}");
        assert!(INSTALL.contains(&dir) && installed_jar().to_string_lossy().contains(&dir));
    }

    #[cfg(unix)]
    #[test]
    fn a_crash_names_the_program_and_the_way_out() {
        use std::os::unix::fs::PermissionsExt;

        let dir = TempDirGuard::new("bundletool_crash").unwrap();
        let path = dir.path().join("bundletool");
        fs::write(&path, "#!/bin/sh\nkill -9 $$\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        let error = Bundletool { path: path.clone(), is_pinned: false }.run(&["validate".into()]).unwrap_err();
        assert!(error.contains(&*path.to_string_lossy()) && error.contains("JAVA_HOME"), "{error}");
    }

    #[test]
    fn only_a_named_jar_may_be_another_release() {
        let dir = TempDirGuard::new("bundletool").unwrap();
        let write = |name: &str, contents: &str| {
            let path = dir.path().join(name);
            fs::write(&path, contents).unwrap();
            path
        };
        let good = write("good.jar", "PK good");
        let other = write("other.jar", "PK other");
        let absent = dir.path().join("absent.jar");
        let hash = sha256_hex(b"PK good");
        let resolve = |named: Option<&Path>, installed: &Path, on_path: Option<&Path>| {
            resolve(named, installed, on_path, &hash)
        };
        let pinned = Ok(Bundletool { path: good.clone(), is_pinned: true });

        assert_eq!(resolve(None, &good, None), pinned);
        assert!(resolve(None, &other, None).unwrap_err().contains("is not bundletool"));
        // A bad install is not papered over by another one.
        assert!(resolve(None, &other, Some(&good)).is_err());
        assert!(resolve(None, &absent, None).unwrap_err().contains(INSTALL));

        assert_eq!(resolve(None, &absent, Some(&good)), pinned);
        assert!(resolve(None, &absent, Some(&other)).is_err());
        let launcher = |jar: &Path| {
            write("bundletool", &format!("#!/bin/bash\nexec java -jar \"{}\" \"$@\"\n", jar.display()))
        };
        assert_eq!(resolve(None, &absent, Some(&launcher(&good))), pinned);
        assert!(resolve(None, &absent, Some(&launcher(&other))).is_err());
        let opaque = write("opaque", "#!/bin/sh\nexec something\n");
        assert!(resolve(None, &absent, Some(&opaque)).unwrap_err().contains(PATH_VAR));

        let named: Result<_, String> = Ok(Bundletool { path: other.clone(), is_pinned: false });
        let unpinned = named.clone().unwrap();
        assert!(unpinned.allowed(true).unwrap_err().ends_with("unset BUNDLETOOL_JAR"));
        assert!(unpinned.allowed(false).unwrap().unwrap().contains("not the release"));
        assert_eq!(pinned.clone().unwrap().allowed(true), Ok(None));
        assert_eq!(resolve(Some(&other), &good, None), named);
        assert!(resolve(Some(&absent), &good, None).unwrap_err().contains(PATH_VAR));
    }
}
