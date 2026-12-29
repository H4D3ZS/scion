# What the owner's ruling blocks, and what would lift each block

W24, 2026-12-29. Code read at `dd78a10`. Companions: [W21's licence matrix](../phonycode/APPLE_SDK_AND_LICENSE_BOUNDARY_MATRIX.md), whose seven questions (§6) this answers one by one;
[REMOTE_MACOS_BUILD_PROVIDER_CONTRACT.md](REMOTE_MACOS_BUILD_PROVIDER_CONTRACT.md) ("the contract"); [APP_STORE_CONNECT_FROM_WINDOWS.md](APP_STORE_CONNECT_FROM_WINDOWS.md).

> **This is an engineer's reading, not legal advice.** I read Apple's published agreements and quote them exactly. What they mean for this project, in this owner's country, is for a qualified lawyer or for Apple to say.
> "Supportable" below means *I found text that seems to allow it and none that forbids it*. It is a proposal to put before the lawyer, not a conclusion.

## The ruling

Owner, 29 December 2026: **"Apple SDK installation, linking on non-Apple hardware and virtual iOS execution are blocked pending qualified legal review"**, and no prohibited workflow may be built or distributed on the assumption that the user brings the SDK
([report](../../../../SCION_FRAMEWORK_08_4_COMPLETION_REPORT.md)). Allowed: work without the SDK, remote macOS providers, secure transfer, contracts and mock tests.

The ruling names three acts. W21's seven questions are not all about those three:

| # | Question, shortened | Status under the ruling |
|---|---|---|
| 1 | Ship or document iOS linking on a non-Apple computer? | **blocked** |
| 2 | Keep the public text that describes it? | not a legal question. **Correct it now**; half is done |
| 3 | A default image with Xcode inside, for `--cloud`? | **blocked** as a default |
| 4 | Sign on a PC, with a provisioning profile? | **blocked**. Holding a signed `.ipa` there is a separate, easier question |
| 5 | Distribute a prebuilt Swift bridge as a Library? | not one of the three acts. **Hold it**; nothing needs it |
| 6a | Use one's own Mac over SSH? | **supportable** |
| 6b | Use a leased Mac, or a shared runner? | leased alone: supportable. Shared: **blocked** for signing and upload |
| 7 | Hand-written stub libraries? | **blocked** |
| 8 | Virtual iOS. Not in W21's list; the ruling names it | **blocked** |

A block means: the operation answers **blocked**, gives the reason and names the alternative. **There is no override flag.**

## New in this reading

W21 searched the agreements for certain terms. I read the clauses around them. Six things change or sharpen the picture:

1. **The bar on non-Apple computers has no exception for written permission.** Xcode §2.7 adds "unless otherwise expressly permitted in writing by Apple" to the sentences on networks and on hosting. The first sentence, on installing, using or running on "any non-Apple-branded computer", has no such words.
   So a letter saying "fine" may not be enough. It would take an amendment or a separate agreement.
2. **The Program agreement counts provisioning profiles as "Apple Software"** (§1). The right to install Apple Software covers "Apple-branded products owned or controlled by You" (§2.1(a)), and it may not be "upload[ed] to or host[ed] on any website or server" (§2.6). That strengthens the strict reading of question 4,
   and touches profiles kept in the secret store of a CI service.
3. **Service providers may help, and may not submit** (§2.9). They may not receive distribution certificates (§5.1(d)). This decides 6b.
4. **The agreement foresees a developer's own build server** (§2.1), which supports 6a.
5. **The macOS licence bars virtual iOS on Macs too**, as far as macOS is what runs it: "you may not use the Apple Software to run any Apple operating system software, including iOS … in virtual operating system environments on Mac Computer(s)" (§2.B). Question 8 is therefore not only about PCs.
6. **Apple's own tools contradict the strictest readings.** Transporter for Windows takes a signed `.ipa`. The API returns certificates and profiles to whoever holds a key, and names no host. A lawyer should see these facts beside the clauses.

## One by one

### 1. Linking for iOS on a non-Apple computer

**Ruling: blocked.** Neither shipped nor documented, whoever supplies the SDK.

- **Clauses:** Xcode preamble, §2.2.A, §2.5, §2.7; Program §2.6. Two of them add "or to enable others to do so".
- **Supportable alternative:** the PC checks, tests and previews. A Mac compiles or at least links (contract §3). `rustc` can make the static library on the PC without Apple files, for development builds.
- **To lift it, a review would need:**
  1. an amendment or separate agreement signed by Apple that names non-Apple hardware, linking against the SDK's `.tbd` files, and the right to provide a tool that does so; or
  2. a lawyer's written opinion that a clause is unenforceable or does not apply, naming the country, the agreement versions, and both the user's position and Scion's;
  3. the exact file list a link reads, so the opinion is about facts: stub libraries only, or headers and Swift interfaces too;
  4. which agreements Scion's authors have accepted, and when.
- **Not evidence:** that xtool, xcross or others do it.

### 2. Text and code that still offer it

**Ruling: correct now.** `docs/IOS_DEPLOY.md:5` no longer claims Windows and Linux (`f340762`). Found at `dd78a10`:

| Where | What it still does |
|---|---|
| `docs/IOS_DEPLOY.md:152-164` | the heading "Import an External `iPhoneOS.sdk` (Windows / Linux / macOS)", with commands |
| `docs/IOS_DEPLOY.md:142-150`, `:166-207` | describes `vphone` on Windows and Linux, with commands |
| `crates/scion-ios-deploy/src/phonycode.rs:107-110` | on any host but macOS, the SDK link mode **turns itself on** |
| `phonycode.rs:264`, `scion sdk import-ios` | no check of the host in the function or the command |
| `scion phonycode doctor` | on Windows and Linux, prints how to complete the setup (`docs/IOS_DEPLOY.md:164`) |

- **Alternative:** off a Mac, each answers **blocked**, code `sdk-host-not-permitted`, and points to the provider. The text says the same. This belongs to A15 and the coordinator; I may only write here.
- **To lift it:** nothing separate. It follows question 1.

### 3. The default image with Xcode inside

**Ruling: blocked as a default.** W21 left the facts open. Today:

- Its project says the images have "`Xcode N` … pre-installed". The registry serves `macos-sequoia-xcode:latest` to anyone, uploaded 5 September 2026, about 68 GB compressed. Tags run to `26.6`.
- The project's MIT licence covers its templates and scripts. It cannot license Xcode or macOS. I found no statement of permission from Apple, and did not ask.
- **Clauses:** Xcode §2.7 and Program §2.6: not to "upload to or host on any website or server, sell, redistribute", "or to enable others to do so".
- Running a virtual Mac is a different matter, and allowed: up to two, on one's own Mac, for development and testing (macOS §2.B(iii)).
- `tart` is under the Functional Source License 1.1. It permits "internal use" and forbids a competing product or service. Starting it on a developer's Mac fits; a hosted Scion service might not.
- **Supportable alternative:** no default. `--tart-image` becomes required, and the guide shows how to make an image from the developer's own macOS and Xcode download. The name in `cli/ship.rs:401` goes.
- **To lift it:** Apple's written permission to that publisher, or a public Apple page that allows such images; and an opinion that naming it as a default is not "enabling".

### 4. Signing on a PC

**Ruling: blocked.** Sign on the Mac.

- **For the strict reading:** Program §1 (profiles are Apple Software), §2.1(a), §2.6 (profiles "on or in connection with devices other than Apple-branded products").
- **For the open reading:** the signed app goes to an iPhone, which is an Apple-branded product. §5.1(f), on what certificates may be used for, names purposes and no computer. The two facts in point 6 above.
- **Two smaller questions, more easily answered:**
  - *Receiving a signed `.ipa` on a PC, with a profile inside.* Transporter for Windows needs exactly that. I treat it as supportable.
  - *Installing it on an iPhone from a PC.* W22's subject. The profile ends up on an Apple device.
- **Supportable alternative:** `scion-sign` on the Mac (contract §4), or a cloud-managed certificate, where no computer of the developer holds the key.
- **To lift it, a review would need:** Apple's answer in writing to one sentence, *"May a member use `codesign`-compatible software on a non-Apple computer to sign their own iOS app with their own certificate and profile?"*; the list of what the signer reads and writes
  (certificate, private key, profile, entitlements; no SDK, no Apple program); and the source of `scion-codesign`, which shows that no Apple code runs.
- **Even if lifted,** the owner's rule that keys are never on the PC still stands. This question is then only about people who choose otherwise.

### 5. A prebuilt Swift bridge

**Not one of the three acts. Hold it, because nothing needs it.**

- **For:** Program §7.5 lets members develop and distribute Libraries made with the SDK, "solely for use with an Apple-branded product", and overrides the Xcode agreement on this. The definition fits: "a code module that cannot be installed or executed separately from an Application" (§1).
- **Duties:** a current membership; compliance with the documentation; stopping distribution if Apple says so.
- **What it does not give:** the right to link it on a PC. That is question 1.
- **Supportable alternative:** ship the Swift **source** in the framework crate. The developer's Mac or provider compiles it. Nothing built with the SDK is distributed.
- **To lift it, a review would need:** proof that the publisher is a member; the archive's contents, with any code that Apple's interfaces mark for copying into the caller **[general knowledge: Swift's `@inlinable`]**; and the licence it would carry.

### 6a. One's own Mac, over SSH

**Supportable, and in scope of the ruling.**

- **For:** Xcode §2.2.A allows use on computers "owned or controlled by You" by "You or Your Authorized Developers". Program §2.1 foresees a member's own build server, under "Your own Apple Account or other authentication credentials".
- **The clause to respect:** the software must not be "made available over a network where they could be run or used by multiple computers at the same time" (Xcode §2.7).
- **How the contract respects it:** Xcode runs on the Mac. The PC sends a job and receives a result; it has no shell, no shared folder of Xcode, and no remote call to its programs. One job at a time.
- **A review should still confirm:** whether a *team* sharing one Mac, one job after another, is inside the clause. I read it so, since each job runs on that one Mac. For macOS itself, §2.B(ii) allows several people on one shared Mac in a company or school.

### 6b. Someone else's Mac

| | Whole Mac, leased | Shared runner |
|---|---|---|
| Status | supportable | build and test: supportable **if** the operator's terms allow. Distribution signing, upload, TestFlight: **blocked** |
| Text | macOS §3.A: purpose limited to "Permitted Developer Services", which are "continuous integration services, including but not limited to … building software from source, automated testing"; 24 hours or more; "sole and exclusive use and control"; the end user accepts Xcode's terms | Program §2.9, §5.1(b), §5.1(d) |
| The operator must also | notify Apple before leasing | have a written agreement with the developer, "at least as restrictive" (§2.9) |
| Alternative | — | build unsigned there, then sign and upload on one's own Mac; or Xcode Cloud |

**To lift the block on shared runners:** the operator's written statement of its arrangement with Apple; an opinion on whether a machine that only runs the developer's own script makes its owner a "Service Provider"; and whether an App Store Connect key in the operator's secret store counts as "providing" it.
The usual CI recipes suggest that many developers assume so. That assumption is not evidence.

**Scion offers no such service itself** (contract §2). Nothing here changes that.

### 7. Hand-written stub libraries

**Ruling: blocked**, as linking on non-Apple hardware. W21 did not propose them and nor do I.

- **Why it is not a way round:** the aim is to do on a PC what question 1 blocks. Even if a stub contains nothing of Apple's, the wish to avoid the agreement is what a reviewer will see first, and the restriction on reverse engineering (Xcode §2.7) depends on how the names were found.
- **Supportable alternative:** none is needed. The Mac links.
- **To lift it, a review would need:** a written account of how each name would be obtained, by someone who never opened the SDK's files; whether anything besides names is copied; an opinion on the "Apple SDKs" definition, which covers "header files, APIs, libraries"; and an answer to question 1.
- There is a technical reason too: such an app has no true SDK version in it, and Apple's rules require one.

### 8. Virtual iOS

**Ruling: blocked**, for running it and for shipping what makes it run.

- **Clauses:** Program §2.6: not "to install, use or run iOS … on or in connection with devices other than Apple-branded products, or to enable others to do so". macOS §2.B, quoted above, on Macs.
- **In Scion today:** a client for an external `vphone` exists (`crates/scion-ios-deploy/src/vphone.rs`) and is documented with commands. It contains no firmware. Whether a client alone "enables others" is part of the question.
- **Supportable alternatives:** headless `scion verify` on any host; the web preview; Apple's Simulator on the provider Mac; a real iPhone. For the provider interface itself, a **mock** target, which the ruling allows.
- **To lift it, a review would need:** Apple's written permission, or an opinion that covers the firmware's own licence, §2.6, macOS §2.B, and how the firmware is obtained and changed; and a separate answer for a client that only talks to a program the user installed. **Security research has its own rules in some countries. An opinion for a researcher is not one for a developer tool.**
- W23 owns the interface. Until then its provider answers **blocked**, never *unsupported*: the obstacle is permission.

## What every review needs

| Item | Have it? |
|---|---|
| The agreements, in the exact versions read | yes, below |
| Which of them the owner has accepted, as person or organisation, and in which country | **no.** Only the owner knows |
| Who publishes Scion, under what licence, to whom | partly: the repository |
| For each question, what the program reads, writes and runs, by file name | partly: W21's contract. The link's file list was never recorded |
| What Scion's documents tell users to do | question 2 |
| Apple's answers | none. **No one has asked** |

**Where to ask.** For leased Macs, the licence itself gives an address: [developer.apple.com/contact/macos-license](https://developer.apple.com/contact/macos-license/). For the rest, Apple Developer support, from the Account Holder's account. **I sent nothing.** Contacting Apple is the owner's decision, and worth a word with the lawyer first,
because a question also states what one is doing.

## Lifting a block

1. The owner records the decision with the document behind it, its date, the agreement versions, the countries, and exactly which act it covers. A16's signed approval fits.
2. One row in a table in Scion changes, in a reviewed commit that names the decision. **Not an environment variable, not a flag**, and never a user's statement that they have permission.
3. **It lapses when an agreement changes.** Apple revised the Xcode agreement in January and in June 2026. Compare the digest or the version code. A new version puts the row back to *blocked pending review*.
4. Lifting one does not lift another. Permission to link says nothing about signing.

## Versions read

| Agreement | Version | SHA-256 of the file, 29 December 2026 |
|---|---|---|
| [Xcode and Apple SDKs Agreement](https://www.apple.com/legal/sla/docs/xcode.pdf) | EA2002 | `5e6bd16bcba3dd591bde1c57f7c6f19f08a194c84cdc54485c4660f90e2a26ec` |
| [Apple Developer Program License Agreement](https://developer.apple.com/support/downloads/terms/apple-developer-program/Apple-Developer-Program-License-Agreement-English.pdf) | LYL262 | `645a93a63d0066e9c175f7f517f7675b7afab9630179b553a3fbbc0154eed3be` |
| [macOS Tahoe licence](https://www.apple.com/legal/sla/docs/macOSTahoe.pdf) | EA1955 | `ba07dc414fc4fee67d0c973e0072dfdd65e1dc06cc8d04b641678e6dfd0faf2e` |

Read clause by clause: the Xcode agreement's §2.1 to §2.8; the macOS licence's §2.B and §3; the Program agreement's §2.1 to §2.9, §5, §6, §7 and §3.3.8.A. The definitions were read where they matter here, and the rest was searched. **Its schedules, its EU and other regional addenda, and the App Store Review Guidelines were not read for this.** Regional terms may differ.

Other sources: [Tart's licence](https://github.com/cirruslabs/tart/blob/main/LICENSE) and [image templates](https://github.com/cirruslabs/macos-image-templates), with the registry's own manifest and tag list; [Transporter User Guide](https://help.apple.com/itc/transporteruserguide/en.lproj/static.html).
