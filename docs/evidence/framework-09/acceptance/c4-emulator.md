# Candidate C4 on the emulator

30 December 2026, on `2cdbf8f`, by the coordinator, who assembled the candidate. The packages were built from that commit with a
clean tree, each has the Android runner that `scion.lock` pins (`classes.dex` `0c44de8a…`), and their SHA-256 on the device is the
one they had when they were built. One virtual device: Android 16 (API 36), arm64, 440 dpi. **Nothing here says anything about a
phone, an older Android, or iOS.** The logs, packages and records are kept outside the repository.

**Result: every part *passed*, and no part left a line in the crash buffer.**

| Part | What was done | State |
| --- | --- | --- |
| A task's database (finding 4 of the first review) | The app wrote a row. Its process was killed, the system ran the background task in a new one, and the task read the app's row and added its own. The app, in a third process, saw both. There is one database file | passed |
| No app has a picker (finding 6) | The system's document picker was disabled. The app got `not executed` with Android's reason, and not an empty selection | passed |
| A cancel | Both pickers left with *back*: an empty selection | passed |
| A document is copied | A text file chosen in the system's picker is in the app's cache, with its 20 bytes | passed |
| A document cannot be copied (finding 6 of the second review) | The same file, with a file where the folder has to be. The app got a failure with the reason. Before the fix this came as a success without a file | passed |
| Native plugin `device-power` | Battery, charging, low power and heat as the system reports them, before and after each was changed; the stream told every change, and stopped when asked. Without the method: *unsupported*. Without the adapter: *blocked* | passed |
| Backup and restore | After a backup, an uninstall and a new install the secure file is not there, and the app says *left behind*. The same package without the two manifest attributes brings the file back: it is the rules that keep it out | passed |
| Motion | The acceptance app, release build, ten runs of 18 scenarios | passed |
| Every screen of both reference apps | `scion verify` on this Mac, headless and with stand-in text metrics, not on the emulator: Finance 33 of 33 screens in 792 scenarios, Travel 40 of 40 in 960 | passed |

## Motion

Ten runs in a row, 18 of 18 scenarios in each, 1,170 checks and none failed. After the motion work one check had failed in
one of six runs. It compared a view with the place where it should have been, and took the time from a clock of its own
beside the engine's: a frame that came late counted twice, 50 ms where the engine had been moved by 33. It uses the time
the engine was moved by now, and a host test with the two clocks a frame apart fails with the old way. If the fault were
still there at that rate, ten clean runs would be a chance of one in six; what settles it is the cause, and the runs agree.

Reduced motion is among the scenarios: entrances and exits fade in their place, and nothing travels.

The frame times of this device say nothing about a phone. In the first run half of all frames of most scenarios came within
33 ms, with whole frames missing in between: an emulator on a computer with 8 GB of memory. **No claim about 60 or 120 frames
a second rests on them.**

## What was not done

*Not executed:* a phone of any kind; Android before 16; a restart of the device; TalkBack; low memory; a real push message; a document from a
cloud provider; the reference apps on the device. *Blocked:* everything on iOS, where no device is attached and none may be created.
