# A plugin's Swift, Java and Kotlin half gets into the app

30 December 2026, on a Mac with Xcode 26.3 (iOS 26.2 SDK), Swift 6.2.4 and Rust 1.98.1. "Catalyst" is UIKit on this Mac and no
iPhone. How to write and build a plugin is in [NATIVE_PLUGINS.md](../../NATIVE_PLUGINS.md).

## What builds an adapter

| Asked | State | Tier |
|---|---|---|
| Swift and Objective-C that call each other: compiled, linked into a program the way Cargo does it, found by name and called | passed | catalyst |
| The same for a phone and for the Simulator: compiled and linked | passed | compiled |
| Nothing is compiled again while nothing changed; four versions are kept | passed | headless |
| A mistake in Swift and in Objective-C stops the build with file and line; a missing class and a framework that is none are named | passed | headless |
| No Xcode: `ship`, `dev`, `deploy`, `build` refuse the app before they build it | passed | headless |
| Xcode builds the project with the adapter, and links a framework that only a crate names | passed | compiled |
| Xcode archives the gallery, unsigned: app, dSYM, icons, privacy manifest | passed | compiled |
| A Swift package (swift-algorithms 1.2.0): locked, built with Xcode, its adapter in the app; without the lock and with another version refused | passed, by hand | compiled |
| A Maven library (androidx.exifinterface 1.4.1) and a Kotlin adapter: locked, packaged by Gradle 9.4.1 with plugin 9.2.1 | passed | compiled |
| A mistake in Java and in Kotlin, a missing lock, and a library whose checksum is not the one in the lock | refused, each by name | compiled |
| The check switched off in Gradle's properties and one changed checksum of its Android plugin: Gradle alone goes on, Scion's call stops | refused, by name | compiled |
| A lock with a trust rule, with the switch in a comment, without a SHA-256, and 15 more of that kind | refused, each by name | headless |
| Gradle's 639 files on this Mac against the index of the released archive: the same names, sizes and CRC-32. The archive's own SHA-256 is Gradle's and was not computed here (137 MB) | passed, by hand | |
| `examples/plugin-tour` packaged over the libraries it locks; what they add to the manifest is named, 5 activities and 3 permissions among it | passed | compiled |
| `scion ship --format apk` of the probe with both of those: 104 s the first time, 12 s the second, without Gradle | passed, by hand | compiled |
| Signing for a store, upload | blocked: an account | |
| `scripts/android-plugins.sh`, parts `refused`, `contacts`, `calendar`, `others`, on an emulator: 44 checks | passed | emulator |
| The same script, part `asked` | not executed: it taps. What it does was done by hand, below | |
| `text-to-speech` on Android | blocked: the image has no speech engine, and the plugin says so | emulator |

An app without a plugin is built by the same Cargo command as before, looks for no Xcode, and never comes to Gradle; tests hold that.

## What an adapter costs

Compiling one file of Swift takes 4 to 5 seconds, once. Gradle fetched **345 MB** the first time (its Android plugin and Kotlin's
compiler are most of it) and keeps about 860 MB on disk.

## The plugins that have a native half

