#!/usr/bin/env python3
"""Shows that every OTA security control has a test: switches each off in the source and runs the tests.

Each control names the test that has to notice, by an assertion of its own. A crash, a timeout, a
source that does not compile or only other tests failing does not count: the control is reported and the
exit code is 1. Run it after a change to crates/scion-ota. The sources are edited in place and restored,
so nothing else may build meanwhile.

    ota-controls.py [--log FILE] [text in the name of a control ...]
"""

import argparse
import os
import pathlib
import re
import signal
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
OTA = "crates/scion-ota/src/"
TESTS = ["--lib", "--test", "attack_tests", "--test", "pentest_tests", "--test", "ota_tests",
         "--test", "ed25519_vectors", "--test", "net_tests"]
SKIP = ["--skip", "real_compiled_wasm32"]
TIMEOUT_SECS = 900
POWER_CUT = "power_cut_tests::a_power_cut_at_any_point_leaves_the_old_patch_or_the_new_one"

# Name, the test that notices, file, what the source says, and what it says with the control off.
CONTROLS = [
    # Who signed it.
    ("signature not checked", "a_patch_signed_by_an_unknown_key_is_refused",
     "crypto.rs", "    verify_detached(public_key, &manifest.signing_message(), &signature)?;", "    let _ = (public_key, signature);"),
    ("weak keys and signatures accepted", "rejects_a_small_order_key",
     "crypto.rs", ".verify_strict(message, &sig)", ".verify_strict(message, &sig).or_else(|_| ed25519_dalek::Verifier::verify(&verifying, message, &sig))"),
    ("no domain in the signed message", "a_signature_over_the_message_without_its_domain_is_refused",
     "crypto.rs", "SIGNING_DOMAIN.to_vec()", "{ let _ = SIGNING_DOMAIN; Vec::new() }"),
    ("strings signed without their length", "text_cannot_move_from_one_signed_field_to_the_next",
     "crypto.rs", "            message.extend((text.len() as u64).to_le_bytes());\n", ""),
    ("channel not signed", "altering_any_field_is_detected",
     "crypto.rs", "            &self.channel,\n            &self.version,", "            &self.version,"),
    ("size not signed", "altering_any_field_is_detected",
     "crypto.rs", "            self.size,\n            self.issued_at,", "            self.issued_at,"),
    ("unsigned fields accepted", "a_field_that_is_not_signed_cannot_be_added",
     "crypto.rs", "#[serde(deny_unknown_fields)]\npub struct PatchManifest", "pub struct PatchManifest"),
    ("any manifest format parsed", "a_format_1_patch_is_refused",
     "crypto.rs", "        if format != MANIFEST_FORMAT {\n            return Err(OtaError::UnsupportedFormat(format));\n        }\n", "        let _ = format;\n"),
    ("unknown key falls back to the first", "a_patch_signed_by_an_unknown_key_is_refused",
     "crypto.rs", "            .find(|key| key_id(key) == id)\n", "            .find(|key| key_id(key) == id)\n            .or(self.keys.first())\n"),
    ("revocation ignored", "a_revoked_key_loses_its_patches_and_cannot_block_the_next_key",
     "crypto.rs", "        if self.is_revoked(id) {\n            return Err(OtaError::RevokedKey(id.to_string()));\n        }\n", ""),
    # What it is for.
    ("incomplete app identity accepted", "an_app_that_does_not_say_what_it_is_accepts_nothing",
     "crypto.rs", "    app.require_complete()?;\n", "    let _ = app.require_complete();\n"),
    ("app id not compared", "a_patch_for_another_app_is_refused",
     "crypto.rs", "manifest.app_id != app.app_id", "false"),
    ("channel not compared", "a_patch_for_another_channel_is_refused",
     "crypto.rs", "manifest.channel != app.channel", "false"),
    ("ABI version not compared", "a_patch_for_another_abi_is_refused",
     "crypto.rs", "manifest.abi_version != ABI_VERSION", "false"),
    ("ABI fingerprint not compared", "a_patch_for_another_abi_is_refused",
     "crypto.rs", "manifest.native_abi_fingerprint != expected_native_abi_fingerprint", "false"),
    ("minimum native version not compared", "a_patch_for_a_newer_native_app_is_refused",
     "crypto.rs", "        || compare_versions(&app.native_version, &manifest.min_native_version).is_lt()\n", ""),
    # When.
    ("validity length not checked", "a_patch_from_the_future_or_valid_for_too_long_is_refused",
     "crypto.rs", "validity == 0 || validity > MAX_VALIDITY_SECS", "validity == 0"),
    ("issue time not checked", "a_patch_from_the_future_or_valid_for_too_long_is_refused",
     "crypto.rs", "manifest.issued_at > now.saturating_add(CLOCK_TOLERANCE_SECS)", "{ let _ = CLOCK_TOLERANCE_SECS; false }"),
    ("expiry not checked", "an_expired_patch_is_refused_and_an_installed_one_stops",
     "crypto.rs", "now >= manifest.expires_at", "false"),
    ("latest time not used", "moving_the_clock_back_does_not_revive_an_expired_patch",
     "manager.rs", "            state.latest_time,\n            manifest,", "            now,\n            manifest,"),
    ("time kept after a native upgrade", "a_new_native_app_recovers_from_a_clock_that_was_far_ahead",
     "manager.rs", "now > state.latest_time || is_upgrade == Some(true)", "now > state.latest_time"),
    # The payload.
    ("size not compared", "a_payload_that_is_not_the_signed_one_is_refused",
     "crypto.rs", "size != manifest.size", "false"),
    ("hash not compared", "a_payload_that_is_not_the_signed_one_is_refused",
     "crypto.rs", "actual != manifest.sha256", "false"),
    ("files read past the limit", "install::tests::a_large_file_is_not_read_past_the_limit",
     "install.rs", "reader.take(limit + 1)", "reader.take(u64::MAX)"),
    ("large files accepted", "oversized_files_are_refused",
     "install.rs", "(bytes.len() as u64 <= limit).then_some(bytes)", "Some(bytes)"),
    # Older and replayed versions.
    ("native version is no floor", "a_patch_no_newer_than_the_native_app_is_refused",
     "manager.rs", "!is_newer(&manifest.version, native)", "false"),
    ("another major version accepted", "a_patch_for_another_major_version_is_refused",
     "manager.rs", "!is_same_major(&manifest.version, native)", "false"),
    ("seen versions not compared", "an_older_version_is_refused_after_a_restart",
     "manager.rs", "!self.keys.is_revoked(key) && !is_same && !is_newer(&manifest.version, &seen.version)", "{ let _ = (is_same, key); false }"),
    ("same version accepted with any bytes", "the_same_version_with_other_bytes_is_refused",
     "manager.rs", "                && manifest.sha256 == seen.sha256;", ";"),
    ("versions of a revoked key still count", "a_revoked_key_loses_its_patches_and_cannot_block_the_next_key",
     "manager.rs", "!self.keys.is_revoked(key) && !is_same", "{ let _ = key; !is_same }"),
    ("one floor for all channels", "a_staging_patch_does_not_block_production",
     "manager.rs", "in state.highest.get(&manifest.channel).into_iter().flatten()", "in state.highest.values().flatten()"),
    ("version not recorded before it runs", "anti_downgrade_rejects_patches_at_or_below_the_floor_even_when_validly_signed",
     "manager.rs", "        self.check(manifest, wasm_bytes)?\n            .record(&self.cache_dir, manifest)?;", "        self.check(manifest, wasm_bytes)?;"),
    # What is remembered.
    ("damaged state read as a fresh install", "a_torn_state_file_never_lets_an_older_patch_back_in",
     "state.rs", "copies.into_iter().collect::<Result<Vec<_>, _>>().map(|_| Self::default())", "Ok(Self::default())"),
    ("state digest not checked", "a_damaged_state_file_is_replaced_from_its_copy",
     "state.rs", "            .filter(|(json, digest)| sha256_hex(json.as_bytes()) == *digest)\n", ""),
    ("one copy of the state", "a_damaged_state_file_is_replaced_from_its_copy",
     "state.rs", "[Self::path(dir), dir.join(\"ota_state_copy.lock\")]", "[Self::path(dir), Self::path(dir)]"),
    ("older copy of the state wins", "an_older_state_copy_does_not_lower_the_floor",
     "state.rs", ".max_by_key(|state| state.revision)", ".min_by_key(|state| state.revision)"),
    # Failed starts.
    ("quarantine ignored", "a_patch_that_fails_to_start_rolls_back_to_the_built_in_ui",
     "manager.rs", "state.bad.contains(&manifest.sha256)", "false"),
    ("unfinished start not noted", "power_cut_tests::a_start_cut_short_once_is_tried_again_and_twice_is_not",
     "manager.rs", "        self.write_pending_lock(&manifest.sha256)?;\n", "        let _ = Self::write_pending_lock;\n"),
    ("unfinished starts never counted", "power_cut_tests::a_start_cut_short_once_is_tried_again_and_twice_is_not",
     "manager.rs", "before + 1", "{ let _ = before; 1 }"),
    ("quarantined after one unfinished start", "power_cut_tests::a_start_cut_short_once_is_tried_again_and_twice_is_not",
     "manager.rs", "starts < MAX_UNFINISHED_STARTS", "starts < 1"),
    ("patch not checked again at each start", "a_damaged_installed_patch_does_not_run_and_is_replaced_by_a_good_one",
     "manager.rs", "        self.check(manifest, wasm_bytes)?\n            .record", "        State::load(&self.cache_dir)?\n            .record"),
    # Interruptions.
    ("no lock", "power_cut_tests::another_process_cannot_install_at_the_same_time",
     "manager.rs", "                file.try_lock()?;\n", ""),
    ("files not synced", POWER_CUT,
     "disk.rs", "            note(|| Op::Write(path.into(), data.into()));\n            file.sync_all()\n        })\n        .map_err(|e| OtaError::Io(format!(\"failed writing {}: {e}\", path.display())))?;\n    note(|| Op::SyncFile(path.into()));", "            note(|| Op::Write(path.into(), data.into()));\n            Ok(())\n        })\n        .map_err(|e| OtaError::Io(format!(\"failed writing {}: {e}\", path.display())))?;"),
    ("directory not synced after a rename", POWER_CUT,
     "disk.rs", "    rename(&tmp, dest)?;\n    dest.parent().map_or(Ok(()), sync_dir)", "    rename(&tmp, dest)"),
    ("directory not synced after a removal", POWER_CUT,
     "disk.rs", "    note(|| Op::Remove(path.into()));\n    path.parent().map_or(Ok(()), sync_dir)", "    note(|| Op::Remove(path.into()));\n    Ok(())"),
    ("staging directory not synced", POWER_CUT,
     "install.rs", "        sync_dir(&staging)?;\n", ""),
    ("patches directory not synced", POWER_CUT,
     "install.rs", "        sync_dir(&self.patches_path())?;\n", ""),
    ("cache directory not synced", POWER_CUT,
     "install.rs", "        sync_dir(&self.cache_dir)?;\n", ""),
    ("state replaced in place", POWER_CUT,
     "disk.rs", "    write_synced(&tmp, data)?;\n    rename(&tmp, dest)?;", "    let _ = tmp;\n    write_synced(dest, data)?;"),
    ("pointer switched before the patch is in place", POWER_CUT,
     "install.rs", "        let staging = self.staging_path();\n", "        write_atomic(&self.current_path(), format!(\"{}\\n\", sha256_hex(&new.raw_manifest)).as_bytes())?;\n        let staging = self.staging_path();\n"),
    ("interrupted record not completed", "an_installed_patch_counts_even_if_its_record_was_cut_short",
     "install.rs", "            state.record(&self.cache_dir, &current.manifest)?;\n", "            let _ = state;\n"),
    # The bridge to the native app.
    ("a bridge tag left out of the fingerprint", "the_abi_fingerprint_covers_every_tag_of_the_network_bridge",
     "../../scion-wasm-abi/src/fingerprint.rs", ",WsOpenWithHeaders=6;", ";"),
]


