# Independent reading of the native plugins, 30 December 2026, at `252e5864`

The reviewer's text, unchanged, with the state of each finding below it as of the commits that follow it. The states: *closed* names its
test, *not a fault* has the reason, *blocked* and *open* say what is missing.

**Verdict:** the iOS package lock, the Rust side of the bridge and the text escaping are good. The Gradle side of the supply chain is not closed. Several paths leave something out of the app without a word.
*Proved* means it was run; *read* means only the code was read.

## Critical
1. **Gradle's checksum check can be off, and Scion does not notice.** *Proved.* `gradle.rs:70`, `:163`. (a) `org.gradle.dependency.verification=off` in the developer's `~/.gradle/gradle.properties`: a library with a wrong checksum resolves and the build succeeds. (b) A `<trust group="…"/>` rule in the committed lock has the same effect. `read_lock` only searches for two strings; it accepts a trust-everything rule, and a file where both strings are in a comment and the real value is `false`. Nobody notices unless a reviewer reads the XML. Fix: pass `--dependency-verification strict` (checked: it beats the property); parse the XML; refuse `trusted-artifacts` and any `verify-metadata` that is not true.
    - State: *closed.* `--dependency-verification strict` is on every call. The app's file is read as XML, element by element, and never handed to Gradle: Gradle gets one that is written from two lists of checksums. Tests: `whatever_is_no_checksum_is_refused_by_name` (18 planted faults, the trust rule and the comment among them), `a_build_takes_what_is_locked_or_does_not_begin`, and with Gradle itself `gradle_loads_no_tool_that_scion_does_not_list` (the property off and one changed checksum: Gradle alone goes on, Scion's call stops).
2. **Some Gradle builds are held to nothing.** Proved that the project gets no lock; the rest is read. `gradle.rs:117`, `release.rs:650`. An app whose only vendor code is a pinned `.aar`, or any app under `scion ship --stage` on a machine with `gradle` on the PATH: `needs_lock()` is false, an existing lock is even removed from the project, and the Android Gradle plugin with all it pulls in runs on the developer's machine and packages the store app without a checksum. The Gradle distribution has no `distributionSha256Sum`. It contradicts the guide (line 77): "An app without such a plugin never comes to Gradle". Fix: Gradle only when `needs_gradle()`, the lock whenever Gradle runs, the distribution's checksum.
    - State: *closed.* An app without vendor code never comes to Gradle, for a store as well: the direct path makes its `.aab`. Every project carries Scion's own list (`crates/scion-cli/bundled/android-gradle/toolchain.sha256`), and Gradle's 639 files are compared with the release before it starts. Tests: `a_project_carries_every_checksum_and_an_app_without_vendor_code_gets_no_project`, `a_gradle_that_somebody_changed_is_not_started`.

## Major
3. **A permission added to a plugin's own manifest never reaches the app.** *Proved.* `plugin.rs:754`. `scion plugin new lens --methods "lens permission NSCameraUsageDescription …"` copies the keys into `scion.toml`; `NSMicrophoneUsageDescription` and `RECORD_AUDIO` added to `scion-plugin.toml` afterwards, as the guide says, do not reach the app, because the table in `scion.toml` replaces the plugin's whole table. `scion check` passes. iOS ends the app at the first use of the microphone. `plugin add --force` has the same gap when the catalogue gains a key. Fix: merge key by key, or name every key that `scion.toml` leaves out.
    - State: *closed.* The table still stands in the place of the plugin's, because that is how an app drops a permission; every build now names each key that is left out, and `without = [..]` says that it is meant. Test: `a_key_the_plugin_gained_is_named_until_the_app_says_it_does_without`.
4. **The iOS adapter cache returns stale code.** *Proved.* `xcode/adapters.rs:286`. `Pay.m` includes `rate.inc`; change `rate.inc`; the old archive is linked. The same for `.def`, `.inl`, `.hh`, and includes from outside the folder. A direct `ship` uses the same cache. Fix: hash the whole of `native/ios/`, as Android does, and refuse includes from outside it.
    - State: *closed.* Every file of `native/ios/` is in the key, and an include from outside is refused. Test: `an_included_file_is_a_part_of_the_adapter`.
