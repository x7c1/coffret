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
branch: task/1202-1713-hold-the-ports-tests-stand-for-nothing-listening
created_at: 2026-12-02T08:13:38Z
updated_at: 2026-12-02T08:26:33Z
---

# test(explorer-host): hold the port the unreachable upstream stands for, so no other test can take it

## Overview

Two tests in `backend/crates/apps/coffret-explorer-host/tests/` stand for an
upstream nothing listens on by binding `127.0.0.1:0`, reading the port, and
dropping the listener: `nobody()` in `tests/events.rs` and the address built
in `tests/auth.rs` (around "A port that was free a moment ago and that
nothing listens on now"). Once the listener is dropped the port is free, and
another test in the same binary, running in parallel, can start an upstream
(`Upstream::start`) on that very port. The request then reaches a live
upstream: CI's `backend` job failed this way on a pull request that changed no
Rust code, where
`a_request_that_cannot_be_sent_leaves_no_part_of_its_url_in_the_event` got
200 instead of 502.

Keep the port reserved for as long as the test runs, without anything
accepting connections on it: for example, a socket bound to the port and never
put to listen (`tokio::net::TcpSocket` / `socket2`, bound and held), so a
connection to it is refused and no other bind can take the port. Hold it in
the value the test keeps (the `Upstream` stand-in, or a guard beside it) so it
lives until the test ends. Share one helper between `events.rs` and `auth.rs`
(in `tests/support/`) rather than fixing each in place. CI runs these tests on
Linux only, so verify the behaviour there (a connection is refused, and a
second bind, with or without `SO_REUSEADDR`, fails). Where the approach rests
on how macOS treats such a socket and that cannot be run here, say so in the
code comment and the PR rather than leave it unsaid. A socket bound and never
put to listen is not the only way: holding the port as the client end of a
connection to a private listener also refuses connections, and a probe with a
short timeout also reads a dropped connection as "not answering". Check the rest of the workspace's tests for the same
pattern (a port read from a dropped listener and used as "nothing listens
here") and fix any found the same way.

## Acceptance criteria

### Automated (pipeline-verified)

- [x] No test in the workspace uses a port taken from a listener it has
      already dropped as an address nothing listens on; each holds the port
      for as long as it uses it.
- [x] The two tests still see the request fail to reach the upstream (502 in
      `events.rs`, and what `auth.rs` expects).
- [x] `make check` passes.

### Before merge

(none)
