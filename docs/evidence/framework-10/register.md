# Continuous engineering after C4: packages and what each has to prove

Begun on 30 December 2026 from `9825ef1`. **C4 (`2cdbf8f`) is the accepted baseline.** What is built here is not accepted until a candidate has its own gate, independent rounds and an independent reading. `main` is unchanged.

One package owns its files while it works. A row changes when something is on the branch, and not before.

| Package | What it has to prove | Owns | State |
|---|---|---|---|
| `mac-host` | An iOS app runs, reloads and is audited natively on a Mac, without a Simulator or a phone; a planted native fault is found | the Mac target of the CLI, native capture in `scion-ios` | on the branch, 30 December. Faults planted in an app are found in UIKit; 73 screens in 11 looks, with 150 faults for the packages below; 2,662 workspace tests. The gate has steps for it and has not run on it yet. [Record](mac-host.md) |
| `adaptive-ui` | No word is broken and no amount is cut on any of 73 screens at any type size, while the check blocks; both apps look finished on the emulator and in wide windows | `scion-ui` without native bars, the three example apps, the rules of `scion verify` | on the branch, 30 December. Broken words, headless: Finance 490, Travel 257, gallery 143 and the starters 12, all 0 now, and one blocks. In UIKit 408, now 0; 41 findings are left there, all of the iOS host. The tour on a phone's screen: not executed. [Record](adaptive-ui.md) |
| `native-adapters` | A plugin's Swift half, and a Kotlin or Java half with a Maven library, is compiled by Scion's own commands and has run | `scion-plugin`, adapter builds, the plugin hosts | on the branch, 30 December. Swift, Objective-C, Java and Kotlin are compiled by every command; an app on a Mac and in the Simulator got answers from twelve plugins; the first archive by Xcode. Android: compiled and on a JVM, not executed on a device. **An independent reading found 2 critical faults, both in what holds Gradle's downloads, and 9 major ones; being corrected.** [Record](native-adapters.md) |
| `commerce` | A demo app buys, restores, renews and loses access correctly, with a fake store and with Apple's own StoreKit code on a Mac, without an account or money | `plugins/` for both stores, the server's half | on the branch, 30 December. Buys, restores, renews and loses access in the fake store and with Apple's own StoreKit code; Play's half on a JVM. No account, no money, no phone. **An independent reading found it not ready to sell: 6 critical faults and 13 major ones, between phone and server; being corrected.** [Record](commerce.md) |
| `native-ios` | Alerts, menus, pickers, search, large titles, tab bars and sheets are UIKit's own, seen in light, dark and at large type | the controls of `scion-ios` | on the branch, 31 December. Alerts, action sheets, menus, pickers, a select, a segmented control, a stepper, search, tab bars with badges and a search tab, a title that collapses, toolbars and sheets are UIKit's own, touched on an iPhone 17 Pro in the Simulator; new apps have the platform's tab bar. The four faults the Mac host found are closed. Unsupported: a tab bar that shrinks. Not executed: an iPad, iOS 15 to 18, a phone. [Record](native-ios.md) |
| `motion-performance` | What motion is missing exists; startup, scrolling, mounting and memory are measured before and after each change | the motion engine, `benchmarks/` | next |
| `push-background-extensions` | A notification is routed, background work runs, an extension is built, on what can be run without an account | `sdk::push`, background, extension targets | at work |
| `android-native` | Android's own controls where the platform has them; Material 3 Expressive as an option that costs nothing when it is off | `scion-android`, the runner | after `native-adapters` |
| `state-offline` | Restoration, cancellation, server caching and offline changes survive a killed process and a lost network | signals, queries, `scion-net` | at work |
| `architecture-sdlc` | A project's profile, records and signed approvals are checked by tools and never reach an app's binary | profiles, records | next |
| `developer-experience` | From nothing to a running app, and from an edit to the screen, in measured time; every failure names its fix | the CLI's tooling, contracts for Windows, Daedalus Studio and VSCodium-Rust | next |
| `intelligence` | Fewer tokens and failed builds for a feature, by counts that need no model, and by real costs when one is available | task context, contracts, the learning loop | next |
| `labs-native` | Both apps on native navigation, tab bars and glass | the two apps' chrome | after `native-ios`, `adaptive-ui` |
| `one-day-app` | A sophisticated app in less than 24 hours, functional and visual checks included | a new example | after the above |
| `acceptance` | A candidate: the gate, independent rounds, an independent reading, every screen looked at | nothing | last |

**The tier "catalyst"** is new in the records: UIKit running natively on macOS through Mac Catalyst. It is real UIKit, text and controls, and no iPhone: no touch hardware, no iPhone idiom by default, no camera, no ProMotion display. It stands between *compiled* and *phone*.

**Since 17:20 on the same day the iOS Simulator may be used**, one platform at a time: while the iOS runtime is installed there is no Android emulator, and the other way round. The first stretch is iOS. The first two things it gave: the gallery on an iPhone 17 Pro with iOS 26.3, started by `scion dev`, and a real
archive by Xcode, which had refused one until then.