5. **A changed lock does not rebuild the store app of a workspace member.** Proved for the fingerprint. `fingerprint.rs:219`. The app is a member and the locks are at the workspace root: change `Package.resolved` or `verification-metadata.xml`, then `ship --stage`: same fingerprint, so the cached shell with the old library ships. Fix: both files among the inputs, by name.
    - State: *closed.* Test: `a_changed_lock_of_native_packages_is_another_fingerprint`.
6. **Store builds do not say that an adapter cannot be found.** Read; the empty notes are proved. `gradle.rs:227` is the only check after Gradle and covers only the `.apk` shell; `xcode/adapters.rs` checks only direct builds. A wrong package or `@objc` name, then an `.aab` through Gradle or an archive through Xcode: every method is *blocked* on users' phones, and the build said nothing. Fix: check the finished package on every path; an error for a store build.
    - State: *closed.* The audit of every finished `.ipa`, `.apk` and `.aab` looks for each plugin's class, and a missing one is an error. Tests: `a_finished_app_without_its_adapter_is_found`, `a_java_adapter_is_the_second_dex_of_the_apk`.
7. **On Android a cancelled call still does its work.** *Proved on the JVM.* `ScionPlugins.java:110`. A call waits for its thread and the screen closes; Rust hears `inconclusive (stopped)`, and then the method runs anyway. With `delete_contact` or `create_event` that changes the user's data. iOS prevents it. The evidence file says Android "had this corrected before", but only `onStop` was. Fix: return at the top of `work` if the call is no longer open; both phones then end as `not_executed`.
    - State: *closed.* A call that was stopped before it began does nothing and ends as `not_executed`, on both. Tests: `a_plugin_written_in_java_answers_every_way_there_is` (on the JVM), `the_bridge_stops_what_nobody_waits_for` (Catalyst).
8. **On iOS an unreadable event leaves the stream running for ever.** *Proved with the real bridge.* `ios_bridge.swift.tmpl:74`, `:111`. A stream sends `NaN`; Rust gets `inconclusive` and closes; the adapter is never told to stop, so a sensor or location stream runs until the app ends. Fix: on an unreadable event run `onStop` and close the call.
    - State: *closed.* The stream ends as `inconclusive` and is told to stop. Test: `the_bridge_stops_what_nobody_waits_for`.
9. **The Maven lock fits only the system that wrote it.** Read; this Mac's Gradle cache holds only `aapt2-…-osx.jar`. `gradle.rs:186`. Lock on a Mac, build on Linux CI: verification fails, and the advice, `scion plugin lock`, starts from an empty file on Linux and so breaks the Mac. Fix: keep existing entries and add the `aapt2` checksums for all three systems.
    - State: *closed.* `aapt2` for macOS, Linux and Windows is in Scion's list, and the app's file has only what its libraries bring, which is the same everywhere. Test: `the_app_cannot_change_what_scion_says_of_its_tools`. A build on Linux or Windows: *not executed*.
10. **The pinned Gradle version is not the one that runs.** Proved that `gradle wrapper` overwrites the version Scion wrote with its own. `gradle.rs:65`. Fix: `wrapper --gradle-version 9.4.1 --gradle-distribution-sha256-sum …`, run in an empty project.
    - State: *closed.* The installed Gradle only fetches 9.4.1, by its SHA-256 and in an empty project; that one is compared file by file and runs. Tests: `the_installed_gradle_only_fetches_the_pinned_one`, `a_gradle_that_somebody_changed_is_not_started`.
11. **`verified` says more than the evidence.** Read; the search output is proved. `catalog.rs:726`, guide line 91. `device-power`, `apple-mapkit` and `vision-ocr` read "verified against the real thing"; the evidence file says "no phone has run any of this". `scion plugin search` prints `verified` in the table and "None is verified on every phone it is for" below it, and a test pins that sentence. Fix: say Simulator, emulator or Catalyst in the standing, and compute the footer.
    - State: *closed.* The catalogue names the places (`ran_on`), the standing says them, `verified` takes a phone or the real service and no entry has it, and the line under the table is counted from it. Tests: `every_entry_has_a_standing`, `a_caveat_the_entry_contradicts_is_refused`, `search_filters_by_query_category_and_tier`.

