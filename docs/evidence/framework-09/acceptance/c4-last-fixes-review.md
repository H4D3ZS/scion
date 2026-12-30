# The last fixes of candidate C4, read by somebody who did not write them

30 December 2026. A reviewer read what had come after the third review (`45f562c`) up to `7c70264`: the components, both reference
apps, the workspace tools, and the scripts of the gate and the setup. Not in it were the masking of secrets, closed by decision, and
the backup script, which another verifier had. **It was read and calculated. Nothing was built, and nothing ran on a device:** layout
figures come from the mock text measurer. The script suites were run from a copy.

**Verdict.** *Passed, with findings.* The screens that `scion verify` had called faulty were repaired and not exempted. The new exit status
of a gate round holds: with its lines taken out, its test fails. The setup script could still say "ready" after looking at nothing.

## Was a check told to look away?

- One new exemption: the 42 days of a calendar on a phone narrower than 356 points, where seven columns of 44 points do not fit. It
  excuses the touch size alone, and every report still names it.
- No screen was newly left out, and no other number was changed.
- Three checks are stricter than before: a text pressed to no width, three cases of the largest type, and the exit status of a round.

## Findings

| | Finding | Weight | State |
|---|---|---|---|
| 1 | `bootstrap.sh --only 'rust jdk'` accepted both names, looked at neither, and ended with "ready" and 0. So did `','` | medium, shown | *closed*: refused, and a run that looks at no part fails |
| 2 | Travel Lab had its own copy of the shared screen audit, which had not got the check for a text pressed to nothing. Its new test for the largest type therefore did not test that. `scion verify`, a step of its own in the gate, does | medium, shown | *closed*: it is a symlink now, as in Finance Lab |
| 3 | The gate's two `scion verify` steps would also pass for an app that declares no screen at all | low, read | *closed*: `--all-screens` |
| 4 | The exemption for a calendar day no longer asked for its height, so a day 39 wide and 10 high would have passed in the apps' own tests | low, read | *closed*: 44 points of height are asked for |
| 5 | Sizes that are computed while a screen is built stay when somebody changes the text size with that screen open: the legend of the donut chart, and the rows of Finance Lab's recycled list | low, read; so before C4, too | *closed* in the framework and not in these places: the tree is built again over its state, as when light and dark switch, on both hosts |
| 6 | Whether an amount goes below a name was decided by the type size alone. On a phone of 320 points at 1.5x that left the name about four letters, and at the usual size a longer amount dropped to a second line without need | low, calculated | *closed*: decided by the width that is left |
| 7 | `acceptance.py --gate --only checkout` ran no gate, did not say so, and ended with 0 | low, shown | *closed*: the gate is added, and `--device` without its part is refused |
| 8 | A patch that names one file twice, as `a.rs` and `A.rs` on a disk that ignores case, was applied so that the second part undid the first. Older than this range | low, read | *closed*: names are compared on the disk, and a new file that exists by now takes everything back |

Each has a test, except 3 and 6, for which `scion verify` on every screen of both apps is the test: 33 of 33 and 40 of 40. They came after
C4, so C4's gate says nothing about them.

## What was not looked at

Whether the eleven screens had the faults that were reported; a simulator, an emulator, a phone, a screen reader; documents and style.
