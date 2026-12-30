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
branch: task/1230-prove-terminal-prompts-do-not-echo
created_at: 2026-12-30T02:15:14Z
updated_at: 2026-12-30T02:15:14Z
---

# test(shell): prove at a real terminal that secret prompts do not echo

## Overview

DK-10 says a Passphrase and a Recovery Code are taken from a prompt that does
not echo. What hides the typing is the terminal, told to stop echoing. The one
test of it hands the Recovery Code prompt its input from memory, where there is
no terminal to tell, and the Passphrase prompts have no such test. An upgrade
of `rpassword` could therefore start showing secrets with every check passing.

Test every terminal prompt of `coffret-shell` at a pseudo-terminal: run it in a
process whose controlling terminal is the pseudo-terminal, type at the other
end, and compare everything displayed with the prompts.

- The test that reads from memory is replaced, and with it the only use of
  `rpassword`'s `ConfigBuilder`.
- What the prompts say and accept does not change.

## Acceptance criteria

### Automated (pipeline-verified)

- [x] Entering a Passphrase, choosing one (both readings), entering the
      Passphrase of a Library that already uses the account, and entering a
      Recovery Code each display exactly their prompts.
- [x] Each prompt reads what was typed and leaves the terminal echoing again.
- [x] A reading that leaves the terminal echoing is seen to show what is typed,
      so the tests can tell the difference.

### Before merge (verified outside the check command)

(none)
