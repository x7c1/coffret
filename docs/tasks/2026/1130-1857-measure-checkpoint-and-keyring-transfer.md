---
status: completed
pipeline_phase: null
plan: null
base_ref: null
perspectives: [completeness, clarity, spec-alignment, rust-module-structure]
max_refine_rounds: 2
retries_remaining: 1
check_command: 'make check'
assignee: null
branch: task/1130-1857-measure-checkpoint-and-keyring-transfer
created_at: 2026-11-30T18:57:32Z
updated_at: 2026-11-30T20:02:27Z
---

# feat(large): measure what a checkpoint and a commit's Keyring write, and how long a join takes

## Overview

A checkpoint now writes only the Index Snapshot pieces that changed plus a
manifest, and a commit writes only the Keyring segment its batch adds
(x7c1/coffret#526, x7c1/coffret#528). Both changes exist to make the
transfer of a small change independent of the Library's size, but nothing
measures it. `make large-seed` / `make large-measure` (`scripts/large.sh`)
build a large Library on a local MinIO and time the explorer's filter
against it; they do not measure what a commit or a checkpoint transfers, or
how long a new device takes to join.

This change adds those measurements, so a person can confirm on a large
Library that:

1. **Checkpoint transfer.** After adding one book (a freeze of a few pages
   into a new folder, committed), the checkpoint that follows writes about
   1 MB or less to Storage, whatever the Library's size. Report the bytes
   written to Storage by that checkpoint (manifest and pieces), the number of
   pieces written, and its time, next to the total size of the Library's
   current Snapshot (all pieces its manifest lists).
2. **Join time.** The time for a new device to join the Library and catch up
   from the checkpoint (restore from the resting Snapshot) until it holds the
   same Catalog. Report the bytes it reads from Storage for that, if it can
   be measured the same way.
3. **Commit Keyring transfer.** On a Library with about 150,000 Containers,
   adding one book writes about 1 MB or less of Keyring data (the replicas of
   the segment it adds, plus any merge the writer does). Report the bytes of
   Keyring replicas the commit wrote, and the Library's total live Keyring
   size. The existing `large` scenarios freeze books into Packs, so they hold
   far fewer Containers than files; this measurement needs a Library whose
   Container count is about 150,000. Add a fixture scenario (or a
   `LARGE_FILES`-like choice) that produces one — e.g. synced small files, a
   Container each — and keep its seed time reasonable on a 4-CPU machine
   (state the seed time and size in the guide, as the guide does for the other
   sizes). If a Library of that many Containers cannot be seeded in about an
   hour, measure at the largest count that can and say so.

Measure bytes from Storage itself, not from the code under test: for
example, list the bucket (object names and sizes) before and after the
operation and sum what is new or changed, so the numbers count what a
provider would bill and see. Keep the existing measurements, their variables
and their report unchanged; add the new ones to the report (or a separate
target whose name and variables follow the existing ones; choose the shape
that keeps `scripts/large.sh` readable, and split the script if it grows past
what one file should hold). Each new measurement is opt-in or cheap enough
not to slow the existing `make large-measure` noticeably; say which in the
guide.

Document the new measurements in `docs/guides/environments.md` (the large
Library section and the targets table), in the same style as the existing
ones. Nothing here changes the Storage format, the spec rules, or the
behaviour of commit, checkpoint, join or prune. These targets need Docker,
so they stay out of `make check`, as the existing `large-*` targets do.

## Acceptance criteria

### Automated (pipeline-verified)

- [x] Any new Rust code (fixture scenario, measurement helper) has unit tests
      where it computes something (e.g. summing a listing diff, the
      scenario's Container count at a small scale), and the full gate passes
      (`make check`, including `shell-lint` over any changed script).

### Before merge (verified outside the check command)

- [x] On the 100,000-file Library (`make large-seed`), the new measurements
      run and report the checkpoint's bytes written after adding one book,
      the join time, and the totals they are compared with; the numbers are
      recorded in the PR.
- [x] On the Library of about 150,000 Containers (or the largest the seed
      reaches in about an hour, stated), the commit's Keyring bytes after
      adding one book are reported next to the total live Keyring size; the
      numbers, the seed time and the Container count are recorded in the PR.
