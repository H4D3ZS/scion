# Apple SDK and licence boundaries

W21, 2026-12-29. **This is an engineer's reading, not legal advice.** Quotations are exact; what follows from them needs a lawyer or Apple.
Labels as in [audit.md](audit.md).

## 1. What Apple's agreements say

I searched the texts themselves, not summaries of them.

| Agreement | Version read | Where |
|---|---|---|
| Xcode and Apple SDKs Agreement, installed | EA1990, 21 January 2026 | inside Xcode 26.3 on this Mac |
| The same, as published today | EA2002, 8 June 2026 | [apple.com/legal/sla/docs/xcode.pdf](https://www.apple.com/legal/sla/docs/xcode.pdf) |
| Apple Developer Program License Agreement (PLA) | LYL262, 29 October 2026 | [developer.apple.com](https://developer.apple.com/support/downloads/terms/apple-developer-program/Apple-Developer-Program-License-Agreement-English.pdf) |

"Apple Software" in the first includes the Apple SDKs, and "Apple SDKs" includes "header files, APIs, libraries" (§1).

| Clause | Text | What it touches here |
|---|---|---|
| Xcode, preamble | "AUTHORIZED ONLY FOR EXECUTION ON AN APPLE-BRANDED PRODUCT RUNNING MACOS" | Windows, Linux, WSL |
| Xcode §2.2.A | install copies "on Apple-branded computers that are owned or controlled by You" | where the SDK may live |
| Xcode §2.5 | "You are expressly prohibited from separately using the Apple SDKs or attempting to run any part of the Apple Software on non-Apple-branded hardware" | taking the SDK out of Xcode |
| Xcode §2.7 | not to "install, use or run the Apple Software … on any non-Apple-branded computer or device, **or to enable others to do so**" | the developer, and a tool that helps them |
| Xcode §2.7 | not to be "made available over a network where they could be run or used by multiple computers at the same time" | shared build Macs |
| Xcode §2.7 | not to "upload to or host on any website or server, sell, redistribute" | SDK mirrors, images with Xcode inside |
| PLA §2.6 | "not to install, use or run the Apple SDKs on any non-Apple-branded computer" | the same, for paying members |
| PLA §2.6 | "not to install, use or run iOS … and Provisioning Profiles on or in connection with devices other than Apple-branded products, or to enable others to do so" | virtual iPhones. Perhaps profiles handled on a PC |
| PLA §7.5 | members "may develop Libraries for iOS … using the applicable Apple SDKs", for Apple-branded products | prebuilt bridge archives |

**What follows, in my reading.** An iOS link on a Windows PC uses the SDK's stub libraries on a non-Apple computer. That is excluded by several of these clauses,
whoever supplied the SDK and however lawfully they got it. "Unless otherwise expressly permitted in writing by Apple" qualifies some clauses, so written permission
is the route. The restriction on *enabling others* applies to Scion's authors if they accepted either agreement, and shipping iOS apps requires that.

`objc2`, the crate family Scion builds on, tells its readers the same: review "the sections regarding required use on Apple-branded computers"
([cross-compiling](https://docs.rs/objc2/latest/objc2/topics/cross_compiling/index.html)).

**That others do it is not permission.** xtool and xcross both take a developer's `Xcode.xip` and unpack it on Linux or Windows.

## 2. Who may distribute what

| Item | Scion / PhonyCode may ship it | The developer supplies it | On a Windows PC |
|---|---|---|---|
| Apple SDK, headers, `.tbd` stubs, `.swiftinterface` | **never** | from Apple, inside Xcode | **excluded** by the clauses above |
| A digest and version of an SDK | yes: numbers, no content | | fine to read and compare |
| Apple's `libclang_rt.ios.a` | **never**: part of Xcode's tools | with Xcode | excluded |
| `actool`, `xcodebuild`, `altool` | **never** | with Xcode | excluded, and they do not run there |
| Developer Disk Image, iOS firmware, IPSW | **never** | through Apple's tools | not assessed for the disk image: W22, W24. Firmware: excluded by PLA §2.6 for a non-Apple device |
| Signing key, `.p12`, profile, `.p8`, passwords | **never**, and never in a receipt | the developer | see §6, question 4 |
| Swift code or an archive **Scion wrote**, built on a Mac | yes, for iOS use (PLA §7.5, needs membership) | | may be stored there; linking it is the excluded step |
| LLVM `clang`, `lld`; Rust's `rust-lld` | yes, with their licence | or installed by the developer | fine |
| `scion-codesign` | yes, under MPL-2.0 | | fine |
| Apple's public certificates in `scion-codesign/src/apple-certs` | carried over from upstream unchanged | | fine to read; terms of redistribution **not checked** |
| `objc2-*` bindings | from crates.io, Zlib / Apache-2.0 / MIT | | fine to compile. Generated from Apple's headers by their authors; what that implies was **not assessed** |
| Compiled Rust objects for `aarch64-apple-ios` | yes | | fine: made without the SDK (contract §5) |

## 3. What each licence asks

| Software | Licence | Use here | Duty |
|---|---|---|---|
| Xcode, Apple SDKs | Apple's agreement | on an Apple computer only | §1 |
| `scion-codesign`, from `apple-codesign` 0.29.0 | MPL-2.0 | linked into `scion` | Publish the source of these files with changes, and tell recipients where it is (§3.1, §3.2). Keep notices (§3.4). It covers its files, not the program around them (§3.3) |
| LLVM, `lld`, `clang` | Apache-2.0 with LLVM exceptions | run as programs | If redistributed: include the licence, keep notices, mark changed files. The exception frees compiled output from these duties |
| Rust, Cargo | MIT or Apache-2.0 | run as programs | Notice, if redistributed. `rust-lld` carries LLVM's terms |
| `idevice` 0.1.68 | MIT | linked | Notice |
| xtool 1.27.0 | MIT | **read only** | None unless code is copied. Its parts differ: `unxip` is LGPL-3.0, `libimobiledevice` LGPL-2.1 |
| xcross 2.2.0 | **AGPL-3.0** | **read only** | Do not copy, port or link. Describe behaviour from its manual, not its source |
| Tart | Functional Source License 1.1 | started by `--cloud` | Not open source for the first two years **[general knowledge]**. Terms not reviewed for Scion's use |

For the MPL, the pieces are in place: licence kept, changes listed, notice in the root `README.md:174`. Whether the source is public was not checked. Check again before a binary `scion` is published, and
if the crate moves to another repository.

## 4. Where process separation does not help

| Design | What separation changes | What it does **not** change |
|---|---|---|
| PhonyCode as a separate program | MPL and Apache duties sit with that program | Whether the SDK may be on that computer. The clause is about hardware, not address space |
| A separate repository or owner | who publishes | "or to enable others to do so" |
| "Scion only stores a path" (`docs/IOS_DEPLOY.md:148`) | no redistribution by Scion | use of the SDK on the wrong computer |
| WSL, Docker or Hyper-V on the PC | the operating system | it is still a non-Apple computer |
| macOS in a virtual machine on a PC | nothing | also excluded by the macOS licence |
| Calling AGPL code as a program | may avoid a combined work; a lawyer's question | the duty to offer its source if it is shipped along |
| A Mac that builds, a PC that asks | **the SDK stays on an Apple computer** | the network clause, ownership, and lease terms still apply |

Only the last row removes the central problem. It is why the contract puts the link on a Mac.

## 5. What xtool relies on that Scion must not

Read in its own documentation and source; it is honest about each.

| xtool | Why not |
|---|---|
| Unpacks `Xcode.xip` on Linux or WSL (`SDKBuilder.swift`; its "slim" mode keeps selected files, "normal" a whole `Contents/Developer`) | §1. Also "copy only the entire package" (Xcode §2.5) |
| Password sign-in with any Apple ID, which "uses private APIs"; it advises "a throwaway Apple ID" | Private endpoints and account risk. Already excluded in `docs/IOS_DEPLOY.md:11-13` |
| Machine attestation from a third party's server by default (`OmnisetteADIProvider.swift`: `mac-ani.jkcoxson.com`) | It presents the computer as a Mac. That is the spoofing the addendum forbids |
| `swift-rcodesign`, `libimobiledevice` | nothing wrong. Scion has its own equivalents |

Its **API key** sign-in uses Apple's public App Store Connect API and is a sound model. So are its version stamp on the unpacked SDK, and its plain list of what the user must bring.

## 6. Questions for the owner, and for counsel or Apple

1. **May Scion ship or document linking for iOS on a non-Apple computer?** I recommend **no**, until Apple agrees in writing. If no: `import-ios` answers *blocked* off a Mac.
2. Should the current text of `docs/IOS_DEPLOY.md` (`:5`, `:144-164`) stay public in the meantime? I recommend changing it now.
3. Is the default image of `scion ship --cloud`, `ghcr.io/cirruslabs/macos-sequoia-xcode:latest` (`cli/ship.rs:401`), acceptable? By its name it holds Xcode, hosted by a third party, and
   §2.7 speaks of hosting. The licence of that image was not found or checked. W24's question.
4. Does "Provisioning Profiles on or in connection with devices other than Apple-branded products" reach **signing** on a PC, when the app goes to an iPhone? The text can be read both ways.
   Until answered, sign on the Mac.
5. Does a prebuilt Swift bridge, compiled from Scion's source against Apple's interfaces, count as a Library under PLA §7.5? It looks so. Needed before A10's route C.
6. For a Mac used from a PC: is one developer's own Mac over SSH within the network clause? For rented Macs, the macOS licence (EA1955) allows leasing for "Permitted Developer Services", which it defines as
   continuous integration, with a 24-hour minimum and sole control by the lessee (§3).
7. Hand-written stub libraries, to link without Apple's files, are sometimes suggested. **I do not propose them.** Whether they avoid the terms is exactly the sort of question to ask before writing any.

## 7. Uploading from Windows

Apple supports part of this officially, which the brief did not mention.

| Route | On Windows | Catch |
|---|---|---|
| Transporter, command line | **[Apple]** "Microsoft Windows 11 or later (64-bit)". Uploads `.ipa` | On Windows and Linux it requires `-assetDescription`: an `AppStoreInfo.plist` "exported from Xcode" |
| App Store Connect API, build uploads | HTTPS, any host. File kinds `ASSET`, `ASSET_DESCRIPTION`, `ASSET_SPI` | Whether an upload without the description passes was **not assessed** |
| `altool` | no | part of Xcode |

Neither makes a PC-linked app acceptable. **[Apple]** Since 28 April 2026 apps "must be built with Xcode 26 or later using an SDK for iOS 26". From April 2027 they
"must be built with the iOS & iPadOS 27 SDK or later, and target iOS 15 or later" ([Submitting](https://developer.apple.com/app-store/submitting/)). Scion's floor of 15.0 meets the second. Xcode 26.3, installed here, will not meet the first.

## Sources

- The three agreements above; [macOS licence](https://www.apple.com/legal/sla/docs/macOSTahoe.pdf). MPL-2.0 text: `crates/scion-codesign/LICENSE`. LLVM: `LICENSE.TXT` at `llvmorg-22.1.8`.
- **[Apple]** [Transporter User Guide](https://help.apple.com/itc/transporteruserguide/en.lproj/static.html) 4.2, [Build uploads](https://developer.apple.com/documentation/appstoreconnectapi/build-uploads), [Upcoming requirements](https://developer.apple.com/news/upcoming-requirements/).
- [xtool](https://github.com/xtool-org/xtool): `LICENSE.md`, `Installation-Linux.md`, `SDKBuilder.swift`, `OmnisetteADIProvider.swift`, on 29 December 2026. [xcross](https://github.com/arxdeus/xcross/tree/v2.2.0): `README.md`, `LICENSE`.

**Not done:** the agreements were searched for the terms above, not read clause by clause. Local law can limit or widen any of this. Terms change; the digest of the installed licence is in the contract's SDK pin so that a change is seen.