def run():
    """The exit code of the tests (None: out of time) and what they printed."""
    process = subprocess.Popen(["cargo", "test", "-q", "-p", "scion-ota", "--no-fail-fast", *TESTS, "--", *SKIP],
                               cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
                               start_new_session=True)
    try:
        output, _ = process.communicate(timeout=TIMEOUT_SECS)
        return process.returncode, output
    except subprocess.TimeoutExpired:
        os.killpg(process.pid, signal.SIGKILL)
        return None, process.communicate()[0]


def in_a_test(file, line):
    """Whether this line is test code, where a panic is a failed expectation."""
    path = ROOT / file
    if "/tests/" in file or file.endswith("_tests.rs"):
        return True
    before = path.read_text().splitlines()[:int(line)] if path.is_file() else []
    return "#[cfg(test)]" in before


def failures(output):
    """Test name to (where it panicked, the message)."""
    found = {}
    for name, body in re.findall(r"^---- (\S+) stdout ----\n(.*?)(?=^---- |^failures:$|\Z)", output, re.M | re.S):
        panic = re.search(r"panicked at (\S+?):(\d+):\d+:\n(.*?)(?=^note: |\n\n|\Z)", body, re.M | re.S)
        found[name] = (panic[1], panic[2], panic[3].strip()) if panic else None
    return found


