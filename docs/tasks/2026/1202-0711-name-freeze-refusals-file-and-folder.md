---
status: completed
pipeline_phase: null
plan: null
base_ref: null
perspectives: [completeness, clarity, concept-alignment]
max_refine_rounds: 3
retries_remaining: 1
check_command: 'make check'
assignee: null
branch: task/1202-0711-name-freeze-refusals-file-and-folder
created_at: 2026-12-01T22:11:38Z
updated_at: 2026-12-01T22:28:58Z
---

# refactor(freeze): call the files that refuse a freeze file_and_folder in every layer

## Overview

A freeze is refused whole when any file it selected would make one path both
a file and a folder (EP-6, PK-17). The layers name those files differently:

- the usecase's `FreezePreview` and `FreezeOutcome`
  (`backend/crates/domain/coffret-usecase/src/freeze/freeze_preview.rs`,
  `freeze_outcome.rs`) call them `refused`;
- the CLI's JSON answer for `freeze` (`backend/crates/apps/coffret-cli/src/answer/frozen.rs`
  and the text in `freeze.rs`) calls them `refused`;
- the HTTP preview calls them `file_and_folder` (a count) and `in_the_way`
  (paths and reasons).

The element type is already `FileAndFolder`, and the HTTP refusal code is
`file_and_folder` too. Rename `refused` to `file_and_folder` in the
usecase types, in every caller (device, server, CLI, tests), and in the CLI's
JSON key. Changing the CLI's JSON shape is fine: there is a single user, and
the explorer reads HTTP, not the CLI.

Decide whether `in_the_way` (HTTP preview) should also be renamed, and say
why in the PR. Renaming it changes the HTTP contract the explorer reads, the
frontend `@coffret/api` types, and the loopback-access spec. Keep it unless
the rename makes things clearer for its readers.

Update every doc comment, spec rule and CLI help text that names the field,
and only those. A `refused` that means something else stays as it is, for
example a run that was refused, or `FreezeRun::refused()` naming a refused
run.

## Acceptance criteria

### Automated (pipeline-verified)

- [x] `FreezePreview` and `FreezeOutcome` carry the files as
      `file_and_folder`, and no field named `refused` of type
      `Vec<FileAndFolder>` remains (the workspace compiles under
      `make check`).
- [x] The CLI's JSON answer for a freeze reports those files under
      `file_and_folder`; a CLI answer test asserts the key.
