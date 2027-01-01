# What Scion asks of a screen that can do 90 or 120 Hz

Read at `6f5e55c2` on 1 January 2027, and in the Android 16 sources (`android-36.1`). Tier **code-read**: nothing here was measured, and
no screen above 60 Hz was ever attached. Nothing was changed.

It was written because the coordinator expected that 60 is asked for, and 60 is what comes. That expectation was wrong.

**In short:** both platforms are asked for the highest rate the screen has, wherever something moves. What is missing is the other
direction: Scion also asks for it where nobody would see the difference, and while nothing moves at all.

## What is asked for

| | Asked for | Where |
|---|---|---|
| iOS: the frame loop | yes: at least 60, at most and preferably the screen's own highest rate. Paused when nothing is going on | `scion-core/src/display.rs:65`, `scion-ios/src/pacing.rs:54`, `app.rs:373` |
| iOS: `CADisableMinimumFrameDurationOnPhone` | yes, in development, in a release and in a merged plist | `templates/ios-shell.app/Info.plist:48`, `scion-cli/src/ship.rs:1643`, `plugin.rs:989` |
| iOS: Core Animation (hero, page out of its card, press) | yes, each animation has the same range | `pacing.rs:88`; the page through `keyframes` in `mounter/motion.rs` |
| iOS: `UIViewPropertyAnimator` (a row put back, frames with a transition) | **no**: it takes no range, so UIKit decides | `mounter/motion.rs:124`, `mounter.rs:2036` |
| Android 15 and later: what an animation of the runner moves | yes, `REQUESTED_FRAME_RATE_CATEGORY_HIGH` on the view for as long as it lasts | `ScionViewMounter.java:519` |
| Android 15 and later: what the motion engine moves | by itself: a view whose translation changes votes "high hint" (`View.calculateFrameRateCategory`) | `ScionViewMounter.java`, `applyMotion` |
| the same, where only scale, rotation or opacity changes | **no**: Android counts only a translation as moving, and votes "normal" | the same |
| Android before 15: a screen with several modes | yes: the window prefers the fastest mode of the same size while something moves, and lets go of it after | `ScionHost.java:462` |
| Android: a change of screen, of mode, of the battery saver | read again each time | `ScionHost.java:539`, `:574` |
| Android: `Surface.setFrameRate` for a `MetalSurface` | **no**. What is drawn there is the app's own, and so is its rate | `ScionViewMounter.java:1441` |

The vote on the root view (`ScionHost.java:458`) probably does nothing: a view votes when it is drawn or moved, and the root is
neither while its children move. What moves votes for itself, so nothing is lost by it.

## What is asked for too often

1. **A timer that waits holds the screen at its highest rate until it is due.** `demand` is "interactive" as long as one timer is
   pending (`app.rs:381`, `jni_bridge.rs:2519`), however far away: a message that goes after four seconds, a limit of a minute on a
   call to a plugin, a sign-out after half an hour. A request on the network does not do it.
2. **Decoration asks for as much as a finger does.** A shimmer, a pulse and a shader that nobody touches ask for the highest rate
   unless the battery saver is on (`display.rs:69`).
3. **A fade asks for as much as a page.** The engine tells the two apart (`FrameRateHint::Standard` and `HighImpact`,
   `motion.rs:1358`); iOS does not ask it, and Android treats both alike. `FRAMEWORK_07_MATRIX.md` says to avoid that.

## What a composition needs

Nothing has to change for one to be right at another rate. The engine is stepped by the time between frames as they are shown
(`motion_clock.tick(target_s)`), also when the rate changes on the way: `a_refresh_rate_that_changes_mid_flight_lands_in_the_same_place`.
Timers carry the rest of a millisecond over. The page out of its card has 60 poses a second on iOS, and Core Animation fills in
between them. A frame has 8.3 ms at 120 Hz instead of 16.7. The Rust half of a step of the list takes 0.06 ms on an M1; what a
phone takes for it, and for its views, is not known.

## What only a phone can say

- whether a ProMotion iPhone gives what is asked for, and what UIKit picks for its own animators;
- whether an Android phone honours the votes: that hangs on switches in the system image as well as on the version;
- what each of the three points above costs in battery;
- whether a change of mode before Android 15 is seen as a flicker.

## If something is to change

In this order, one at a time, each with a measurement of battery on a phone:

1. sleep until the next timer is due, with a timer of the system, and let the clock catch up by the time that passed. That the clock
   can do since `e3f4732a`; the hosts still have to sleep;
2. decoration at 60 at most: one line in `display.rs`;
3. a fade at 60, on both platforms;
4. a vote for what the engine only scales or turns on Android 15 and later.

The comment at `app.rs:1056` says "80 to 120"; the code asks for 60 to the screen's highest.