def verdict(expected, code, output):
    """Why the control was not noticed as intended (or None), and what to log."""
    if code is None:
        return "ran out of time", output[-2000:]
    killed = re.search(r"process didn't exit successfully: .*/(\w+)-\w+ .*\((signal: .*)\)", output)
    if killed:
        return f"{killed[1]} was stopped by {killed[2]}", output[-2000:]
    if "could not compile" in output:
        return "does not compile", output[-2000:]
    failed = failures(output)
    if expected not in failed:
        return f"{expected} did not fail", "\n".join(f"    {name}" for name in failed) or "    NO TEST FAILED"
    file, line, message = failed[expected] or ("", 0, "")
    if not in_a_test(file, line) or re.match(r"called `\w+::unwrap\w*\(\)`", message):
        return f"{expected} failed outside of its assertions", output[-2000:]
    others = len(failed) - 1
    lines = "\n".join(f"        {text}"[:300] for text in message.splitlines()[:6])
    return None, f"    noticed by {expected}\n      at {file}:{line}\n{lines}\n    and by {others} other tests"


def clean():
    """Drops what was compiled for one control. Cargo keeps every version of the sources it compiled."""
    scion = ROOT / "target/debug/scion"
    if scion.exists():
        subprocess.run([scion, "storage", "clean", "--build"], cwd=ROOT, stdout=subprocess.DEVNULL, check=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--log", type=argparse.FileType("w"), default=sys.stdout)
    parser.add_argument("only", nargs="*")
    args = parser.parse_args()

    def say(text):
        print(text, file=args.log, flush=True)

    code, output = run()
    if code != 0:
        say(output)
        return "the tests fail with every control on"
    missed = []
    controls = [c for c in CONTROLS if not args.only or any(text in c[0] for text in args.only)]
    for name, expected, file, before, after in controls:
        path = ROOT / OTA / file
        source = path.read_text()
        if source.count(before) != 1:
            missed.append(f"{name}: {file} changed, so this control has to be described again")
            continue
        try:
            path.write_text(source.replace(before, after))
            code, output = run()
            problem, detail = verdict(expected, code, output)
        finally:
            path.write_text(source)
        clean()
        say(f"\n{name}  [{path.resolve().relative_to(ROOT)}]\n- {before.strip()}\n+ {after.strip()}\n{detail}")
        if problem:
            say(f"    NOT NOTICED AS INTENDED: {problem}")
            missed.append(f"{name}: {problem}")
    say(f"\n{len(controls)} controls, {len(controls) - len(missed)} noticed by the intended assertion")
    return "\n".join(missed) or None


if __name__ == "__main__":
    sys.exit(main())
