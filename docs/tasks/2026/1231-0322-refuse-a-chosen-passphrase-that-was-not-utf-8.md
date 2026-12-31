---
status: completed
pipeline_phase: null
plan: null
base_ref: null
perspectives: [completeness, clarity]
max_refine_rounds: 2
retries_remaining: 1
check_command: 'make check'
assignee: null
branch: task/1231-0322-refuse-a-chosen-passphrase-that-was-not-utf-8
created_at: 2026-12-30T18:22:43Z
updated_at: 2026-12-30T19:20:00Z
---

# fix(shell): refuse a Passphrase chosen at a terminal that was not valid UTF-8

## Overview

`rpassword::prompt_password` reads the terminal's bytes and, where they are
not valid UTF-8, replaces the offending bytes with U+FFFD REPLACEMENT
CHARACTER instead of failing. `choose_with` in
`backend/crates/apps/coffret-shell/src/passphrase.rs` takes what it returns
as it is, so a Passphrase typed under a terminal whose encoding is not UTF-8
is stored as a string of U+FFFD that no longer matches what the person typed.
Two different invalid inputs can collapse into the same Passphrase, and the
same keys typed later under a UTF-8 terminal will not open the Library.
Reading from standard input already refuses invalid UTF-8 (`read_line`
fails), so only the terminal path is affected.

- When a Passphrase is being **chosen** (`choose_with`, which `choose` and
  every command that creates a Library or changes its Passphrase use), refuse
  a reading that contains U+FFFD, with an error of its own in
  `backend/crates/apps/coffret-shell/src/error.rs` whose message tells the
  person the Passphrase could not be read as text and to check the
  terminal's encoding. Decide where it ranks among the existing refusals
  (e.g. before comparing the two readings) and give the reason in a comment.
  Map it to the device layer the way the other "not given" refusals are.
- When a Passphrase is **entered** to open an existing Library (`enter`,
  `ask_referencing`), do not refuse: a Library already created with a U+FFFD
  Passphrase must stay openable.
- Pin the new message with the others in the error module's tests, and test
  that `choose_with` refuses a reading containing U+FFFD (either reading)
  and still accepts ordinary non-ASCII input such as Japanese.
- If the spec (`docs/spec/device-key-custody/README.md`, where DK-10 says how
  a Passphrase is taken) states what a chosen Passphrase may be, write the
  refusal there as part of the existing rule rather than as a new behaviour
  elsewhere, and keep the rule IDs the tests cite consistent.

## Acceptance criteria

### Automated (pipeline-verified)

- [x] Choosing a Passphrase at a terminal refuses a reading that contains
      U+FFFD, in either the first or the second reading, with its own error.
- [x] Choosing a Passphrase with non-ASCII text that is valid UTF-8 still
      succeeds.
- [x] Entering a Passphrase to open a Library does not refuse U+FFFD.
- [x] `make check` passes.

### Before merge (verified outside the check command)

(none)