`examples/plugin-probe` has `device-power` alone, `examples/plugin-tour` the other eleven and `secure-storage`, whose native half is in the hosts
([below](#secure-storage-in-an-app-on-this-mac-1-january-2027)). Their crates are what `scion plugin add` writes, held
by a test. What the apps print is checked by three tests that open them on this Mac (`xcode::adapters`, by name with `--ignored`).

| Plugin | On UIKit: Catalyst, and the Simulator (iPhone 17 Pro, iOS 26.3.1) where it says so | Standing |
|---|---|---|
| `device-power` | Both calls and the stream passed on both; under Catalyst the level and the charging state agree with `pmset`, and the Simulator, which has no battery, answers "unknown". The app with one method taken out of the adapter: that one **unsupported**, the others passed. Without the adapter: **blocked** | ran |
| `text-to-speech` | Spoke to the end, with started, two words and finished in the stream; stopped at once, it says it did not finish. 41 English voices on the Mac, 25 on the Simulator. A voice that does not exist: failed | ran-ios |
| `vision-ocr` | Read the three lines of a picture, "Corner Bakery \| Bread 4.50 \| TOTAL 42.00", on both. A file that is not there: failed | ran |
| `pdf-kit` | Two pages counted, the text of the second read, the first drawn, and `vision-ocr` reads "Scion manual" off that drawing. The view shows the document, was sent to the second page, and said so. A page that is not there: failed. On the emulator the same, but for the drawing, which nobody read there; the view shows the second page | ran |
| `image-editor` | Cropped, resized and turned to the sizes asked for, five filters; a part outside the picture failed, a filter that does not exist unsupported. On the emulator the same, and there all eight pictures were looked at: each shows what its call says | ran |
| `apple-mapkit` | The view shows Paris with the marker, and said where it is once it was drawn; 25 museums; a walk of 3,738 m over 102 points | ran |
| `contacts` | Simulator, permission given: created, found with name and number, listed, deleted, and deleted again: failed. In the system's picker a person was chosen, and once it was cancelled: **not executed**. Without the permission: **blocked**. On the emulator the same, but for the picker, which is **unsupported** there | ran-ios |
| `calendar` | Simulator, permission given: created, found with title, time and place, deleted, and deleted again: failed. Without the permission: **blocked**. On the emulator the same | ran |
| `app-tracking` | Simulator: the system's question was shown and declined, and the app was told `Denied`; no identifier. With the permission: not executed | partial |
| `rating-prompt` | Simulator: the system's sheet was shown, and closed without a rating. Opening the App Store: not executed, there is none | partial |
| `passkeys` | Simulator: options without a challenge failed; a sign-in was **blocked** with the system's reason, an app without an identity. With an account: not executed | partial |
| `apple-fm` | Mac: not available, because Apple Intelligence is off, and asking anyway was **blocked**. Simulator: said it was available, and the answer failed with the system's error. An answer of the model: not executed | partial |

`ran` says that every call has run on one of the two, and `scion plugin info` names which. The Simulator is no phone, as the emulator is none; no phone has run any
of this, so nothing here is `verified`. The Java halves of `passkeys` and `rating-prompt` are compiled over Google's libraries, 80 components that are
locked in `examples/plugin-tour/verification-metadata.xml`. On the emulator, which has neither Google Play nor an account, they started and said so:
**failed** (`no_passkey`) and **blocked** (`no_play`).

What `scion plugin new greeter` writes, before anybody touches it, was built into an app and answered.

### What a second look at `contacts` and `calendar` found, 31 December

Read, before a device had run the Java halves. Each of these took something of the user's that nobody had meant:

| Found | Now |
|---|---|
| Android joins a new contact to somebody of the same name who is there already, and gives that person's id for it. Deleting the new one deleted them | the new one stands by itself |
| iOS shows the cards of one person from several accounts as one, and `delete_contact` deleted all of them | only the card of that id goes |
| The id of an event that repeats is that of the series: on Android all of its dates went, on iOS the first, whichever was meant | **unsupported** (`repeats`), on both, also for one date that was changed by itself |
| On Android an event of an account was deleted twice with success, and an id that is none was **inconclusive** | **failed** (`not_found`) |

On the Simulator (iPhone 17 Pro, iOS 26.3), 31 December, permission given: with a person of the same name and number there first, two were found,
the new one was deleted, and the next start found the first again. A weekly event of a subscribed calendar was **unsupported** (`repeats`), an
event of the app's own was deleted, and deleted again: **failed** (`not_found`). *Not executed:* cards of one person from several accounts, a date
that was changed by itself, and any phone.

### The Java halves on an emulator, 1 January 2027

`scion_accept_api36`, Android 16, Google's image without Play. The package is the one of commit `215b12cb`; an earlier one with the same plugins gave the
same results. Two kinds of evidence, and they are not the same:

**By the script**, which reads what the app writes into the log and compares the rows of the phone's own databases. It opened the app through the device
tool:

| Part | What it says | |
|---|---|---|
| `refused` | without the permission every call of `contacts` and `calendar` is **blocked** (`permission`), and the access is `NotAsked` | passed |
| `contacts` | somebody of the same name and number is there first. Both are found, the new one is deleted, and the first is still there | passed |
| `calendar` | without a calendar: **blocked** (`no_calendar`). With an event at the same hour and a weekly one: the new event is found and deleted, the weekly one is **unsupported** (`repeats`), and every row is as before | passed |
| `others` | `pdf-kit` and `image-editor`, each call; `text-to-speech` is **blocked** (`no_engine`) | passed |
| `asked` | it drives the screen | not executed |

The trap for the contact was tried by itself: a second person of that name, written as Android does it without the correction, became one contact
with the first. Whoever deleted the one deleted both. That contact also had another id afterwards: on Android an id is good until somebody joins two people.

**By hand**, with the device tool, on the screen:

| What | What came of it | |
|---|---|---|
| "Ask for the contacts", and "Don't allow" | `Denied`. Asked again, Android asks a second time, and after the second no it does not ask any more; the app hears `Denied` each time | passed |
| "Ask for the contacts" and "Ask for the calendar", and "Allow" | `Granted`, both | passed |
| "Pick a contact" | **unsupported**: the runner does not hand the answer of another activity to a plugin | as written |
| "Sign in with a passkey", "Ask for a rating" | **failed** (`no_passkey`), **blocked** (`no_play`) | as written |

The screen fell asleep once. The device tool cannot wake it, so that was done with `adb`.

### Not executed on iOS, for the next time the Simulator is here

Since 1 January 2027, 04:40, no Simulator is installed on this Mac: only one platform's is at a time, and it is Android's turn. These had not been run
by then. Nothing is known to be wrong with them, and nothing is claimed.

| What | State | What it takes |
|---|---|---|
| `contacts`: `delete_contact` where one person has cards in several accounts, so that only one of them goes | not executed | a second account with contacts on the Simulator, and the two cards linked |
| `calendar`: `delete_event` on one date of a series that was changed by itself | not executed | a series of the device's own calendar, with one date moved. The one that ran was a subscribed calendar |
| `app-tracking` with the permission given | not executed | "Allow" in the system's question; "Don't allow" ran |
| `secure-storage` through its plugin: store, read back, delete | not executed | a build that is signed with a keychain entitlement. The section in `examples/plugin-tour` is written, and the next part says what it answered without one |
| `live-activities` and `home-widgets`, call by call | not executed | each call of the two contracts ticked off. That an activity and a widget are shown did pass ([push-background-extensions.md](push-background-extensions.md)) |

### Secure storage in an app on this Mac, 1 January 2027

The section of `secure-storage` in `examples/plugin-tour` ran in a window on this Mac (Mac Catalyst, macOS 26.2), in the test
`the_tour_of_the_written_plugins_answers_on_uikit`. The test passed, and it asks for no more than the first line: that the section runs and answers.
**Nothing was stored.** The test signs its app without a keychain entitlement, and the Keychain then refuses to write and to delete.

| Call | What it answered | What that shows |
|---|---|---|
| `get`, of what the last start wrote | passed, "nothing" | nothing by itself: an empty store says the same |
| `set` | failed, `OSStatus -34018`: the entitlement is missing | the plugin reaches the Keychain, and its refusal comes to the app as an error |
| `get`, of what was just set | passed, "nothing" | nothing: there was no value to read |
| `set`, of another key | failed, `OSStatus -34018` | as above |
| `delete` | failed, `OSStatus -34018` | as above |
| `get`, of what was deleted | passed, "nothing" | nothing: it had never been there |
| `set`, with a value that is no base64 | failed, named as such | the plugin refuses it before the Keychain is asked |

The "nothing" next to those refusals looked like an error that somebody swallowed. It is none of Scion's: `crates/scion-ios/src/secure_storage.rs` makes "nothing"
only of `-25300`, the Keychain's own "not found", and an error of every other code. So that is what macOS answers to a read by such an app.

To store, to read back and to delete through this plugin is therefore *not executed* on Apple's side. On Android the whole section is *not executed*: the app was
packaged with it, and the part `storage` of `scripts/android-plugins.sh` waits for an emulator. In a test on the desktop the whole section passed, with a store in
memory. `secure-storage` stays *partial*.

## What running them found

- **UIKit says 0.01 for a full battery in a Catalyst app.** `UIDevice.batteryLevel` is 1.0 in a program without a bundle and 0.01 in an app, on macOS 26. The
  adapter asks the Mac itself there. A phone is not affected as far as is known; nobody looked.
- **The system's voice says yes to a stop and speaks on**, when the stop comes before it has begun, and calls what was stopped "finished". The adapter
  stops it again when it begins and remembers that it did. It also keeps the queue itself: dropping one waiting call would have silenced the others.
- **A page of a PDF outlived its document.** PDFKit wrote "unsupported" to the log and drew it all the same. The adapter keeps the document now.
- **A static library that links a Swift package swallows it**, and the app then had it twice. The library depends on the package, and the app alone links it.
- `[ios] frameworks` stood in every manifest and nobody read it.
- A call that was cancelled before it reached its thread began all the same. It was corrected on iOS here and on Android after the
  [review](native-adapters-review.md), which showed it.

