# Vote for songs without waiting for the server

Work in this directory: a fresh app made by `scion new`. Its Home tab is
`crates/features/home/src/screens/home.rs`. The build, `scion check` and `scion verify` must pass.
Text must match exactly; `test_id`s are set with `.test_id("...")`.

Replace the Home tab with a party playlist: `Paper Lanterns` with 12 votes, `Slow Tide` with 7 and
`Night Bus` with 20. Every `test_id` below ends in `paper-lanterns`, `slow-tide` or `night-bus`.

- A label `votes-<song>` reads `<n> votes`. The button `vote-<song>` reads `Vote` and adds the user's
  vote; it then reads `Take back` and removes the vote again. Both show at once, before the server
  answers.
- There is no server yet, so stand in for it: each vote or removal is answered one second after the tap.
  Until then a label `sending-<song>` reads `Sending`, and tapping that song's button does nothing. The
  other songs can still be voted for meanwhile, and each is answered on its own.
- The stand-in accepts everything except requests for `Slow Tide`, which it always refuses. A refusal
  undoes that change only: the song's votes and its button are as before the tap, and
  `Your vote for Slow Tide was not saved` appears. It disappears with the next change to any vote.
- A label `total` (`test_id`) always reads `<sum of the votes shown> votes in total`.

Time must follow the framework's own clock, not the wall clock: the check moves that clock forward.
