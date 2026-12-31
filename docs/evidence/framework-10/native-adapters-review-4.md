# Fourth independent reading of the supply chain, 31 December 2026, at `62892454`: is every sentence of docs/SUPPLY_CHAIN.md true?

The reader's text with the state of each finding below it as of the commit that follows it. The readings before it:
[first](native-adapters-review.md), [second](native-adapters-review-2.md), [third](native-adapters-review-3.md).

**This was the last one.** What it showed is that a repository in which somebody wants to hide something cannot be searched to the end. So the
checks on the files of the app are there to help whoever reads a pull request, and the page promises nothing more of them.

**Not true, because** one of the rules can be walked around with a single setting and `scion check` then says PASS on an altered crate. Five more sentences promise more than the code does. *Proved*: ran with stock Cargo 1.98.1 and a finished `scion`. *Read*: code only. Paths are in `crates/scion-cli/src/`.

## Sentences that are not true
1. **"a `target/`, whatever its name, or `.scion/ios/` that is in Git: refused"** (`repository.rs:41-57`, `:127`). *Proved*, three ways in. Template in the path: `build-dir = "{workspace-root}/out"` is filled in by Cargo; the check looks for a directory with that literal name, Git fails there, and failure counts as fine. `out/` was committed with an altered `itoa`; in a fresh clone `scion check` gave **PASS**, and `cargo build --locked` linked it with `Cargo.lock` unchanged (the attacker needs the same compiler and the same `CARGO_HOME` path). Upper case: `Target/` or `.Scion/iOS/` on a Mac's disk; with `SCION_LOCAL_TARGET=1`, `Target/` also gave PASS on an altered `itoa`. Submodule: `.scion` as a Git submodule is not seen (proved only that it is not refused). *Correction:* refuse a `*-dir` value that contains `{`, compare names from `git ls-files` without regard to case, and refuse a submodule on the way.
    - State: *closed for the three ways, and the page promises less.* A `*-dir` with `{` is refused, letters are compared without their case, and a repository or a link in the place of the directory, or before it, is refused. Test: `what_was_built_before_is_not_in_git`.
2. **"Scion looks at these before it starts the first Cargo"** (`main.rs:160-169`, `xcode.rs:225,234`). *Proved* with a planted toolchain path: `scion phonycode build`, `scion doctor` and `scion storage status` ran the planted `cargo` (not in the list of commands); `scion check --static-only <path>` and `--strict <path>` look at the current directory, because only the first argument is read as the path; the build phase of the project from `scion open ios` ran the planted `cargo rustc`, and its call to `scion` ends in `2>/dev/null || true`, so a refusal is swallowed; `--dir <link>` checks the directories above the link, and Cargo reads those above the real one. *Correction:* look in every command, take the path from `path_operand`, resolve links first, and let the build phase stop on a refusal.
    - State: *closed.* Every command looks first, at every path among its arguments, and links are followed. The build phase for Xcode asks `scion lock --check`, and a no stops it, where `scion` is in `~/.cargo/bin`. Tests: `every_command_looks_at_the_repository_first`, `a_link_to_an_app_is_followed`, `the_xcode_build_script_compiles_under_the_build_lock`.
3. **"Scion itself is what your app's `scion.lock` says, or no build for a store takes it"** (`framework_lock.rs:75`, `lockfile.rs:136`). Archive in Xcode: `README.md:161` offers Product → Archive, and `build-native.sh` never compares the framework (*read*). Framework named by path in `[patch]`: no `scion.lock` is written, and nothing is said (*proved* with `scion lock` and `scion dev`; a store build asks the same function, `ship.rs:1272`). "a SHA-256 over its files": files that Git ignores are left out; an ignored `build.rs` in the checkout ran, and the lock still matched (*proved*). *Correction:* compare in `build-native.sh` for Release, read `[patch]` paths too, and say "over the files that Git does not ignore".
    - State: *closed.* A path in `[patch]` counts, also in `.cargo/config.toml`. An archive in Xcode is refused like a build for a store, on the same condition. The page says that files which Git ignores are left out. Tests: `an_app_names_its_framework_and_hears_of_another`, `the_xcode_build_script_compiles_under_the_build_lock`.
4. **"Another compiler, linker or `rustc-wrapper` in `.cargo/config.toml` is named"** (`repository.rs:91`). *Proved:* `rustflags = ["-Clinker=tools/ld"]` started that program, and nothing was named; `[env] CC_aarch64_apple_ios` is not named either. *Correction:* name every `rustflags` and every `[env]` entry.
    - State: *closed.* `rustflags`, runners and every variable in `[env]` are named; a variable without its value, which can be a secret. Test: `a_program_that_compiles_the_app_is_named`.
5. **"`BUNDLETOOL_JAR` ... a build for a store refuses it"** (`ship.rs:2873`, `release.rs:1256-1258`). *Read:* an app that Gradle packages, or a cached shell, never reaches the refusal. *Correction:* call `allowed(...)` there as well.
    - State: *closed.* The checks before every ship ask, whoever makes the bundle. Test: `a_release_key_gets_the_store_checks_without_a_stage`.
