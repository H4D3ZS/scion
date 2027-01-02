# Changelog

All notable changes to Project Scion. This project follows [Semantic Versioning](https://semver.org).

## [Unreleased]

### Examples of components that run (`scion-cli`, `scion-ui`)
- `scion api show <component>` has an example for 49 components, which costs a little and saves nothing that was measured: over twenty tasks
  of an app the tools' answers are 636 bytes longer, of 250,303, with as many look-ups and commands. It is in because the tests of Scion run
  and audit each example, so that none goes stale, and the first run found the header below. It also says what was measured on the example:
  what it announces, how high what takes touches is, and which platforms draw it themselves.
- A name that other frameworks have, such as `ListTile` or `DatePicker`, is answered with the call to write, beside the names that are there.
- `scion docs --task` has such an example only where it has no recipe, which was so for none of the twenty.
- The header of `data_table` is readable in light mode. It had 4.39:1 against the band behind it.

### Android's own search field, keyboards and way back (`scion-core`, `scion-android`)
- **Android's Back closes the sheet, dialog, menu or viewer in front of the page.** It took the page beneath away, or ended the app. It does
  so also where `dismiss_on_backdrop` is `false`: call `.requires_answer()` on an overlay that only the app may close.
- **If your app calls `router.flush_to_runtime` and has neither a `RouterHost` nor `predictive_back`, Back leaves the app at the first press
  now.** Each route that was pushed used to swallow one press, and the page stayed where it was. To go back a page, bind it to the screen:
  `.predictive_back(move || router.pop())`. An app with a `RouterHost` never had this.
- `keyboard`, `content_type`, `capitals` and `autocorrect` work on Android. What a field masks, what asks for a password, a code or a card, and
  what is `.private()` is never corrected, suggested or learnt, and Android saves the text of no field by itself.
- `SearchBar::mount_native` is `SearchView` on Android. A text field has no underline of the theme's, and a progress bar is as high as you say.
- `scion-plugin-material-expressive`: Google's Material 3 Expressive controls, for an app that names the plugin. Others have nothing of it.
- **A microphone recording ends when its activity closes, and its file is complete.** It went on, and nothing in the app could stop it. An
  activity that Android makes anew, for another language for example, ends it too.
- **On Android a sound ends when its activity closes**, unless the app says that it plays in the background: it asks for
  `android.permission.FOREGROUND_SERVICE_MEDIA_PLAYBACK`, as Android has such an app do. There it goes on, and the next activity can pause
  and stop it, which nothing could before. The service that keeps the process alive is the app's, or a plugin's.
- None of this has been seen on a phone or an emulator yet.

### An app is packaged as itself (`scion-cli`)
- **If you packaged an app by name from the root of a workspace, look at what you have.** `--package <app>` took the identifier, the name,
  the assets and the plugin settings of the directory it was typed in, and not those in the `scion.toml` of the app.
- `scion dev` now uses the directory of the package, with hot reload and with `--once`. `scion ship` and `scion build --release` refuse, and name the directory to
  give with `--dir`.
- `scion verify` names a package that has no `build_app`. It gave the compiler's error about a file that nobody wrote.

### `scion mcp` drives your own app (`scion-cli`)
- **An agent taps the real app now, so look at this if yours can order, pay or delete.** `open_app`, `tap_node`, `type_text` and the others
  drove the hello-lippie demo. They build and run the app at `--root`. On a Mac it is held while they do: it reaches this
  computer and no other and looks up no name, and `--allow-network` lets its requests out. What it has another program do, such as a page
  in the browser, is not held. **On Linux and Windows nothing holds them**: point the app at a test server, or start
  the server with `--read-only`, which runs nothing. `network` in the first answer says which it is.
- `open_app` builds again after an edit of any crate that the app is built with, also of one beside it in its workspace. It looked only
  below `--root`, and answered from the old build without a word.
- `scion verify` and `native_picture` tap nothing and are not held: what a screen requests as it opens goes out, as before.
- `scion verify --gate` runs the tests of the app, `scion check --strict` and `scion verify`, and gives one short answer. A check that
  could not look at everything, for example on a computer without the Android SDK, is `not executed` with the reason, and the whole has
  not passed. Only the audit of release binaries does not count, which `scion ship` does.

### Records of how a project works, and the layer rules (`scion-cli`)
- **Breaking** for whoever tried `[sdlc]` before 1 January 2027: what a test showed and what somebody approved can no longer be written by hand, so those files are
  refused. An independent reader had found ten ways to look approved or tested without being it.
  - Delete `acceptance/`, `changes/`, `decisions/`, `approvals/` and `approvers` in `docs/sdlc/`. Run `scion knowledge receipt STORY-0001` for each story: the computer
    that ran the test keeps what came out, and another one says *not executed* until it has run it too. A decision can go on as a page of Markdown.
  - Begin the approvals anew with `scion knowledge approval approvers --add <name> --key <key.pub>`. Nothing that was signed before counts.
  - In `scion.toml`, `require` is gone; `signed = ["requirement", "iteration", "release"]` says what a person signs. A requirement has no `[[criteria]]`: they belong to a story.
    A release has no `state`, `candidate` and `gates`. `supersedes`, `body`, `observe`, `control`, `tier` and `of` are gone, and each is refused by name.
- A project can keep requirements, stories, sprints or phases and releases as short text files in `docs/sdlc/`, in one of six ways of working. `scion check` says where one claims
  more than there is behind it (SCION032, SCION033), and what to do next. Without `[sdlc]` there is no file, no rule and no line. The guide is `docs/PROCESS.md`.
  **To try, not to rely on:** a second independent reading proved eight ways to make something look approved or tested that was not, and its author found a ninth. Each is closed and has a test. Until a
  third reading has confirmed it, nothing in it may be relied on for a real approval.
- `scion new --methodology <agile|scrum|kanban|hybrid|waterfall|devops>` starts an app with one story that can be finished. `scion handoff` and `scion docs --task` name the stories in progress,
  and `scion docs --write` lists all of them in `docs/sdlc/STATUS.md`.
- Where a project has its releases signed, `scion ship` asks before a build for a store whether somebody approved that version and that source, and whether its tests passed on the computer that builds. A rejection on any branch the clone has stops it.
- **Breaking**: SCION026 looks behind the packages of `app`, `state` and `ui` crates too, in a project with `infra` crates, and knows a database or a client by the category it gives itself. A
  package with a category that is wrong is let through by a line in the manifest, `[package.metadata.scion.plain]`, with the reason, and the receipt names it. Each finding of SCION026 and SCION027 ends with what to do instead.
- A new app declares its tabs, so `scion verify` opens every one and not the first alone. The `commerce`, `social` and `dashboard` templates have no router yet: only their first tab is looked at.
- `scion knowledge receipt` no longer takes the pass of a test for that of another one with the same name. It asks for one test by its whole name, and a name that can mean two is refused.
- **Breaking** for approvals made with an earlier build of 1 January 2027: the approval of a release whose work had been rejected under another number before no longer counts unless it names that
  rejection. Signing it again needs the key of the approver. A pass is of the whole repository now, so each has to be run once more.

### What the user left is there again (`scion-core`, `scion-router`, `scion-platform`, `scion-ios`, `scion-android`)
- After the system ended the app in the background, its tabs, stacks, modal screens, fields, switches, choices and open sheets come back
  by themselves. iOS keeps them with the scene, Android in the activity's bundle, and both drop them when the user closes the app.
  `Route::from_route_id` has to know the ids that `route_id` gives.
  **Scroll offsets: on iOS they come back, seen on a simulator. On Android the page is there but not how far it was scrolled** -- seen on
  an emulator on 2 January. This entry said both platforms; for Android it had only been tested headless, where the fault cannot show.
  A repair is being written.
- `cx.restores(signal)` and `cx.restores_as` do the same for state of your own, `cx.persist_store` for a store.
- A field that masks its text, or asks for a password or a code, is left out, though not yet in every case (the note in `docs/STATE.md`);
  `.private()` marks another one. The boxes for a passcode
  no longer show their digits in DevTools and `scion mcp`.
- What somebody typed is no longer lost because of a component beside it when the app is built again: for a larger text size, in the dark, on
  a new day or in another region. The component was a code block whose "Copy" was tapped, a section of a diff that was closed, a figure that
  had rolled, or a page with a large title that was scrolled. It happened when there was one more or one fewer of them than before, as in a
  chat with a new answer. A calendar, a time picker or a rule for numbers is enough for an app to be built again at midnight. The four were
  each tried in both directions; a host asking for one itself, for a bar of another height, was not tried.
- **A number that was typed is the same number after the region has changed.** Its text was kept and read with the signs of the new region:
  "1.800", typed as 1.8, became 1,800 without a word. A `Field` with `Rule::number`, `Rule::min` or `Rule::max` now keeps the number and
  changes its signs, in the running app and after a restart, and a form with an amount in it no longer starts afresh for the region. **An app
  that reads the text itself has to say that it is a number**, with one of two new functions: `Field::for_number` or `cx.restores_number`.
  One that says nothing has it as before: a text that started empty is another number then, and one that was filled in has its form start
  afresh. Known gap: where thousands are grouped in twos, as in India, "12,34,567" keeps its groups and is refused in another region. One
  sees that, and no number changes.
- An app no longer ends when it is built again over a value that nobody had changed and its builder, or an effect in it, calls `update()` on
  that value. It was a panic with a message about `with()`, which had nothing to do with it. It needs a value that is restored or bound to a
  control. `scion-finance`, open at midnight with nothing changed since it was opened, did it. `set()` was never affected.
- A value comes back only where it is certain: the same line, as many of them, the same start. Elsewhere the screen starts afresh and
  `cx.started_afresh()` says so. **What it costs to go dark with `cx.keyed`, in millions of processor
  instructions, in a build as an app ships:**

  | Rows | before this work | first version of it | now |
  |---|---|---|---|
  | 1,000 | 21.8 | 28.1 | 25.0 |
  | 4,000 | 209.5 | 148.2 | not counted |
  | 8,000 | 744.8 | 406.0 | 185.2 |

  The last column is from a later count, in which the first version reads 27.8 and 403.1. **So going dark is still dearer than before at
  1,000 rows, and about a quarter at 8,000.**

  What changed between the first version and now is two loops that walked over all rows for each row. One of them had come with this work. A
  third was only in builds with the developer tools. The savings, for `cx.keyed` and for plain rows:

  | Rows | building | first frame | going dark | leaving the app |
  |---|---|---|---|---|
  | 1,000 | −15 and −23 % | −6 % | −10 and −16 % | no change |
  | 8,000 | −63 and −73 % | −34 % | −54 and −68 % | no change |

  A row costs about the same now at 1,000 and at 8,000 rows. A list built with `VirtualList` never met these loops.
  **Leaving the app is dearer than before this work at every size**: that is when everything open is written down, for the case that the
  system ends the app. For `cx.keyed` it is 17 % at 1,000 rows, 31 % at 4,000 and 49 % at 8,000. A plain list takes two to three times the
  instructions, but stays under 1.5 ms. What it costs to close a *screen* with many rows was not counted.
  **How good the figures are:** the first two columns and those for leaving the app come from **one process per commit**. Read them as "about": they are
  good to roughly ±3 %, and ±4 % for leaving. The last column and the savings come from a later tool, which runs each program in eight processes
  in turn and takes the lowest count. They scatter by about 0.5 %, and 1 % for leaving the app. That going dark is dearer at 1,000 rows, and leaving the app at every size,
  is more than either tolerance.
  **These are instructions and not time**, counted headless on an Apple M1, and no native view is in them. Times were only measured for the
  first version, at 8,000 rows, the quickest of five runs: 38.5 ms against 77.8 for going dark, and 13.3 against 8.8 for leaving
  the app. Figures that this entry carried before 2 January, among them 134 ms for going dark, were measured with the developer tools on and describe no app.
  What is kept is larger: 1,000 typed rows take 145 kB of the 200 KiB there is room for, where they took 112, so about 1,412 fit
  where about 1,828 did.
- **Breaking**: `Router::{nav_state, restore_nav_state}`, `Runtime::set_snapshot_sink`, `KvStore::{save_snapshot, load_snapshot}` and
  `StorageError::Snapshot` are gone. Nothing takes their place, because nobody has to call anything. `Runtime::snapshot_state` takes a
  function for the scroll offsets.
- `SaveFile::upgrade` and `sdk::sqlite::Database::migrate` bring along what an earlier version of the app wrote, also when the process
  ends in the middle. Before, a document of another shape was set aside.
- A link that is followed closes the sheet of `Router::present_sheet`, which would have covered its screen.

### Look at this if you save a list with `storage::kv()` (`skills/scion`, the guide)
- **The recipe for a saved list could lose it, in an ordinary update.** It read with `storage::kv().get(KEY).ok().flatten().unwrap_or_default()`.
  An app copies it, an update gives the type of the list one more required field, and the saved list cannot be read any more: the screen shows
  an empty one, and the next "Add" writes that over the real list. If you copied it, let `get` answer its error and save nothing while it does,
  as the recipe does now, or use `SaveFile`, which keeps a copy of what it cannot read.

### Storage says when it does not know (`scion-platform`)
- **A value that could not be read is not written over.** When `storage::kv().get` fails for a key, the next `set` of it puts what is there aside, in the same
  write, and `put_aside` gives it back. So an app that copied the old recipe above keeps the list once it has updated Scion. There is at most one for each
  key, `remove` deletes it with the value, and where it cannot be put aside, `set` fails and changes nothing.
- On Android, `get`, `contains`, `remove` and `SaveFile` answer an error for as long as the app's folder is not known, and not "nothing there". A store that
  was made before that finds the folder once it is known.
- **Breaking**: `KvStore::contains` returns `Result<bool, StorageError>`, and `StorageError` has `NoFolder`.

### UIKit's own controls (`scion-ios`, `scion-ui`)
- The `native_*` components are UIKit's alerts, action sheets, menus, context menus, pickers, steppers, toolbars and sheets, and so are a
  segmented control and a search field, on iOS. A native tab bar has badges and a search tab (`tab_badges`, `search_tab`), a native title
  collapses as the page scrolls, and `native_action_sheet_from` points a sheet at what it is about. `scion new` starts with them.
- A title of a button goes to a second line and is not cut in its middle. A carousel stops at its cards. From right to left, screens come
  from the left.
- UIKit no longer adds insets of its own to a scroll view that reaches the edge of the window, a sheet of a dark app is dark on a light
  phone, and a sheet or dialog that is asked for while the app starts comes.

### Layouts that adapt (`scion-layout`, `scion-ui`, `scion-cli`)
- In a row with `flex_wrap` nothing is pressed narrower than its longest word, and what does not fit goes to the next line.
- `Fit` knows the room of a page, a card, a column or a pane, and says which of two forms fits: `row_or_column`, `two_columns`,
  `title_that_fits`, `fixed_place`, `edge_to_edge`.
- **Breaking**: `scion verify` fails on a word that is broken inside (`word_broken`), at every type size. `.tag("justify:<why>")` lets one pass.

### An iOS app in a window on a Mac (`scion-ios`, `scion-cli`)
- `scion dev --platform ios --device mac` runs the same UIKit host under Mac Catalyst, with hot reload, and is what `scion dev` takes when
  no Simulator is booted and no iPhone is attached. It is not an iPhone; `docs/TESTING.md` says what it proves.
- `scion verify --native` shows every declared screen in UIKit in eleven looks, with a picture and the tree of native views, and finds what
  is cut, covered, too small or out of place there. `--device sim` does it on the booted Simulator, `--baseline` compares pictures.
- `scion device screenshot --platform ios --id mac` has the running app draw its window, without a permission of macOS.

### Notifications, background work, extensions (`scion-platform`, `scion-ios`, `scion-android`, `scion-cli`)
- `push::authorize`, `settings`, `schedule`, `pending` and `device_token` are awaited and end in one of six ways. A registration that
  Apple refuses, and a notification that the user did not allow, were reported as done.
- Categories with buttons and typed answers, threads, levels, pictures, repeating and calendar triggers, Android channels. A button that
  opens nothing reaches `push::on_response` with no screen, and no longer leads the router anywhere when the app is opened later.
- Android keeps what waits in an alarm and a file: it comes after the process has ended and after a restart. Job requests too.
- `scion-plugin-fcm`: Firebase behind the same calls, by installation id. `[android] google_services` names the project's file.
- `scion-push-server`: payloads, keys and answers of Apple's service and Firebase, for a server.
- `scion ship` refuses a provisioning profile without push before it compiles, for an app that asks for it.
- An iOS app without `push` no longer has the methods of a push app in its delegate.
- `push::signed_in` and `only_for` on the server: a push for somebody who has signed out opens nothing and reaches no handler. The name is
  kept, and what is said before the app is up never takes its place. `push::person()` says who it is.
- **Breaking**: `ScionHost.loadNativeLibrary` takes a context. A host app writes `ScionHost.loadNativeLibrary(this, "my_app")` in
  `Application.onCreate`, in the place of its own `System.loadLibrary("my_app")`, which still compiles and is wrong. On Android, an app's files are known before anything of it runs, `on_launch`
  included. A `POST` is sent once, and one that never left is tried again; a transfer has an end, 64
  notifications wait at most, and an exception on a thread of the runner no longer ends the app.
- A sign-out in a process without a screen is finished: what the app named with `cx.forgets` is cleared by the next start that builds it, once,
  before anybody can type. `scion::may_hold_former_data()` says whether that is still to come or did not work.
- Each module of the system finds the others in an app that was started without a screen. A sign-out stops what `carry_on` runs.
- **On Android, a handler of a push, a task or a transfer can call a plugin in an app that was started without a screen.** It was answered
  `blocked`; on iOS it worked. What needs an activity still answers `blocked` there, `no_activity`: asking for a permission
  that is not granted, and what a plugin shows. An adapter may be made on another thread than the main one
  now; by reading, none of the eleven in this repository minds. Checked by tests on a computer and by reading, not on a phone.
- On Android an answer that is given again has the time of its handler, also when something else woke the app. The app was frozen in the
  middle of a longer one.
- On Android a share that hangs no longer holds up the ones after it, a download that is nearly there is not given up, an upload whose file is
  gone ends at once, and a button that was pressed twice is given once.
- A sign-out that is tried again names the work of `carry_on` that still runs. `{:?}` of a launch reason or a notification has none of its
  words.
- An app with Live Activities can be built for the Mac, and `scion verify --native` shows its screens.
- `scion check` warns when a handler is registered while a screen is built, or `main.rs` does not call `on_launch` (SCION035).
- `background_push`, `background_tasks::carry_on` (iOS 26 shows it), `transfers` and `app_group`.
- **Breaking**: the module `push` is two. `notifications` is what the phone shows by itself and needs no entitlement and no profile;
  `push` is what comes from a server, and brings the other along. Both are `sdk::push` in Rust, and the first half is
  `sdk::notifications`, too.
- On Android, another app can no longer press a button of a notification or take one away, a button no longer ends a reminder that
  repeats, and one that a set clock went past is shown. Alarms are set again at every start, after a force stop too.
- What the user did with a notification is on disk until the handler has returned, and given again if the process ended before
  (`Response::{key, given_before}`, `push::{unfinished, settle}`).
- A sign-out (`signed_out()`) takes along notifications, unfinished answers, the registration for pushes, what was shared, what the
  widgets show, and transfers. New for that: `app_group::clear` and `transfers::{running, cancel_all}`. `scion check` warns about an app with
  a gate or a sign-in that never calls it (SCION034). `push::unregister` is awaited, and a push
  service has a way to stop (`RemotePushProvider::stop`). `push::cancel_all` says whether it worked.
- **A sign-out deletes the photos, videos and documents that the camera and the pickers gave the app**, and ends a recording. They stayed in the
  cache, for whoever came next. So copy what you want to keep. What was picked on iOS with an earlier version had its own name there and
  cannot be told from your files: it stays. What comes from a camera or a picker after the sign-out is deleted, and the app gets an error.
- **A sign-out ends every sound of `sdk::audio`**, also a track that plays in the background: if your app plays music for everybody, play it
  again. Nobody could stop it afterwards, because the handle was in the app that had ended. It no longer waits for a file that is being
  prepared. An `AudioBackend` of your own needs `stop_all`.
- **If your app has the plugin `image-editor`, run `scion plugin add image-editor --force`.** The pictures it makes stayed after a sign-out, in the
  cache on Android and in the temporary directory on iOS. They go now, but the adapter is a file in your app, and **an update of Scion does
  not change it**. Pictures that are there already have random names, cannot be told from your files, and stay. A plugin of your own is covered
  when it writes into the folder that [NATIVE_PLUGINS.md](docs/NATIVE_PLUGINS.md) names, and not otherwise.
- The offline queue of the analytics plugins (`posthog`, `sentry`, `mixpanel`, `amplitude`, `segment`, `rudderstack`, `opentelemetry`) has
  `clear`. **The events of the last person waited in it after a sign-out, and were sent when the phone had a network again.** A sign-out
  deletes them now, once the client of the plugin is made. To keep them, open it with `OfflineQueue::open(SLUG)`; to send them, call `flush`
  before the sign-out. **The plugin is code in your app: run `scion plugin add <name> --force` to get this.** The queue's text promised each
  event at least once. It says now that an event is dropped after twenty errors of the service, or when ten thousand newer ones wait.
- On iOS, two picked files of one name are two files. The second took the place of the first. A document that could not be copied with
  `copy_to_cache` is an error; the app was given the path in the system's inbox instead.
- **If you store the `uri` of a document that was picked with `copy_to_cache` on iOS, look at this.** The document is moved out of the system's
  inbox now, and `uri` names the copy. An address of the inbox that you stored leads to nothing once the system has emptied it, and the new
  one leads to nothing after a sign-out: store a copy of your own. A photo or a video has another path than before, in a folder of its own, and
  the path of a video is the one Scion gave the camera, not the one the camera gives back.
- `transfers` and `share::share_file` work on Android, and so does what other apps share with the app (`[android] share`,
  `app_group::{on_received, received}`). The picture in the status bar is made from the app's icon.
- A transfer that takes the place of another is no longer told as ended.
- `apns::Key::renew` takes the token that was refused, and ends what would have made tokens without end. So does `fcm::Access::renew`.
- `scion open ios --new-extension <name> --kind widget|live-activity|share`: what is shown is one Rust struct, and its Swift type is
  written from it. `[ios.intents.<name>]` gives Siri a link of the app with no Swift.
- A process that iOS starts without a screen has the network and storage that a handler is promised.

### Purchases (`plugins/`, `scion-cli`)
- `scion plugin add store`: purchases, subscriptions and what they open, over StoreKit 2 and Google Play Billing 9.2.1, with a paywall
  that has every state. `[store.products]` in `scion.toml` says what is sold, for the app, its server and `scion check`.
- What finishes a purchase can only be made by the ledger after it was saved, the same purchase is given once whichever way it comes, and
  an answer that was lost is asked about before anybody can buy again.
- `FakeStore`, in debug builds, plays the App Store or Play on the virtual clock and lists what an app did that would have cost somebody
  money. A release that has it is refused (SCION031).
- `scion-store-server`: Apple's signed payloads against a pinned root, Google's answers, and three routes that write each purchase down once.
- The app and its server have one question and one answer, `Ask` and `Held`. Every answer is everything that the account has, and a purchase
  is finished only when its name is in it. So a new phone has the coins, a refund that only the server heard of closes the door, and a server
  that lost something is told again. `Store::spend` goes through the server and tells a closure whether the units were spent.
- Each account of an app has a book of its own on the phone: `Setup::account` and `Store::sign_in`. `Store::change_plan` moves to another plan
  on both stores.
- RevenueCat behind the same API, and Stripe's hosted page for what is used outside the app.
- `scion_core::now_ms()` is the time that `sleep_ms` waits on.

### What a build loads (`scion-cli`, `scripts/setup`)
- **Breaking**: no build changes `Cargo.lock`. Where a `Cargo.toml` asks for more, `scion dev`, `check`, `verify`, `build` and `ship` say so
  and stop; `scion lock` brings the file along and shows what comes in. An app without a `Cargo.lock` needs one first.
- **Breaking**: Android builds use `build-tools;37.0.0` and `platforms;android-36` and no other version, each compared with committed
  checksums before anything of it runs. The refusal has the `sdkmanager` command.
- **Breaking**: `scion ship --cloud` has no default image. `--tart-image` takes one with its digest, and the VM runs your own `scion`.
- **Breaking**: a package for a store takes the framework that the app's new `scion.lock` names, by a checksum of its files,
  and no other. `scion lock` writes it, and shows the commits since the one before. `scion dev` says in a line when it is another.
- **Breaking**: the NDK is `ndk;30.0.16248370` whatever else is installed, compared with committed checksums on a Mac, and an entry of
  `[ios] xcframeworks` needs its SHA-256 behind the path. The refusal prints the line.
- **Breaking**: a `rust-toolchain.toml` with a `path`, `paths` or a source outside the repository in `.cargo/config.toml`, and a `target/` or
  `.scion/ios/` that is in Git are refused. Each let a build use something that no lockfile shows.
- An app whose path to the framework leads nowhere, as on a second computer, hears it in one line from every command that builds, and from
  `scion check --static-only`. `scion doctor` asks for the NDK that a build takes.
- The report of `scion ship` has the framework, Rust, and what a file of the repository decided. The Rust that rustup installed is compared
  with the release.
- `scion lock` says who published a new crate, when, and whether it runs code while it is built. `scion plugin lock` prints Swift packages with
  their commits.
- An app cannot bring an Android runner of its own: the one inside `scion` is used, for the framework's examples too.
- Gradle runs with a home of its own, `~/.scion/cache/gradle`, and installs nothing of the Android SDK. Scion loads its archive itself, and no installed Gradle runs. Of `~/.gradle` only the
  address of a proxy is read, so its first build loads its tools again.
- `docs/SUPPLY_CHAIN.md` says for everything that a command loads what holds it, and what nothing holds.

### Native plugins (`scion-cli`, `scion-plugin`, the Android runner)
- **Breaking**: an unknown key in `scion-plugin.toml`, a half that `native` does not name and a source that no build takes are errors.
- **Breaking**: only an app with a Maven library, Kotlin or a pinned `.aar` is built with Gradle. Every other one is packaged without
  it, also with `scion ship --stage` where Gradle is installed.
- Gradle loads nothing without a SHA-256: Scion has the list for its Android plugin on macOS, Linux and Windows, and
  `verification-metadata.xml` has what the app's libraries bring. A rule in it that trusts something is refused.
- **Breaking**: an app that depends on a plugin with a native half and does not name it in `scion.toml` is refused. It was built without
  that half.
- A build names what the app's table in `scion.toml` leaves out of a plugin's; `without = [..]` says that it is meant.
- `contacts` and `calendar` delete what was meant and nothing else: a contact that the app made is never joined to somebody of the same name,
  and an event that repeats is `unsupported`, because its id does not say which date. An app that has them already gets the new
  halves with `scion plugin add contacts calendar --force`, which writes their crates anew.
- `SecureStoragePlugin::declare()` no longer has the log say "blocked (adapter_missing)" of a plugin that works.
- A finished package without the class of a plugin does not ship.
- `calendar`, `pdf-kit` and `image-editor` ran on an Android emulator too, and are *ran* in the catalogue.
- `scion plugin info` no longer calls StoreKit 2, Play Billing, RevenueCat and Firebase messaging *missing*: they come with Scion and are *partial*.
- A plugin outside the app, in an app behind a symbolic link such as `/var` on a Mac, no longer has Gradle read the whole disk for Java.
- A call that the app stopped before it began does nothing and is `not_executed`, on Android too.
- A standing in the catalogue says where something ran. `verified` takes a phone or the real service, and no entry has it.

### Networking, storage and offline work (`scion-net`, `scion-platform`)
- **Breaking**: `NetError` can no longer be printed with `{}` and is no `std::error::Error`. `?` took it into a
  `Failure` as *failed*, a timeout too, and what failed may be sent again: `load_with_retry` repeated a request
  nobody knew the fate of. `?` now gives a `Failure` of the same state, `.text()` prints it, and
  `.outcome(method)` says more where the method is known.
- **Breaking**: `NetError::Unreachable` is new, so a `match` on `NetError` needs an arm for it. There was never a
  connection and nothing was sent. `NetError::Transport` now means that the request may have arrived.
- **Breaking**: a guest imports `host_storage` and the bridge has a tag for `Unreachable`, so the ABI fingerprint
  changed. Guests and hosts have to be built from the same version.
- `scion::net::Client` talks to one server: a deadline, one connection for identical reads, and retries only after
  a clear no. A timeout and a lost connection are `Failure::Inconclusive` and are never sent again by the framework.
- `Debug` of requests, responses, bridge messages and push tokens leaves out header values, queries, bodies and tokens.
- `storage::sync::Replica` keeps changes that wait for a server in the app's own document.
- An app in a browser keeps its files in `localStorage`.
- `secure::Vault` tells a secret that stayed on another phone from one that was never stored. Android apps are packaged
  with backup rules that leave out what a new phone cannot decrypt.

### Motion (`scion-core`, `scion-layout`, `scion-ui`, `scion-wasm-abi`)
- **Breaking**: `.shared_element`, `.keyboard_docked`, `UiNode::{shared_element, keyboard_docked}`,
  `SharedElementDelta`, `shared_element_delta` and `keyboard_docked_offset` are gone. No host ever read
  them. `docs/MIGRATION.md` says what to use.
- **Breaking**: `ScrollMotionBinding` has two more fields; build it with `ScrollMotionBinding::new`.
- **Breaking**, for whoever writes a host: `ExitPool::finish` takes one more argument, whether the host can show a part of a picture.
  `motion::Crop` is two numbers and not four, how wide and how high the place of the picture is. `ShapeItem` has the field `fit`. And
  the view of an overlay is attached to the root, or to the content of a sheet of the system, and not to the view it was called in:
  `Runtime::shown_in` says which. They are there for the hosts. No app and no plugin in this repository uses them, and none outside
  it is known.
- `.follows(source, channel, stops)` moves a view along with whatever moves another one.
- `keyframe_track` with a curve or a spring for every stop, and `background_keyframes`.
- A part of a `sequence`, `parallel` or `stagger` keeps its repeats and its completion callback. Both
  were dropped. Parts that move the same property are all played again when the composition repeats, and
  one with a start of its own no longer ends the ones before it.
- A scroll container drives every target bound to it, not only the last.
- Reduced motion: a parallax header still shows its title bar, scrolling from code jumps, and
  `ScrollMotionBinding::decorative` leaves out movement that is only for looks.
- The web plays rolling numbers and the parallax of a header.
- Under reduced motion an entrance (`.entering(..)`, `.entrance_stagger(..)`) fades in where it is over
  150 ms. It landed at once, and on iOS `.entrance_stagger(..)` still travelled.
- Android tells `scion_layout::motion` about *Remove animations* before the first screen is built and while
  the app is in front, so route changes, effects and the parallax follow it.
- iOS and Android stop a platform effect on a view that a drag or a scroll takes over. The iOS skeleton
  stands still under Reduce Motion.
- Plugin catalogue: Lottie and Rive have a view and calls with types, and are pinned at 6.7.1 and 11.17.2.
- Layout transitions and recycled cells cost a fraction of what they did: thread CPU P50 of a layout transition
  314 → 46 µs for 48 views, 4,664 → 182 µs for 192 and 74,597 → 730 µs for 768, and P95 of a picture taken from memory
  into a recycled cell 2,597 → 128 µs (`benchmarks/perf/app`, three rounds under the build lock; the counts were the
  same in every round). Whether a list that scrolls takes longer is *inconclusive*: slower in one round, faster in
  another.
- On Android a flick has the speed of its finger, and a drag ends with the finger that began it. The speed was measured
  in the space of the view, which moves with the finger, so a flick of 1,500 pixels a second was reported as nearly
  none: a sheet closed only when it was dragged far, and a flicked card stopped dead. It is measured on the screen now.
  **What that made common, and is repaired in this release: a sheet closed by a flick could not be opened again.** In
  the Finance lab's "New goal", a flick closed the sheet, and tapping the button that opens it then left only a grey
  rectangle — the sheet counted as open and was out of sight, and restarting the app was the way out. Seen twice on an
  emulator, the second time from a fresh start. A sheet now opens where it opened first, also after a flick has closed
  it, and one resting at its lower height counts a drag from there. **A slow drag no longer leaves
  it out of sight and open**: a sheet that Scion draws is as high as its highest height now, so that at a lower one the rest of
  it is below.
  The repair's evidence is headless — on a device it
  is *not executed*. **The fault is older than the fix, which made it common rather than
  possible**: a slow drag of more than 382 points closed that sheet before as well, and left it in the same state. The
  cause is that letting go of a sheet both closes it and lets the engine carry it to the nearest height, while nothing
  puts it back when it opens again — so it opens where the engine left it. That also tells the two labs apart: with a
  window of 850 points, "New goal" rests halfway at 136 and "Add to a list" at 170, so a flick of 150 passes the mark
  for one and not the other, and the first is carried to 272 while the second returns to 0.
- What a row becomes no longer depends on what was shown before it, in the one case that was found. A row had given way; the
  window then changed so that a style rule such as `.on_landscape(|s| s.wrap(true))` made that same row wrap. A row **inside** it
  did not give way then, and reached out of its box until the next layout pass, in one tree 99 points past a 390-point window.
  Shown by a test for a phone that is turned. Of 12,002 random trees 2 had it, and with the correction none. Other ways to it are
  not ruled out. An earlier entry here said that the dependency never exists. That was more than had been measured.
- **A sheet, a dialog, a menu, an open photo and a `Modal` lie over the whole window, wherever they are called.** Called in a screen,
  as `docs/MIGRATION.md` shows it, they had only the room that was left there: a sheet or a dialog the strip below the page with its
  button under the bar of the system, and a menu pushed down what came after it. What is typed in one is still as private as the
  place it is called from, and it goes and hides with its screen. Each of the five is a test that fails on the code before. The fault
  was seen on an Android emulator and, for the sheet and the menu, in UIKit's own window on a Mac. There the repair was checked as
  well. It was not looked at on the emulator yet, and nothing of this on a phone.
- A drawn sheet that is open when the phone goes dark stays at the height it was dragged to. Before, it could be drawn in one place
  and count the next drag from another.
- What leaves a list or a screen without a rebuild is seen to leave. Its view was taken out before the exit began. Under Reduce Motion
  it fades where it is.
- A page that grows out of a card is seen on Android while it grows, and a card that closes shows the picture it had and not a closer
  part of it. A quick drag of an enlarged picture is no tap any more.
- Time goes on while an app shows something that does not change. Its clock stood still whenever no frame was needed, so "just now"
  stayed "just now". In the background it still stands still.
- The layout gives back what the largest screen needed when memory is short and in the background.
- An app no longer ends when a row of a list is held while the tree is built again in a lower window.
- Fifteen faults an independent reader found are corrected, each with a test: rows that scrolled in during a drag were
  drawn 400 points beside their place for good, what was in a growing box lost its place or stayed distorted, a list
  that got shorter during a drag ended the app (`ReorderableList` takes keys), a zoomed picture vanished when the phone
  was turned, a long press threw a scrolled list back to the top after a change to dark, the fifth quarter turn sprang
  back, and zoom had no way in for a screen reader — it has "Zoom in" and "Zoom out" in the words of the app now.
  `docs/evidence/framework-10/motion-performance.md` says for each of them what it was seen on: a test, this Mac, the
  iPhone Simulator, or only a compiler.

### What it costs to write an app against Scion (`ai/SKILL.md`, `skills/`, `scion-cli`, `scion-core`, `scion-ui`)
- The one file a coding assistant reads first now holds what a task needs, instead of sending it to two more guides
  before the first screen. Over twenty tasks written against Scion, reading fell from 591,541 to 255,869 bytes and from
  193 to 81 files and answers, commands from 205 to 135, and failed builds from 14 to 2. The twenty tasks are Scion's
  own, not an outside benchmark, and what an assistant really spends in tokens or in money is **not measured**
  (`docs/evidence/framework-10/intelligence.md`).
- `scion add` and `scion plugin add` turn the module on in `Cargo.toml` as well, not only in `scion.toml`.
- Text typed into the box around a field reaches the field. The title of a product card is as high as a finger needs.

### OTA security (`scion-ota`, `scion-cli`)
- **Breaking**: patch manifests are format 2, and format 1 is refused. The signature now covers the app,
  the channel, the minimum native version, the payload size and an expiry date. Set `[app] bundle_id` and
  `[ota] min_native_version` in `scion.toml` and sign patches again.
- **Breaking**: `configure_patch` and `OtaManager::new` take the trusted keys and an `AppIdentity`, whose
  native version is the oldest patch the app refuses. Keys can be rotated and revoked.
- A patch is installed atomically, and the versions and the time a device has seen are kept across starts.
- The ABI fingerprint covers every tag of the network bridge.
- `docs/OTA_SECURITY.md` has the threats, the controls, the criteria with their tests, and what is not solved.

## [0.3.0] — 2026-12-09 — Open-Core Framework Freeze

The first open-core release: a frozen, audited, dual-licensed (`MIT OR Apache-2.0`) framework
surface that user apps (e.g. `scion-commerce`) build against as path/pinned dependencies.

### Core runtime & layout (`scion-core`, `scion-layout`)
- Flat `SlotMap<NodeId, UiNode>` arena, `Copy` `Signal<T>` with fine-grained dependency tracking,
  BLoC `Store<B>` / `Selector<T>` / `Effect`, seekable `VirtualClock`, and minimal-delta `MutationOp`
  frame diff queue.
- 120–200 FPS engine: `DirtyKind::PaintOnly` + `MutationOp::SetTransform` GPU fast path,
  velocity-retaining `SpringSpec`, `.on_pan` with deterministic axis lock, `.shared_element` hero
  transitions, `.keyboard_docked()`, `Shimmer`, `entrance_stagger`, haptics; 2.0 ms P99 frame budget gate.
- `Store::then_if(event, predicate, callback)` post-mutation conditional dispatch.
- Cross-platform layout-identity & accessibility engine (`audit_identity`): parity/spacing/alignment
  drift + `44×44` touch-target detection (`scion identity`).
- `Query<T>` declarative async data (`Idle/Loading/Ready/Stale/Error`, stale-while-revalidate).
- `MainThreadWaker` + `Effect::task` executor-agnostic async; `FocusManager` + keyboard avoidance;
  `FontAsset`/`register_font`; bounded LRU `ImageCache`; `Redacted<T>` secret masking; `tr!`/`LocaleStore`.

### Navigation (`scion-router`)
- `Router<R>` native stack/tabs/bottom-sheet router over `Store<RouterBloc<R>>`.
- `Router::gate(predicate_fn, fallback)` auth gate with primary-stack save/restore (`refresh_gate`, `is_gated`).
- Macro-free typed `DeepLinkTable` (`.link0/.link1/.link2` over `FromSegment` for `String`/`i64`/`u64`/`bool`).

### Platform & networking (`scion-platform`)
- OS-native `http::Api` (NSURLSession / HttpURLConnection — zero `rustls` bloat) with `HttpRequest`/
  `HttpResponse` builders and a deterministic `MockHttp`.
- Tier-A capability traits + mocks: `SecureStorage`, `Clipboard`, `Haptics`, `WebAuth`, `Location`,
  `CameraCapture`, `Biometrics`, `PushToken`, `DeepLinks`, `QrScanner`, `PhotoPicker`, `ShareSheet`.
- `storage::kv()` typed key-value + `storage::open_db` versioned WAL SQLite (feature `sqlite`).

### Native AI (`scion-ai`)
- Zero-bridge `LlmEngine` + `AiEffect::stream_chat` + `HybridRouterEngine` (Apple FM → local llama →
  remote) with `thinking_budget`, `CancelToken`, `ModelManager` (atomic SHA-256-verified GGUF),
  `DeviceMemoryGuard` quant/context sizing. Heavy backends (`local-llama`, `local-candle`) opt-in only.

### Plugins (`scion-plugin`)
- 150-plugin curated catalog (`plugins/catalog.toml`, 12 categories) with typed `PluginCatalog` search.
- Deterministic Tier A (pure-Rust `http::Api`) / Tier B (built-in OS framework bridge) / Tier C
  (external artifact manifest) crate generator with `MockPlugin` doubles.
- `scion plugin search | info | add` (wires `Cargo.toml`, `scion.toml`, `[ota.allowed_plugins]`).

### OTA & Web (`scion-ota`, `scion-wasm-abi`, `scion-web`)
- Ed25519 + SHA-256 + ABI-fingerprint-verified `.wasm` hotfixes in the `wasmi` pure interpreter;
  monotonic anti-downgrade; `OtaLimits` fuel/memory/op-cap sandbox with native AOT fallback.
- Browser/wasm preview bundles; release builds strip the `window.scionAgent` bridge.

### Security hardening
- MCP loopback lock + `SCION_MCP_TOKEN` bearer auth; HTTPS-only + SHA-256 + Ed25519 supply-chain
  artifacts; Zip-Slip-safe archive extraction; bounds-checked decoders with adversarial tests;
  `SCION008` forbids secrets in plaintext `storage::kv()`.

### Tooling (`scion-cli`)
- `scion new | doctor | check | docs | device | dev | mcp | verify | identity | ship | sdk | skills |
  plugin | cache | clean | go | gc`.
- **Fixed:** `scion new` emitted `scion-ui = "0.1"`, a crates.io requirement that can never resolve
  (Scion is not published to crates.io), so every fresh app failed `cargo check`. The scaffold now
  writes a **path dependency** on a local framework checkout, resolved in order from `--scion-path
  <dir>`, the `SCION_SRC` environment variable, then the checkout this `scion` binary was built from;
  a directory without `crates/scion-ui/Cargo.toml` is rejected with guidance, never emitted.
  Generated plugin crates mirror the same source.
- **Known limit:** the repository uses git's SHA-256 object format, and cargo (1.100, libgit2) cannot
  fetch SHA-256 repositories as git dependencies even with `net.git-fetch-with-cli` (it creates a
  SHA-1 clone database that cannot receive the objects). Scion therefore cannot yet be consumed via
  `git = "…"`; use a local checkout until the crates are published to crates.io.
- `scion check` guardrails `SCION001–SCION012` incl. anti-slop/DDD lints: `SCION009` no raw hex in
  UI, `SCION010` no float money / domain floats, `SCION011` 4-state `Query<T>` + pooled `LazyList`,
  `SCION012` pure `domain-*` crates.
- `scion verify` Universal Device Matrix audit (21 scenarios, light/dark, font scales, 44×44, overlap,
  truncation) + 42 parity cases + interaction + P99 frame-budget report.
- `scion go` live device preview (tokenized LAN QR + `adb reverse` / `iproxy` USB forwarding, no
  `.ipa`/`.apk` rebuild). `scion dev` / `scion verify` `--screen <route>` deep-launch.
- `scion docs --llms [--index | --topic <name>]` structured `llms.txt` (API/Rules/Parity/Migration topics).
- Progressive-disclosure agent skills (`scion-ui-craft`, `scion-rust-ddd`, `scion-ai-patterns`,
  `scion-ship-audit`, + React Native / Flutter migration) and a lean `<100`-line `AGENTS.md`
  (`scion skills list | install`, `scion new --with-skills`).
- Build acceleration: zero-bloat `[profile.*]`, `ScionCargoRunner` shared versioned
  `~/.scion/cache/target`, isolated `wasm-target`, `sccache`/`lld`/`mold` auto-detect,
  `scion cache status | prune` with an 8 GB LRU ceiling.
- `scion ship` pure-Rust iOS/Android signing, auto `PrivacyInfo.xcprivacy`, 16 KB Android ELF
  alignment, `[links]` → `CFBundleURLTypes` / `<intent-filter>`.

### Preventative hardening (layout/OS parity, native escape hatches, preflight, OTA parity, docs)
- Injectable `TextMeasurer` with an LRU glyph-run cache and Dynamic Type; `LayoutDirection::{Ltr,Rtl}`
  auto-resolves start/end margins/padding and horizontal `Row` direction.
- First-class accessibility: `SemanticsNode` + `SemanticsRole::{Button,TextInput,Heading,Image,List,Alert}`
  with label/hint/disabled mapped to `UIAccessibilityElement` / `AccessibilityNodeInfo`; `scion verify`
  flags interactive nodes missing an accessible label.
- `LifecycleEvent::{Foreground,Inactive,Background,LowMemory}` into `Store<B>` and serializable
  `StateSnapshot` persistence for clean recovery after OEM background termination.
- `PlatformView`/`NativeViewSlot` (any native view in taffy bounds with synced visibility/clipping/
  cleanup), sandboxed `WebView` (HTTPS-only allowlist + navigation events for OAuth/3DS2), multi-line
  `RichTextInput`, and cooperative nested `ScrollAxisLock`.
- `scion doctor` store-submission preflight (auto-run in `scion ship`): pure-Rust ELF64 `PT_LOAD`
  16 KB page-alignment verifier, `android:exported` + SDK-bounds manifest audit, iOS
  `PrivacyInfo.xcprivacy` / `MinimumOSVersion` / entitlements / Mach-O `LC_BUILD_VERSION` audit.
- `dual_target_parity` in `scion verify`: identical `ViewTree`/`RenderCommand` output from the native
  AOT `Store<B>` and the `wasm32` guest under `OtaManager` (`wasmi`), with `OtaLimits` headroom.
- Self-enforcing docs: `scion docs --write` regenerates `ARCHITECTURE.md` + `llms.txt` from live crate
  metadata, the `PluginCatalog`, and `SCION*` lint definitions; `SCION013` docs-sync drift guard under
  `scion check --strict` (cargo-check infra codes moved to `SCION014`/`SCION015`; `--strict` spans
  `SCION001–SCION015`).
### Staged release pipeline on a content-addressed native shell cache (`scion-cli`)
- `scion ship --stage dev|post-dev|production --platform ios|android`: each signed app shell is cached
  under `~/.scion/cache/ship/<stage>/<platform>/<native_fingerprint>/`. A cache **hit** swaps in the
  new `app.wasm` (and version), re-signs, and finishes in seconds with no Xcode or Gradle; a **miss**
  materializes an ephemeral Xcode project / Gradle wrapper inside the cache (never in the repo),
  builds, audits the result with `scion doctor`, and stores the shell. `--force-rebuild` bypasses it.
- `native_fingerprint` (SHA-256) covers `scion.toml` metadata/links/permissions, active Tier B/C plugin
  manifests + digests, native dependency versions from `Cargo.lock`, `PrivacyInfo.xcprivacy`, the
  signing identity — and the app's own Rust code unless `[ship] guest` declares it ships as `app.wasm`,
  so editing native code can never hit the cache and ship a stale binary.
- `scion ship --status [--json]` lists cached shells; `scion cache prune` evicts old ones, keeping the
  newest per stage/platform.
- `scion ota publish --stage post-dev|production --version <v> [--push]` signs an `opt-level = "z"`
  `.wasm` patch onto the stage's OTA channel with no Xcode/Gradle involvement.
- `scion open ios [--package <name>] [--no-open]` generates `.scion/ios/App.xcodeproj` — a thin host
  around `libscion_app.a` (built by `cargo rustc --crate-type staticlib` in a Run Script phase) — and
  opens it in Xcode. `.scion/*` is gitignored (except `.scion/plugins/`, which `Cargo.toml` depends
  on) and `scion check` skips `.scion/ios`.
- Re-signing preserves entitlements (the pure-Rust signer now embeds them too). Without Xcode + a team
  ID, or without Gradle, a miss falls back to Scion's own packager.

**Known limits in 0.3.0:** `xcodebuild archive` / `-exportArchive` with real App Store distribution
signing has not been exercised end-to-end — the generated project builds unsigned under Xcode 27.2,
while the Gradle `.aab`/`.apk` and ad-hoc `.ipa` paths ran for real. The runtime does not yet download
from an OTA channel; a stage carries only its channel name and URL.
### Security audit — adversarial pentest (failing-then-passing regression per finding)
Reference app `scion-commerce` (commerce logic, indirect prompt injection, secret redaction) —
4 confirmed findings fixed, 9 probes clean:
- **Stripe lost-reply double charge**: a payment whose gateway reply was lost could be re-submitted
  and charged twice; the `IdempotencyKey` is now honored across the lost-reply path.
- **Stale price on same-variant merge**: merging a cart line for an already-present variant kept
  the old unit price; totals now re-derive from the current catalog price.
- **Negative stored prices/totals accepted**: negative `Money` could enter via stored/offline
  catalog data and drive a negative charge; domain constructors now refuse negative minor units
  and the gateway refuses non-positive amounts.
- **Confirm-card spoofing via product name**: untrusted product text could impersonate the
  concierge confirmation card; the confirmation UI now renders only structured
  `ProposedToolAction` fields, never free text.

Framework trust boundaries — 16 confirmed findings fixed, 12 probes clean:
- **`wasmi` OTA sandbox** (`scion-ota`, `scion-wasm-abi`): host-import calls were unmetered
  (fuel-ceiling bypass via re-entrant `host_emit_effect`); the pending-effects queue was unbounded;
  a wasm table-cap bypass; an unbounded allocation decoding op batches (OOM); a NaN frame value
  aborted the host. All now bounded/validated, with native-AOT fallback instead of a hang or panic.
- **Plugin allowlist**: `[ota.allowed_plugins]` was not actually enforced on guest plugin calls — it
  now refuses any plugin/method outside the allowlist.
- **Anti-downgrade persistence** (`OtaManager`): a torn version-marker write, an unpersisted
  installed version, and SemVer misordering each allowed a validly-signed older patch to replay;
  plus a torn quarantine-list write. Persistence is now atomic and comparison is strict SemVer.
- **Quarantined FFI**: negative JNI buffer indices in the Android packed-array codec and an
  unbounded JNI string cache; both bounds-checked/capped.
- **Path traversal & archive escape**: model-name path traversal in the `scion-ai` model manager,
  a symlink-chain escape during archive extraction, and plugin cache-path traversal — all rejected
  before any write under `~/.scion/cache/`.
- **Dev server**: `scion web dev` invoked a Python helper vulnerable to module-import hijack from the
  working directory; it now runs isolated (`python3 -I`), bound to loopback only.
### Flagship UI polish (M1 beautification branch)
- iOS capsule controls, press states, synchronized haptics, SF Symbol icons (`scion-ui/icon.rs`),
  and card shadows (shadow-casting cards are never clipped; embedded `PlatformView`/`WebView`
  content always is).
- Responsive `ZStack` fill + editorial storefront motion; hidden nodes become `display:none` so
  filtered grid tiles / hidden screens leave the layout flow.
- Scroll fidelity: horizontal scroll tracks hidden; strict 1D scroll-axis lock — a scroller's
  content never exceeds its bounds on the locked axis (axis-aware clamp) with
  `directionalLockEnabled`, composed with RTL right-edge content anchoring.
### Measured benchmarks (hello-lippie reference app, `main` @ `1690a92`)
- `scion verify` P99 frame compute (layout + diff, 100 frames): **0.262 ms** against a 2.0 ms budget
  (21/21 device-matrix scenarios, 0 violations; 42/42 parity cases).
- Release artifact sizes (`[profile.release]`: `opt-level = "z"`, thin LTO, 1 codegen unit, stripped):
  - browser / OTA guest `app.wasm`: **536,754 B raw / 191,138 B gzip** (0.51 MiB / 0.18 MiB)
  - iOS (`aarch64-apple-ios-sim`) release binary: **1,125,536 B** (1.07 MiB)
  - Android (`aarch64-linux-android`) release `libhello_lippie.so`: **1,010,032 B** (0.96 MiB)

  Native figures are the bare binaries before `.ipa` / `.apk` packaging; all land well under the
  sub-2 MB release target.

### Verification
- Every release passes: `cargo clippy --workspace --all-targets --no-deps -- -D warnings` (0),
  `cargo nextest run --workspace` (green), `scion check --strict` (0 diagnostics), `scion verify`
  (`passed`, P99 < 2.0 ms), `scion doctor` (PASS).

[0.3.0]: https://github.com/H4D3ZS/scion/releases/tag/v0.3.0
