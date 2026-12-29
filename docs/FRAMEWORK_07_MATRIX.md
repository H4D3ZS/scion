# Framework completion matrix (SCION-FRAMEWORK-07)

State of the framework at `b051007`, 2026-12-28, before any framework-07 work. Five read-only audits
read the source; nothing was built or run for them. Lines marked **checked** were confirmed a second
time in the code. Everything else is one reading and is confirmed when it is worked on.

Rows marked **done** were worked on since that audit and are carried by committed code and tests
(`6831636` typography, surfaces and symbols; `744dac0` native controls; the accessibility tree;
`566a343` router host; `a1d3cef` the P2 kit). Nothing here has been seen on a physical phone, so
every device row stands unchanged.

Status words: **implemented**, **partial**, **missing**, **defective** (exists, but does the wrong
thing), **unverified** (exists, never exercised where it matters).

## Capabilities

| Area | Status | What holds it back |
|---|---|---|
| Arena, signals, mutation queue | implemented | every flush walks the whole tree |
| Layout engine (taffy) | implemented | a colour change also runs layout; sync visits every node |
| iOS host | implemented | tap targets are never released (**checked**); a full flush every vsync while a task waits (**checked**) |
| Android host | partial | no physical phone has ever run it |
| Web host | partial | preview surface; symbols land, glass and sheets do not |
| Typography | partial | roles, weights and line height in the app API; no tracking, alignment or line limit on the wire |
| Custom fonts | **done** | a registered family is both drawn and measured on iOS and Android |
| Shadows | **done** | `SetSurface` carries one shadow per view on both hosts |
| Gradients | **done** | kept as style in `SurfaceStyle`, any stops, at an angle |
| Corner radius | **done** | `Corners` is a set, so a bubble can drop one corner |
| Glass and blur | partial | iOS only |
| Icons | **done** | system symbols on iOS, Android and web |
| Buttons | **done** | sizes, loading and a disabled look |
| Selection controls | **done** | native switch, and checked/selected/value announced |
| Slider, spinner, time picker, month calendar | **done** | native slider and spinner; drawn pickers |
| Forms and validation | implemented | a field shows its error border; search is its own bar |
| Navigation chrome | **done** | large title and a back chevron |
| Sheets | **done** | detents a finger can drag between |
| Lists and grids | **done** | rows of differing height, sections and an endless tail |
| Carousel | **done** | snaps on all three hosts; dots follow the page |
| Charts | **done** | sparkline, ring, bar, line and donut |
| Skeleton, toast, badges, avatars, empty states | **done** | the toast queue has a timer |
| Themes, light and dark | **done** | `Theme::watch` follows the OS switch while the app runs |
| Responsive layout | implemented | |
| Accessibility | **done** | state (checked/selected/expanded/value) and tree (group, modal, hidden) |
| Motion engine (springs, decay, pan, scroll, FLIP) | implemented | |
| Sequences, stagger, timing curves | **done** | `scion_ui::motion`: animate, sequence, parallel, stagger |
| Keyframes | **done** | `keyframes` with a `PlayHandle` |
| Pinch | missing | |
| One owner per animated property | **done** | the engine takes the property; a later writer must cancel |
| Shared elements | partial | iOS and Android only |
| Push/pop transitions, interactive back | **done** | `RouterHost` mounts screens; the stack back is interactive |
| Router auth gate | **done** | the gate covers every tab |
| Reduced motion | **done** | hero and parallax honour it on iOS too |
| Native SDK (20 modules) | implemented | several unverified on a phone; push has no remote delivery on Android |
| `scion new`, `dev`, `deploy` | **done** | a standalone Android app packages without Gradle |
| `scion ship` | partial | app `assets/` are left out; no Android icon |
| Compose, Semantic Compose | partial | 14 node kinds; no images, long lists or navigation |
| Knowledge, storage guard, build cache | implemented | |
| Performance tools | **done (host)** | percentiles, motion-step, state/layout apart, touch-to-frame, CPU, startup, memory growth; 8 scenarios incl. scroll-with-motion and navigation churn; CPU and thermal are device-only, soak runs are P4 |
| Physical iPhone (XR, 60 Hz) | partial | one session, 2026-12-11; code has changed since |
| Physical Android, any 120 Hz panel | unverified | no evidence at all |
| Store signing and distribution | unverified | **production readiness stays no-go** |

## Order of work

Ranked by how much each limits a premium app, then by what other work needs it.

1. ~~**Correctness defects that are small**: auth gate, chip contrast, handler leak, needless
   flushes.~~ Done except the idle flush, which waits on the counters in 5.
2. ~~**Visual foundation on both platforms**: font measurement, text metrics, shadows, corner radii,
   gradients as style, icons on Android.~~ Done; text metrics stop at line height.
3. ~~**Components**: button states, slider, spinner, calendar, charts, carousel, search, large title,
   draggable sheet, timed toast.~~ Done.
4. ~~**Motion**: public timing, sequence and stagger; keyframes; one owner per property; cancelled
   gestures; velocity across an interrupted FLIP.~~ Done; pinch is still missing.
5. **List and flush cost**: counters first, then rows that move without layout. ← next
6. **Developer experience**: ~~Android packaging for new apps~~, assets in `ship`, ~~screen host for
   the router~~, whole-screen templates.
7. **Showcase app**, then the first 24-hour reference app.
8. **Compose coverage** for the finished components.
9. **Device acceptance**.

## What the competitors teach

Sources and dates are in the research record. No comparable cross-framework benchmark was found, so
none of this ranks anyone by speed.

| Decision | Reason |
|---|---|
| Adopt springs given as duration and bounce, keeping velocity when retargeted | SwiftUI and Material 3 Expressive both settled on this |
| Adopt separate springs for movement and for colour or opacity | overshoot suits position, not alpha |
| Adopt previews without a device | shortest loop for people and agents |
| Improve on shared elements across sheets and dialogs | Compose cannot cross a view boundary |
| Improve on agent control with the seekable clock | no other tool list examined had one |
| Avoid imitating platform controls on a canvas | those frameworks are still rebuilding native text input |
| Avoid requesting 120 Hz all the time | Apple advises it only for large, fast movement |
| Avoid glass everywhere | Apple limits it to key controls |
