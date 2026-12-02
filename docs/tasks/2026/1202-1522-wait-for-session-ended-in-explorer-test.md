---
status: completed
pipeline_phase: null
plan: null
base_ref: null
perspectives: null
max_refine_rounds: 3
retries_remaining: 1
check_command: 'make check'
assignee: null
branch: task/1202-1522-wait-for-session-ended-in-explorer-test
created_at: 2026-12-02T06:22:10Z
updated_at: 2026-12-02T06:42:57Z
---

# test(web): wait for the desktop app to be told the session ended instead of asserting on the first paint

## Overview

`frontend/packages/apps/web/src/Explorer.test.tsx`, the case "tells the desktop
app when its session ends, or never came", sometimes fails when the whole
`make check` runs, and passes when it runs alone. It asserts
`desktop.sessionEnded` / `never.sessionEnded` was called once right after
`findByText` finds the text the page shows. But `Explorer.tsx` calls
`desktop.sessionEnded()` from a `useEffect` that runs once the session's
`standing` is `none`, after the render that shows the text. Under load the
assertion can run before that effect has fired.

Make the assertions wait for the call (for example `await waitFor(() =>
expect(...).toHaveBeenCalledTimes(1))`) rather than expect it on the paint
that shows the text. Check the other cases in the same file that assert on
`sessionEnded` right after `findByText` or `desktop.deliver` for the same
race, and fix those the same way. Do not change `Explorer.tsx`'s behaviour; if
the analysis shows the cause is elsewhere (in the component rather than the
test), fix the cause and say so in the PR. Do not retry, skip or loosen the
test to "called at least once"; it still asserts exactly one call, after the
render, and that the earlier part of the case made no call.

To show the race is gone, run the file repeatedly under load (for example
`pnpm vitest run src/Explorer.test.tsx --repeat` or a loop of 20 runs while
another `vitest` run or a CPU-bound process is going) before and after the
change, and say in the PR what was run and what was seen.

## Acceptance criteria

### Automated (pipeline-verified)

- [x] Every assertion on `sessionEnded` in `Explorer.test.tsx` that follows a
      render or a delivered ticket waits for the call instead of expecting it on
      the same tick the text appears.
- [x] The case still asserts exactly one call, and no call before the session
      ends.
- [x] `make check` passes.

### Before merge

(none)