## Minor
12. Left out without a word. *Proved.* If `native = [...]` is missing the adapter is skipped with no note (`xcode/adapters.rs:51`, `android_adapters.rs:61`), and only `scion check` objects. Unknown manifest keys such as `permission =` are ignored (`plugin.rs:345`, `:365`). `.s` and `.metal` files are skipped too. Name each one.
    - State: *closed.* Each is an error with the file or the key. Tests: `what_no_build_would_take_is_refused_by_name`, `a_plugin_that_brings_nothing_is_named`, `a_manifest_says_what_it_does_not_know`.
13. Objective-C++ cannot ship. *Proved.* The build compiles `.mm`, but SCION005 refuses it (`check.rs:888`) and advises the folder it is already in. Allow `mm`.
    - State: *closed.* Test: `a_plugin_keeps_its_native_half_in_its_own_two_directories`.
14. A Java `onStop` that throws leaves the call open. *Proved.* `Stopper::stop` then waits for the deadline, or for ever (`ScionPlugin.java:111`). Use `try`/`finally`.
    - State: *closed.* Test: `a_plugin_written_in_java_answers_every_way_there_is`.
15. An exception in an Android plugin's view is not caught. Read. It leaves `applyFrame` halfway (`ScionPlugins.java:147`); calls and hooks are guarded. Catch it, log it, show an empty view.
    - State: *closed.* The same test. On a device: *not executed*.
16. `image-editor` can pass with an empty or broken file. Read. `ImageEditorPlugin.swift.tmpl:76` (`data ?? Data()`), and the ignored result of `compress` at `ImageEditorPlugin.java.tmpl:113`. End as `fail`.
    - State: *closed* in the code of both adapters, which is compiled; no test makes an encoder fail.
17. `scion plugin lock` stops at the iOS half without Xcode. Read. On Linux the Maven half is then never locked (`plugin.rs:1452`). Do both, then report.
    - State: *closed.* Both halves are tried, then both are reported. Test: `one_half_that_cannot_be_locked_does_not_keep_the_other_from_it`.
18. Permissions that a Maven library merges into the manifest are not shown. Read. List the difference from Scion's own manifest.
    - State: *closed.* The build names what the libraries added. Test: `what_a_library_adds_to_the_manifest_is_named`.
19. The help says no build compiles Kotlin (`plugin.rs:1020`). Read. (Corrected meanwhile in `a83b0445`.)
    - State: *closed* in `a83b0445`.

## Tests
- `SCION_REQUIRE_XCODE` was set nowhere (set by the gate since `28a73631`); no gate step ran the ignored tests that carry the evidence (steps since `28a73631`).
- `a_build_takes_what_the_verification_file_has_or_does_not_begin` tests a text search, not verification.
- The JVM test for an early cancel uses only a stream with `onStop`, so it misses 7.

State: the second test reads the file as XML now, and `gradle_loads_no_tool_that_scion_does_not_list` has Gradle itself refuse. The third
has a plain call.

## What runs on the developer's machine
Add: nothing foreign for catalogue entries. Lock: Xcode's package resolution, and three full Gradle builds. Build: the plugin's own `build.rs`, and Gradle with its plugins. A release build probably also runs lint checks shipped inside an `.aar`; not tested.

State: lint is switched off in every project. `scion plugin lock` takes six Gradle builds: three under Scion's list, so that its tools are
checked before anything is written, and three that write what the app's libraries bring. That a library is the right one the first time is
for whoever reads the change of the lock.

## Tried and could not break (all read)
Code through Maven coordinates, package lines, framework names, Kotlin strings, the Xcode project or shell quoting. Paths out of the plugin cache through names, versions or URLs. A pinned `.aar` or `.xcframework` that changed: hashed at every use. Swift packages: exact versions, commits pinned, `ship` passes the only-resolved flag; Xcode's prompts for package plugins are not switched off. One app's archive used for another: paths and contents are in the key (both adapter caches trust a file because it is there, with no digest). Java annotation processors: off in the direct build. Rust's bridge: one end per call, late answers dropped, overflow reported, no lock held during callbacks; the `unsafe` comments in `embed/plugins.rs` hold for generated adapters. Info.plist keys of the twelve written plugins: complete.

## Not looked at
`plugins/`, the HTTP clients (tier A), `--cloud`, app extensions beyond how they load, signing. Any run on a phone, Simulator or emulator, any full app build, archive or real Maven download. The Java halves of `passkeys` and `rating-prompt` against their libraries; the evidence says they were never compiled.
