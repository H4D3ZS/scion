#!/usr/bin/env python3
"""Makes and checks the list of everything that Gradle loads for Scion's own part of an Android build.

    scripts/android-gradle-list.py            compares every line with what the publishers serve (under a minute)
    scripts/android-gradle-list.py --make     writes the list anew: after another version in crates/scion-cli/src/gradle.rs

The list is crates/scion-cli/bundled/android-gradle/toolchain.sha256, and gradle.rs lets Gradle load nothing else. It was made
on one computer. The comparison shows that this computer had the files that Google and Maven Central publish: a file has
to have the SHA-256 of the list and the SHA-1 that its repository serves beside it. It takes the files from Gradle's
caches and loads only those that are not there.

--make has Gradle build an empty app and one with a Kotlin file, each as a debug package, a release package and a bundle,
and adds `aapt2`, the one program among the files, for the systems that it did not run on. Look at the change of the list
before you commit it, and run the check again.
"""
import argparse, concurrent.futures, hashlib, os, pathlib, re, subprocess, sys, tempfile, urllib.error, urllib.request
import xml.etree.ElementTree as xml

ROOT = pathlib.Path(__file__).resolve().parent.parent
LIST = ROOT / "crates/scion-cli/bundled/android-gradle/toolchain.sha256"
SOURCE = (ROOT / "crates/scion-cli/src/gradle.rs").read_text()
HOME = pathlib.Path.home()
CACHES = [HOME / ".scion/cache/gradle", pathlib.Path(os.environ.get("GRADLE_USER_HOME", HOME / ".gradle"))]
REPOSITORIES = ["https://dl.google.com/dl/android/maven2", "https://repo.maven.apache.org/maven2"]
SYSTEMS = ["osx", "linux", "windows"]
AAPT2 = "com.android.tools.build:aapt2:"


def constant(name):
    return re.search(rf'const {name}: &str = "([^"]+)"', SOURCE)[1]


def load(url):
    """What is at `url`, or None if there is nothing."""
    try:
        with urllib.request.urlopen(url, timeout=60) as answer:
            return answer.read()
    except urllib.error.HTTPError as error:
        if error.code == 404:
            return None
        raise


def address(component, name):
    group, artifact, version = component.split(":")
    return f"{group.replace('.', '/')}/{artifact}/{version}/{name}"


def rows():
    return [line.split(" ") for line in LIST.read_text().splitlines() if line and not line.startswith("#")]


def cached(component, name):
    for cache in CACHES:
        for path in (cache / "caches/modules-2/files-2.1").joinpath(*component.split(":")).glob(f"*/{name}"):
            return path.read_bytes()


def fault(row):
    """What is wrong with a line of the list, or None."""
    component, name, sha256 = row
    where = address(component, name)
    for repository in REPOSITORIES:
        published = load(f"{repository}/{where}.sha1")
        if published is None:
            continue
        data = cached(component, name) or load(f"{repository}/{where}")
        if hashlib.sha256(data).hexdigest() != sha256:
            return f"{component} {name}: the list has another SHA-256 than the file"
        if hashlib.sha1(data).hexdigest() != published.decode().split()[0].lower():
            return f"{component} {name}: {repository} publishes another file"
        return None
    return f"{component} {name}: neither Google nor Maven Central has it"


def check():
    listed = rows()
    with concurrent.futures.ThreadPoolExecutor(16) as pool:
        faults = [found for found in pool.map(fault, listed) if found]
    for found in faults:
        print(found)
    print(f"{len(listed) - len(faults)} of {len(listed)} files are those that Google and Maven Central publish")
    return 1 if faults or not listed else 0


BUILD = """plugins {{ id("com.android.application") version "{plugin}" }}
android {{
    namespace = "dev.scion.list"
    compileSdk = 36
    buildToolsVersion = "{tools}"
    defaultConfig {{ applicationId = "dev.scion.list"; minSdk = 24; targetSdk = 36 }}
    lint {{ checkReleaseBuilds = false }}
    buildTypes.getByName("debug") {{ signingConfig = null }}
}}
"""
SETTINGS = """pluginManagement { repositories { google(); mavenCentral() } }
dependencyResolutionManagement { repositories { google(); mavenCentral() } }
rootProject.name = "app"
"""


def gradle():
    version = constant("GRADLE")
    for cache in CACHES:
        for path in cache.glob(f"wrapper/dists/gradle-{version}-bin/*/gradle-{version}/bin/gradle"):
            return path
    sys.exit(f"Gradle {version} is not unpacked here: package any app with a Kotlin plugin first, and Scion fetches it")


def made(kotlin):
    """What Gradle loads for an app with nothing in it, or with one Kotlin file."""
    with tempfile.TemporaryDirectory(prefix="scion-gradle-list-") as at:
        at = pathlib.Path(at)
        files = {
            "settings.gradle.kts": SETTINGS,
            "build.gradle.kts": BUILD.format(plugin=constant("ANDROID_GRADLE_PLUGIN"), tools=re.search(r'BUILD_TOOLS: &str = "([^"]+)"', (ROOT / "crates/scion-cli/src/android_sdk.rs").read_text())[1]),
            "gradle.properties": f"android.useAndroidX=true\nandroid.builtInKotlin={str(kotlin).lower()}\n",
            "src/main/AndroidManifest.xml": "<manifest/>\n",
        }
        if kotlin:
            files["src/main/kotlin/Empty.kt"] = "package dev.scion.list\n\ninternal class Empty\n"
        for name, text in files.items():
            (at / name).parent.mkdir(parents=True, exist_ok=True)
            (at / name).write_text(text)
        subprocess.run([gradle(), "--write-verification-metadata", "sha256", "-Pandroid.builder.sdkDownload=false", "--no-build-cache", "--no-daemon", "--console=plain",
                        "assembleDebug", "assembleRelease", "bundleRelease"], cwd=at, check=True, env={**os.environ, "GRADLE_USER_HOME": str(CACHES[0])})
        space = "{https://schema.gradle.org/dependency-verification}"
        for component in xml.parse(at / "gradle/verification-metadata.xml").getroot().iter(space + "component"):
            name = ":".join(component.get(key) for key in ("group", "name", "version"))
            for artifact in component.iter(space + "artifact"):
                [sha256] = [it.get("value") for it in artifact.iter(space + "sha256")]
                yield (name, artifact.get("name")), sha256


def make():
    files = dict(made(False)) | dict(made(True))
    [(component, name)] = [key for key in files if key[0].startswith(AAPT2) and key[1].endswith(".jar")]
    for system in SYSTEMS:
        other = re.sub(r"-(osx|linux|windows)\.jar$", f"-{system}.jar", name)
        if (component, other) not in files:
            files[component, other] = hashlib.sha256(load(f"{REPOSITORIES[0]}/{address(component, other)}")).hexdigest()
    head = (
        f"# The SHA-256 of everything that Gradle {constant('GRADLE')} loads for the Android Gradle plugin {constant('ANDROID_GRADLE_PLUGIN')} and the Kotlin it brings: `group:name:version file sha256`.\n"
        "# scripts/android-gradle-list.py --make wrote it, and without --make compares it with what Google and Maven Central publish.\n"
    )
    LIST.write_text(head + "".join(f"{component} {name} {sha256}\n" for (component, name), sha256 in sorted(files.items())))
    print(f"{len(files)} files are in {LIST.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    options = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    options.add_argument("--make", action="store_true", help="write the list anew")
    sys.exit(make() if options.parse_args().make else check())
