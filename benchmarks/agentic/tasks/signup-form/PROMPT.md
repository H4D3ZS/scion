# Sign-up form

Work in this directory: a fresh app made by `scion new`. Its Home tab is
`crates/features/home/src/screens/home.rs`. The build, `scion check` and `scion verify` must pass.
Text must match exactly; `test_id`s are set with `.test_id("...")`.

Replace the Home tab with a sign-up form:

- A name input (`test_id` `name`) and an email input (`test_id` `email`).
- While the email is not empty and has no `@`, show `Enter a valid email`. Otherwise do not show it.
- A button (`test_id` `submit`). With a non-blank name and an email containing `@` it shows
  `Welcome, <name>!`, the name trimmed. With anything else it does nothing.
