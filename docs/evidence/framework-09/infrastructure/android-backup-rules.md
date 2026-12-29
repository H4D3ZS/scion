# Android: what a backup may take

**In every manifest that `scion dev` and `scion ship` generate, and in the reference app's. Backed up and restored on the emulator:
[native-ui/android.md](../native-ui/android.md) §8.**

## Decision

Keep backup on. Leave out the two files that mean something else on another phone.

| Considered | Why not |
|---|---|
| `allowBackup="false"` | It throws away the user's ledger, and on some makers' phones it does not stop a direct transfer [Google] |
| Encrypt secrets with a key that can move | Such a key has to be stored somewhere that is backed up, next to what it protects. Google points to Block Store instead, which needs Play services |
| Move the secrets to `noBackupFilesDir` | It works without rules, also in an app that embeds Scion. But values that are stored now would have to be moved first, and rules are needed for `scion_permissions` anyway. Worth it if embedding apps turn out not to copy the rules |

A session is **not** something to restore. The new phone signs in and gets a session of its own, which can be revoked
alone.

## The files

`res/xml/scion_backup.xml`, for Android 11 and older:

```xml
<?xml version="1.0" encoding="utf-8"?>
<full-backup-content>
    <exclude domain="sharedpref" path="scion_secure.xml" />
    <exclude domain="sharedpref" path="scion_permissions.xml" />
</full-backup-content>
```

`res/xml/scion_extraction.xml`, for Android 12 and newer:

```xml
<?xml version="1.0" encoding="utf-8"?>
<data-extraction-rules>
    <cloud-backup>
        <exclude domain="sharedpref" path="scion_secure.xml" />
        <exclude domain="sharedpref" path="scion_permissions.xml" />
    </cloud-backup>
    <device-transfer>
        <exclude domain="sharedpref" path="scion_secure.xml" />
        <exclude domain="sharedpref" path="scion_permissions.xml" />
    </device-transfer>
</data-extraction-rules>
```

On `<application>`, in every manifest Scion writes:

```xml
android:allowBackup="true"
android:fullBackupContent="@xml/scion_backup"
android:dataExtractionRules="@xml/scion_extraction"
```

- **No `<include>`.** One is enough for the system to stop taking everything else [Google].
- **Both sections in the second file.** A section that is missing means that this way takes everything [Google].
- Both files are needed at `targetSdkVersion` 36, for the older phones [Google].
- `scion_permissions` says which permissions the user has answered. On a new phone that is not true.
- `files/secure-names/` **has to be taken along**: it is how the app knows what did not come. It has names and no
  values.

Where: the two files are in `templates/android-runner/res/xml/`, `write_android_resources` in `app_icon.rs` writes them, and the manifest is in
`ship.rs`. An app that
embeds Scion has its own manifest: `library-manifest.xml` rightly sets nothing on the application, so the rules are
in the embedding guide (`skills/scion/references/brownfield.md`). Without them `SecureStorage` still gives the right answer.
`scripts/package-android-apk.sh` packages the reference manifest with the same files.

## The runner

`ScionSecureStorage.java` changed: `delete` returns a message and `leftBehind` is new. The Rust half calls both, so
**the two halves and the pinned `classes.dex` have to land together.** With the old one `delete` fails with
`NoSuchMethodError`. The runner was rebuilt and pinned with this change.

## The check

**Passed on the emulator, with and without the rules.** A phone is still *blocked*. The probe stores `probe.key` when its row of SDK buttons is pressed, and shows on its first
screen what it found when it started (`store: read ..`, `store: absent`).

Without the rules: take the two attributes out of the manifest that the script hands to `aapt2`, and not out of the template, which is pinned.

```sh
P=com.scion.android_contract_probe
scripts/package-android-apk.sh android-contract-probe android_contract_probe
A=target/android/android-contract-probe.apk
adb install -r $A                                # open it and tap "store": the store line has "kept-across-restart"
adb shell am force-stop $P                       # open it again: "store: read kept-across-restart"
adb shell bmgr enable true
adb shell bmgr list transports                   # pick the local one, com.android.localtransport/.LocalTransport
adb shell bmgr transport com.android.localtransport/.LocalTransport
adb shell bmgr backupnow $P                      # has to say Success
adb uninstall $P && adb install $A               # restores what was backed up
                                                 # open it: "store: absent". An "ERR" is the defect this repairs
```

With the rules, after `adb uninstall $P`: `scion dev --once --platform android` in `examples/android-contract-probe`, then the same steps with
the `.apk` it builds. That one can be debugged, so the files can be seen after the second install and before the app is opened:
`adb shell run-as $P ls shared_prefs` must not list `scion_secure.xml`, and `adb shell run-as $P ls files` must list what the app saved.

`Vault::recall` has to answer `LeftBehind` in both cases. The store line of the probe shows it.

Source: Google, *Back up user data with Auto Backup*, read 2026-12-29.