6. **"a source that includes a file from outside its iOS adapter: refused"** (`release.rs:747` is the only caller for Xcode). *Read:* not when Xcode's window builds, Archive included. *Correction to the sentence.*
    - State: *closed in words.* The page says that Xcode's window does not look.
7. **Crates: "the SHA-256 of each in `Cargo.lock`".** A crate from Git has a commit there and no SHA-256. *Proved.* *Correction to the sentence.*
    - State: *closed in words.*
8. **Rust is compared "in every `scion ship`"** (`release.rs:480-493`). `--stage dev` returns before it (*proved*, dry run). `ship --upload` without a stage uploads first (`ship.rs:2460`) and compares Rust afterwards (`ship.rs:2200`) (*read*). *Correction:* call `made_with` before the preflight, and write "except `--stage dev`".
    - State: *closed.* The comparison comes before the checks and the upload; the page names `--stage dev`. Test: `another_rust_than_the_release_stops_a_ship_before_it_begins`.
9. **"One version of each is used, whatever else is installed", for the NDK.** `scripts/package-android-apk.sh:26` takes the newest NDK and compares nothing; it makes test packages only (*read*).
    - State: *closed in words.* The page names the script.

## What the honest developer runs into
- **Second Mac, first day.** `scion new` writes an absolute path to the framework (`scaffold.rs`, `local_checkout`). Elsewhere `scion lock` and `scion dev` print several lines of Cargo's error and not the way out; `scion check --static-only` says PASS. *Proved.*
    - State: *closed.* One line with the path and the file, from every command that builds. Tests: `a_framework_that_is_not_there_is_said_in_a_line`, `every_command_looks_at_the_repository_first`.
- **Scion copied into the app's own repository.** `scion.lock` can never match: committing it makes a new commit, and that commit is what it names. Every store build would be refused, and the advice, `scion lock`, does not help. *Proved* with `scion dev`. This is the rule people would switch off. Compare only the digest of the files, and keep the commit for display.
    - State: *closed.* The files decide, and the commit is for people. Test: `an_app_names_its_framework_and_hears_of_another`.
- **Another NDK.** `scion doctor` accepts any (`doctor.rs:495`), and the build then refuses it. *Read.*
    - State: *closed.* Test: `the_doctor_asks_for_the_ndk_that_a_build_takes`.
- Good, one line with the way out: a Maven library without a lock, a toolchain path, a crate added by hand; `scion lock` showed its publisher and date.

## The third text
1 no (2 above). 2 mostly (not through a link; linkers in `rustflags`). 3 no for Xcode's Archive and `[patch]`, and it breaks for a copied Scion. 4 yes as narrowed, except 8 and 9 above. 5 no (1 above). 6 yes. 7 yes. 8 yes, as a paragraph. 9 yes. 10 no, by case and by submodule. 11 partly checked. 12 no for Gradle bundles and cached shells. 13 yes. Left open of the earlier texts: adapter files from outside are closed for Scion's own builds, not for Xcode's Run button, which the page does not say; `--no-open` closed.

## Tried and could not break
A `Cargo.lock` without its checksum lines. A `target-dir` or `build-dir` with a plain name. Build tools 37 and platform 36 match the list. 549 Gradle files, 639 files in Gradle. Website packages have a SHA-512. *Read only:* the Maven lock's trust rules, comments and second checksums; dynamic versions; Swift pins; pinned archives; the Tart digest; CI actions by commit.

## Not looked at
A real Gradle, Swift package, Tart or signed store build, and any phone. The NDK's digest. Linux and Windows. `ota publish`, where the key is checked.

## The page read once more against the code, 1 January 2027

By the author of both, sentence by sentence, after the corrections above. The code did not change. These sentences did, because they said more
than it does:

| The page said | The code |
|---|---|
| The patch that `scion ota publish` compares with is held to your Ed25519 key | it reads the version in the channel's manifest and no signature (`ota.rs`, `require_upgrade`). Whoever writes to the channel can stop a publication, and cannot change one. The row is in the second table now |
| Rust is compared in every `scion ship` | `rustc` is asked. A `cargo` that rustup did not install, such as a fork in its place, is not compared, and the report does not say so |
| Crates that a feature brings are compared before a build | in `dev`, `deploy`, `web` and `bench`, and not in the tests that `scion knowledge` runs with `--features` |
| A SHA-256 over the files of Scion | over `crates/`, `plugins/`, `templates/`, `Cargo.toml`, `Cargo.lock` and `scion.lock` of its checkout |
| Every command looks at the repository before it starts a Cargo | once, when the command starts. `scion dev` and `scion mcp` run for hours |
| Another compiler, linker or flag is named | by the commands that build, and other keys that can start a program, such as a credential provider, by none |
| `scion plugin lock` shows commits and dates | commits for Swift packages, dates for Maven libraries |
| `scion lock` shows who published a crate | for up to 25 new ones, and when crates.io answers |
| Every file of an SDK package is compared | but `package.xml`, which `sdkmanager` writes |
| The second table has what you install yourself | without Tart, and without Node for the website |
| The crates are held by the app's `Cargo.lock` | what `scion dev` and `scion verify` add is held by Scion's |

Two of these could be better in the code, and nothing that ships depends on it: the report could name a `cargo` from elsewhere, and
`scion ota publish` could refuse a manifest that your key did not sign.
