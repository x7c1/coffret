# Coffret — unified entry point.
#
# Run `make help` (the default) for the full target list. Every target wraps
# the per-part cargo/pnpm commands so the repo has one place to run things
# from: the repo root.

.DEFAULT_GOAL := help

# Optional overrides, machine-wide then per-checkout (later wins): toolchain
# pins like `export CC := /usr/bin/cc`, parameter defaults, extra targets.
# Both absent on a fresh clone; `-include` skips a missing file silently.
-include $(HOME)/.config/coffret/local.mk
-include local.mk

# Where every target here keeps Libraries and logs: a development state
# directory, `coffret-dev` under $XDG_STATE_HOME or ~/.local/state, rather than
# the binary's own default, `coffret` beside it. The binary's default holds the
# production Library, which the installed desktop app serves; a target here
# reaches it only where the environment or the command line names it, which
# `?=` lets win. No local.mk names it. `$(or)` rather than a shell default,
# which the binaries would be handed unexpanded. Exported, so that `server`,
# `web`, `dev`, `cli` and `down` all carry it; a script that sets its own, as
# `e2e-it` does, keeps its own. docs/guides/environments.md says what serves
# which Library.
export COFFRET_STATE_DIR ?= $(or $(XDG_STATE_HOME),$(HOME)/.local/state)/coffret-dev
export COFFRET_LOG_DIR ?= $(COFFRET_STATE_DIR)/logs

# Which Library on this device `server` serves, by the name it was created
# under rather than by a path: where a device keeps a Library is the state
# directory's business, and COFFRET_STATE_DIR above is what moves that.
LIBRARY ?= main

# The loopback port `server` listens on and `web` forwards /api to. Given to
# both, so a second server beside the first is reached by passing the same
# value to each. It has to serve another Library, since one Library is served
# by one server at a time and a second one over it is refused. For example:
#   make server LIBRARY=second PORT=9999
#   make web LIBRARY=second PORT=9999 WEB_PORT=5174
PORT ?= 8787

# The loopback port `web` and `dev` serve the explorer on, through the
# development host. Fixed rather than chosen by the operating system, so that
# the address stays put across restarts; a second pair beside the first needs
# one of its own.
WEB_PORT ?= 5173

# The three loopback ports `local` binds: the server's, the explorer's and
# MinIO's. Apart from `dev`'s (PORT, WEB_PORT) and `e2e-it`'s, so that all
# three can run side by side.
LOCAL_PORT ?= 8797
LOCAL_WEB_PORT ?= 5183
LOCAL_MINIO_PORT ?= 19030

# The three loopback ports `large-seed`, `large-measure` and `large-transfer`
# bind (`large-seed` and `large-transfer` MinIO's alone), apart from
# `local`'s, `dev`'s and `e2e-it`'s, so that `make local` can stay up beside
# them. MinIO's port is written into the large Library's settings when it is
# seeded, so a later `large-measure` or `large-transfer` has to be given the
# same one.
LARGE_PORT ?= 8807
LARGE_WEB_PORT ?= 5193
LARGE_MINIO_PORT ?= 19040

# Which large Library the large-* targets work on, and what large-measure
# takes. LARGE_FILES is 100000 (the default) or 1000000, books frozen into
# Packs, or 150000, small files synced a Container each; each is a Library of
# its own under .tmp/large/, .tmp/large-million/ or .tmp/large-containers/.
# LARGE_MEASURE is all (the default) or filter, the filter's measurements
# alone, with no browser.
LARGE_FILES ?= 100000
LARGE_MEASURE ?= all

# Parameters for the fixture generator below. The sizes are the camera-sized
# ones the reader benchmark wants; a caller that only needs files, not decode
# cost, asks for smaller ones.
OUT ?= .tmp/fixtures
PHOTOS ?= 3000
PAGES ?= 300
PHOTO_SIZE ?= 1600x1200
PAGE_SIZE ?= 1200x1800

# Scratch space for the interop exchange. Absolute, because the steps run from
# backend/ and frontend/ in turn; gitignored, because fixture sets are output.
INTEROP ?= $(CURDIR)/.tmp/interop

## help: list available targets
.PHONY: help
help:
	@awk '/^## / { sub(/^## /, ""); i = index($$0, ": "); printf "  \033[36m%-8s\033[0m %s\n", substr($$0, 1, i - 1), substr($$0, i + 2) }' $(MAKEFILE_LIST)

## build: build backend and frontend
.PHONY: build
build:
	cd backend && cargo build
	cd frontend && pnpm -r build

## test: run backend and frontend tests
.PHONY: test
test:
	cd backend && cargo test
	cd frontend && pnpm -r test

## lint: rustfmt + clippy (backend) + eslint (frontend)
.PHONY: lint
lint:
	cd backend && cargo fmt --all -- --check && cargo clippy --all-targets -- -D warnings
	cd frontend && pnpm -r lint

## interop: prove the Rust and TypeScript format implementations interoperate
#
# Each side opens what the other encrypted, by exchanging fixture sets through
# INTEROP: Rust writes one, the TypeScript suite opens it and writes one back,
# and Rust opens that. A failure here means the specification or one
# implementation is wrong — never a reason to loosen a check.
#
# The same binary prints one control object fetched from a real Library with
# its payload keyed by field name rather than by the registry's field numbers
# (docs/spec/format/field-numbers.json), for checking what a device wrote:
#
#   cd backend && cargo run -p coffret-interop -- dump --object <file> \
#     --name <object name> --recovery-code <file holding the Recovery Code>
#
# A Container prints its meta section — kind, padding and entry table — given
# `--keyring <file>`, a Keyring replica holding its key, saved under the object
# name it is stored under.
.PHONY: interop
interop:
	rm -rf $(INTEROP)
	cd backend && cargo run -p coffret-interop -- generate --out $(INTEROP)/from-rust
	cd frontend && COFFRET_INTEROP_IN=$(INTEROP)/from-rust COFFRET_INTEROP_OUT=$(INTEROP)/from-typescript \
		pnpm --filter @coffret/format test:interop
	cd backend && cargo run -p coffret-interop -- verify --in $(INTEROP)/from-typescript

## s3-store-it: run the conformance suites and the device-layer cases against MinIO in Docker
#
# Separate from `check` because it is the one target that needs a container
# runtime; CI runs it as its own job. The script starts MinIO, runs all five
# suites plus the cases that open a Library from what a device recorded about
# it, and removes the container again, so the target leaves nothing behind
# either way.
#
# What the implementation answered is the point of running it, so the run logs
# every call under COFFRET_LOG_DIR — coffret-dev/logs under the state directory,
# unless local.mk or the environment moves it — and prints the file it chose.
# The log is the one thing that outlives the container, which is what makes it
# worth having: an implementation that answers something unfamiliar stays
# readable afterwards instead of being torn down with it.
# No coffret event in it retains a credential, an Entry Path, or a path of
# yours: the object names it records are the ones coffret minted, a listing is
# recorded without the prefix it addressed, and a body MinIO refused with is
# retained only after the gateway takes credentials out of it (spec: EL-5).
# COFFRET_LOG_MAX_BYTES changes the ceiling on how much is kept there.
#
# The file is JSONL: one JSON object per line, each with the fields the event
# was emitted with, so questions about a run are asked of the records rather
# than of a message line. Every refusal and the reason it gave, for instance:
#
#   jq -R 'fromjson? // empty | select(.level == "WARN") | .fields.reason' \
#     "${XDG_STATE_HOME:-$HOME/.local/state}"/coffret-dev/logs/coffret-*.log |
#     sort | uniq -c
#
# `fromjson? // empty` is not decoration. A record too large for one file is cut
# rather than dropped, which leaves one line that is not JSON, followed by a
# marker record carrying "truncated": true. That filter steps over the cut line
# and keeps the marker, so a query says a record was lost there; a plain `jq .`
# would stop at it instead.
#
# COFFRET_LOG is the level, and after it the crates to keep beyond coffret's
# own: `COFFRET_LOG=debug,aws_smithy_runtime` adds the AWS SDK's account of its
# own retries and endpoint resolution. That is off by default because the
# ceiling is shared — the SDK writes hundreds of kilobytes per run, and what
# gets pruned to make room is the older evidence you came here for.
.PHONY: s3-store-it
s3-store-it:
	./scripts/s3-store-it.sh

## e2e-it: walk the explorer's journeys end to end, against MinIO in Docker
#
# The layer between the router tests and a person at a browser: a real
# `coffret-server` process, a real Index on disk, real Storage, and a
# `coffret sync` running beside the server. Nothing in-memory reaches it, and
# until this target existed the only thing that did was somebody clicking
# through the same journeys after every change.
#
# Two stages, both from one command. The first creates a Library on MinIO as one
# device, joins a second device to it from the Recovery Code, and asks the
# server's routes what a person would have clicked to find out: that the joined
# device's catalog holds the Library at all — nothing but the server's own
# startup catch-up put it there — that the listing answers to the bottom, that an
# image comes back from Storage as an image, that a `coffret sync` may run beside
# the server, and that a file added to a mapped folder is listed as `added` and
# becomes an Entry once the sync it armed has committed. The second drives a
# real Chromium through the built explorer — browsing and reading, an album
# filling in behind the reader, a photograph dropped onto a folder, the server
# dying under an open page and coming back, the other device committing a
# photograph that this one finds when the refresh control is pressed, another it
# finds without pressing anything because the server was restarted in between,
# a book's pages dropped into a folder made in the browser and packed
# together, the reader reading off the end of the album into the book, and the
# book's folder dragged into the album and renamed there from its row's menu,
# and — last, since it waits out a one-minute idle interval for real — the
# Library locking itself under an open page, which then says why.
#
# What it needs: Docker, and a browser it downloads on the first run (a couple
# of hundred megabytes, kept in Playwright's own cache and reused afterwards).
# It is separate from `check` for the reason `s3-store-it` is separate from it:
# `check` needs neither a container runtime nor a browser, and must not come to
# need either.
#
# Everything lives under .tmp/e2e/ and is made again on every run — the journeys
# are written against a Library that has just been created, and a second run
# finding the first one's fetched files would be walking different journeys. The
# MinIO container is started by the script and removed on the way out either way.
#
# The one thing a run leaves on purpose is .tmp/e2e/screenshots/, a folder per
# journey, and it is the point of the browser stage: what a machine cannot judge
# — whether the filer reads right, whether the chips are legible, whether the
# outage notice says something a person could act on — is judged by looking at
# those. Nothing compares them and nothing asserts on them beyond their being
# there. CI keeps them as an artifact of every run, failed ones included, since
# those are the pictures most worth looking at.
#
# What the command line said is in .tmp/e2e/transcript.log; the server's output
# and both binaries' own logs are under .tmp/e2e/logs/; and Playwright's trace
# for a journey that failed is under .tmp/e2e/playwright/.
#
# The browser stage reaches the explorer the way a person does: through the
# development host, which admits a browser only by the launch file it writes.
# Each journey opens that file; nothing here turns authentication off.
#
# COFFRET_E2E_MINIO_PORT, COFFRET_E2E_SERVER_PORT and COFFRET_E2E_WEB_PORT move
# the three ports it binds, for a machine where one of them is taken.
.PHONY: e2e-it
e2e-it:
	./scripts/e2e-it.sh

## e2e-electron: walk the desktop app's journey end to end, in the Electron app itself, against MinIO in Docker
#
# What `e2e-it` does not reach, since it walks the explorer in Chromium behind
# the development host: the desktop app run unpackaged from the checkout
# (`desktop-dev-build`, so the Node-API addon and the app's code), driven by
# Playwright's Electron driver. One journey — a Library opened through the
# Passphrase window, the explorer listing it, a file dropped onto a folder by
# its path, the idle lock leaving the Passphrase window hidden until *Unlock* is
# pressed in the explorer, the unlock landing in place, and a quit that leaves
# no process running. It waits out a
# one-minute idle interval, so it takes a few minutes.
#
# It needs Docker and the frontend's dependencies; the first run fetches the
# Electron binary. A run lives under .tmp/e2e-electron/ — a state directory and
# a browser-data directory of its own, so it touches neither the development
# state directory nor an installed app — which is made again on every run; a
# run that failed also leaves its logs, traces and pictures under
# .tmp/e2e-electron-failed/<when>/, which no run removes. It is out of `check`
# for the reason `e2e-it` is; CI runs it in the `e2e` job, under xvfb-run.
# scripts/e2e-electron.sh says why Linux starts it with --no-sandbox, which
# nothing else does.
#
# On Linux the app is shown on the current display where there is one and the
# login session does not report the screen blanked (a blanked screen stops the
# journey at its first screenshot); otherwise on a headless weston the run
# starts and stops itself, where weston is installed; otherwise the run refuses
# and says why. COFFRET_E2E_ELECTRON_DISPLAY=current or =weston takes that
# choice instead, and the run says which it took. `e2e-electron-display-test`
# shows the choice.
#
# COFFRET_E2E_ELECTRON_MINIO_PORT moves the port MinIO is published on.
.PHONY: e2e-electron
e2e-electron:
	./scripts/e2e-electron.sh

## drive-authorize: run the Google authorization flow once and cache the grant
#
# Needs a person at a browser, so it is never part of a test run. Set
# COFFRET_DRIVE_CLIENT_ID, COFFRET_DRIVE_TOKEN_CACHE, and COFFRET_MASTER_KEY
# first — the cache is encrypted under that Master Key, and whatever reads it
# afterwards needs the same one, so keep the value instead of minting it
# inline; it is base64 of 32 bytes, which `openssl rand -base64 32` produces.
# The client must be a desktop one: the flow redirects to a loopback port the
# OS picks, which a web client cannot be registered for.
#
# A flow that fails does so against Google's answer, so the run logs that answer
# under COFFRET_LOG_DIR and prints the file it chose. No token is written there.
.PHONY: drive-authorize
drive-authorize:
	cd backend && cargo run -p google-drive-store --example authorize

## drive-store-it: run the same ObjectStore and commit conformance suites, plus the Drive-only observation cases, against a real Google Drive folder
#
# The commit suite is what holds the two Drive behaviours the commit protocol
# rests on to Drive itself: a create that succeeds under an id another writer
# minted with `files.generateIds`, and `AlreadyExists` for a create under an id
# that names a live file. `make check` runs the same suite over `InMemoryMintingStore`, a
# double built on those two assumptions, which passes whatever Drive answers.
#
# Manual: it needs an account and a grant, so CI never runs it. Authorize first,
# then set COFFRET_DRIVE_FOLDER_ID alongside the variables above. Without them
# the cases report themselves skipped. Any folder id of your own serves, one made
# in the Drive web interface included: a `drive.file` grant may name any folder
# as the parent of something it creates, and each case only creates a subfolder
# there and stays inside it — and trashes it again when the case ends, so a run
# leaves the account as it found it. `root` is refused: it is an alias for a
# folder this application did not create rather than an id it may name, and the
# placement it stands for is the top of My Drive, which is not where a test's
# folders belong.
#
# What Drive answered is the point of running it, so the run logs every call
# under COFFRET_LOG_DIR and prints the file it chose. No coffret event in it
# retains a token, key, or private path: the ids Drive is sent and the app
# folder's own name are Drive's and coffret's rather than a person's and stay
# useful evidence, a folder name a person may have changed goes in by its length
# alone, and what Drive answered is retained only after the gateway takes
# credentials out of it (spec: EL-5). COFFRET_LOG_MAX_BYTES changes the ceiling
# on how much is kept there. COFFRET_LOG is the level, and after it the crates
# to keep beyond coffret's own — off by default, because the ceiling is shared
# and a dependency that fills it costs you the older evidence.
#
# The file is JSONL, read the same way as the one `s3-store-it` leaves; the
# `jq` recipe above works on it unchanged, and so does the reason it filters
# with `fromjson?`.
.PHONY: drive-store-it
drive-store-it:
	cd backend && cargo test -p google-drive-store --test conformance --test commit_conformance --test pre_minted_id_reuse --test narrowed_listing_after_create -- --nocapture

## drive-round-trip-it: take a folder into a Library on real Google Drive and back out of it, from one command
#
# Manual: it needs an account and a grant, so CI never runs it. The same
# journey `s3-store-it` makes against MinIO, against the one provider that
# needs a person at a browser — and the one consent the first run asks for is
# the only part of it that is not unattended: the two Libraries it keeps share
# the one grant a device keeps per account.
#
# Set COFFRET_DRIVE_FOLDER_ID to the folder the Library's own folder is to be
# created in, and COFFRET_DRIVE_CLIENT_ID to the desktop client to authorize as
# — that one is what the script passes to `init` and `join` as `--client-id`,
# which they require. Where the client was registered with a secret, set
# COFFRET_DRIVE_CLIENT_SECRET as well: it has no flag, and the CLI reads it out
# of the environment itself. Without the folder id the run says so and does
# nothing.
#
# It needs `jq` on the PATH. Every command is run with `--json`, and what the
# run asserts on is read out of the one JSON object each prints rather than out
# of sentences written for a person, so rewording one of those cannot break a
# run that takes a consent to repeat.
#
# The state it keeps is the point of it. Everything lives under
# .tmp/drive-round-trip/, so the second run opens the Libraries the first one
# made: it needs no consent, adds another batch of files, and commits the next
# head — which is what says an existing Library still works, not just that one
# can be created. A batch is five generated JPEGs of about 100 KB together —
# whether the round trip holds does not depend on how much goes round — and
# COFFRET_ROUND_TRIP_PHOTOS, _PAGES, _PHOTO_SIZE and _PAGE_SIZE move those
# amounts. Nothing on the account is trashed either way: the app folder is made
# once and reused, and `drive-it-list` and `drive-it-reset` below are what show
# it and take it away again.
#
# What a run said is kept there too, in two files under .tmp/drive-round-trip/:
# transcript.log is what the CLI printed, and report.log is what the terminal
# showed — the headings, the CLI's output as it went by between them, whatever
# stopped the run, the closing summary, and a last line saying the status it
# exited on — appended run after run, so a run nobody stood over can still be
# read afterwards. The CLI prints the Recovery Code, so both files hold it and
# both are as secret as the Master Key.
#
# The second device does not stop at the fetch: it syncs the folder it fetched
# into, which is what a person does next on a device they have just filled, and
# the run checks that it adds nothing and puts no Container back up. A device
# that scanned that folder before catching its catalog up would re-upload every
# file it had just fetched, and nothing else here would notice.
#
# It is the whole journey rather than any one question about it.
# `drive-index-layout-it` below is the first of the narrower checks, and it
# takes the same three COFFRET_DRIVE_ variables.
.PHONY: drive-round-trip-it
drive-round-trip-it:
	./scripts/drive-round-trip-it.sh

## drive-index-layout-it: check on real Google Drive what a Library does with an older Index layout (A and B) and with no grant (C)
#
# Manual for the reason `drive-round-trip-it` is, and configured the same way:
# COFFRET_DRIVE_FOLDER_ID for the folder the Library's own folder is created in,
# and COFFRET_DRIVE_CLIENT_ID for the desktop client to authorize as, which the
# script passes to `init` as `--client-id`. Where the client was registered with
# a secret, set COFFRET_DRIVE_CLIENT_SECRET as well: it has no flag, and the CLI
# reads it out of the environment itself. Without the folder id the run says so
# and does nothing. The one consent the first run asks for is the only part of
# it that is not unattended: the Passphrase is fixed in the script, so nothing
# is typed and nothing is asked.
#
# It needs `jq` on the PATH, as `drive-round-trip-it` does and for the same
# reason, and one thing the targets above do not: `sqlite3`. The questions are
# about the Index file itself — the stamp it carries and the rows it holds — and
# a check that asked the CLI for those would be taking its word for what it had
# just done.
#
# Scenarios A and B are decided against a real account rather than a mock: a
# rebuild that quietly re-uploaded everything looks like one that did not until
# the ids Drive minted are compared. Scenario C reaches Drive not at all — it
# takes the sealed grant away from a copy of the Library and checks that the CLI
# exits non-zero, says the grant is gone, names `coffret authorize`, and leaves
# the catalog alone — but it belongs here because the Library it copies is the
# one this target keeps, and because no unit test can say what the CLI prints.
#
# A and B are the two sides of one layout boundary, so on a build where the
# oldest layout carried forward is already the current one there is nothing for
# either to ask, and they are skipped with the run saying why. Scenario C stands
# on no boundary, so the target still runs on such a build — with scenario C
# alone — rather than refusing to run at all.
#
# The state it keeps is the point of it, as above. Everything lives under
# .tmp/drive-index-layout/, so the second run opens the Library the first one
# made, answers no consent, and checks the same outcomes on a Library that
# already existed. What that Library holds is three generated text files of a
# few kilobytes — the questions are about the Index and not about how much can
# be carried — so every run re-syncs the same bytes and the app folder does not
# grow. The copies scenarios B and C make are removed on the way out. Nothing on
# the account is trashed: the folder is made once and reused, and `drive-it-list`
# and `drive-it-reset` below are what show it and take it away again.
#
# What a run said is kept there the same way, in two files under
# .tmp/drive-index-layout/: transcript.log is what the CLI printed, and
# report.log is what the terminal showed — the headings, the CLI's output as it
# went by between them, every assertion, the verdict, and a last line saying the
# status it exited on.
.PHONY: drive-index-layout-it
drive-index-layout-it:
	./scripts/drive-index-layout-it.sh

## drive-it-list: show the app folders the manual Drive targets have left on the account
#
# The two targets above each keep one `coffret-<library id>` folder and reuse
# it for ever, and nothing trashes either. The name carries a Library ID and
# says nothing about when the folder was made or which target made it, so this
# prints what COFFRET_DRIVE_FOLDER_ID holds — id, name, creation time — and
# beside each one the scenario Library on this device that points at it, or
# `stale` where none does. A folder goes stale when a run failed inside `init`
# after Drive had minted the folder, or when the state under .tmp/ was removed
# by hand.
#
# Where a Library here points at a folder the listing does not hold — which
# happens when COFFRET_DRIVE_FOLDER_ID is changed after that Library was made,
# leaving its folder under the old parent — the run says so under a second
# `NOT LISTED` section naming the Library and the folder it points at; on a
# machine whose parent has not moved, that section does not appear at all.
#
# It changes nothing, on the account or on this device. It takes the same
# COFFRET_DRIVE_ variables the targets above do, and without the folder id it
# says so and does nothing, as they do. The OAuth client has to belong to the
# Cloud project theirs belongs to: a `drive.file` grant reaches what that
# project's clients created, whichever device, client and grant created it,
# which is what lets a grant of the tool's own see the Libraries the CLI made.
# Once that grant is held, though, it is refreshed only through the client it
# was obtained through, so a run as another client fails to reach Drive until
# the grant is removed and consented to again.
#
# That grant is the tool's own and is kept under .tmp/drive-admin/, sealed
# under a Master Key fixed in the script — a test grant on a test folder. The
# first run on a machine prints a consent URL and waits at it; every run after
# that asks nothing, until Google expires the grant — after seven days, while
# the consent screen is in Testing — and a run that cannot reach Drive says
# which file to remove to be asked again.
#
# What to do about a folder it marks stale is `drive-it-trash` below: it takes
# that one folder away and leaves the rest of the listing standing.
.PHONY: drive-it-list
drive-it-list:
	./scripts/drive-it-reset.sh list

## drive-it-trash: trash the folders named in IDS="<id> [<id>...]" and keep the rest, with both targets' state
#
# The listing above, then only the folders whose ids are given — into Drive's
# trash, recoverable there for a while — and nothing under .tmp/ removed. That
# state belongs to the Libraries still pointing at the folders left standing,
# and removing it would cost them their grants. This is the next step after
# `drive-it-list` has marked a folder stale.
#
# It refuses, with a line per id and before anything is trashed, an id that is
# not in the listing — a typo, or a folder under another parent, which is the
# one way a folder outside COFFRET_DRIVE_FOLDER_ID could be reached at all and
# one this must never touch — and an id the listing marks as in use, naming the
# Library that opens it. A live Library is given up through `drive-it-reset`
# below and nowhere else, because the folder and that Library's state have to
# go together. If any id is refused, none is trashed.
#
# An empty IDS is an error rather than a no-op. It takes the same
# COFFRET_DRIVE_ variables and the same tool grant `drive-it-list` does.
.PHONY: drive-it-trash
drive-it-trash:
	./scripts/drive-it-reset.sh trash $(IDS)

## drive-it-reset: trash those folders and clear both targets' state, so the next run starts fresh
#
# The listing above, then every folder in it into Drive's trash — recoverable
# there for a while, rather than purged — and then .tmp/drive-round-trip/ and
# .tmp/drive-index-layout/ removed, so the next run of either target creates a
# Library of its own. It asks for its consents again when it does: one for
# `drive-round-trip-it`, one for `drive-index-layout-it`, each a URL to answer
# at a browser. The script says so before it touches anything.
#
# It touches only folders under COFFRET_DRIVE_FOLDER_ID — nothing outside that
# parent is listed or trashed — so the one mistake it cannot make on its own is
# a parent shared with a Library somebody keeps. Point the targets at a folder
# of their own.
#
# For that same reason it stops, before trashing anything, while
# `drive-it-list` above has a `NOT LISTED` section: those Libraries' folders
# are under another parent, so clearing their state here would leave folders on
# the account that nothing points at and that this tool can no longer see. The
# way through is to point COFFRET_DRIVE_FOLDER_ID back at the parent they were
# made under and reset there first — as a COFFRET_DRIVE_CLIENT_ID of the Cloud
# project they were made under, since a `drive.file` grant through a client of
# another project reaches none of those folders, and with the tool's grant under
# .tmp/drive-admin/ obtained through that same client, since a grant is
# refreshed only through the client that obtained it.
# `make drive-it-reset FORCE=1` resets anyway, giving up those folders: they
# stay on the account with nothing pointing at them, out of reach of every mode
# here while COFFRET_DRIVE_FOLDER_ID names this parent, and what takes them
# away afterwards is a run pointed back at theirs, where they stand as stale
# for `drive-it-trash`. The run prints their ids on its way out, because the
# state that paired them with a Library here goes with the rest.
#
# When only one stale folder is in the way, `drive-it-trash` above takes that
# one and keeps the live Libraries and their consents.
#
# .tmp/drive-admin/ is kept, so the reset and the run after it cost no new
# consent for the tool itself.
.PHONY: drive-it-reset
drive-it-reset:
	FORCE=$(FORCE) ./scripts/drive-it-reset.sh reset

## rename-smoke: check that this checkout's build renames correctly against a real Library: LIBRARY under COFFRET_STATE_DIR, the Passphrase asked once
#
# Manual: it needs a person to type the Passphrase, and a Library of their own
# on real Storage — a development Library on Drive, say — which is what CI does
# not have. CI runs the same script against MinIO, from the CLI's tests.
#
# It builds the CLI the way `cli` does, asks for the Passphrase once without
# echoing it, and hands it to every step on standard input; no client secret is
# needed, since the Library keeps its client. Under the Library-root mapping, or
# the first mapping where the root is not mapped, it creates a fresh
# `rename-smoke-<UTC timestamp>/` folder holding two books of three small SVG
# pages each, a few hundred bytes apiece, and syncs them up. Then it renames the
# first book's folder with `coffret rename`, renames two pages of the second
# book on disk, and syncs again, checking from each step's `--json` answer and
# from the commit's `committed the batch` event in the run's log that both
# renames were carried as renames and uploaded no Container. It stops at the
# first check that does not hold and says which one.
#
# The state directory is the development one unless COFFRET_STATE_DIR is given,
# as for every target here; docs/guides/environments.md says how to name the
# production one, and what to do first. Each sync covers the whole Library, so
# whatever else is waiting in its mapped folders is carried in by the first
# one. The smoke folder is left in the Library and on disk — nothing else is
# written — and the run says where it is: delete it from the explorer. It needs
# `jq` on the PATH.
.PHONY: rename-smoke
rename-smoke:
	./scripts/rename-smoke.sh "$(LIBRARY)"

## test-desktop-trash: check that this desktop's own trash takes a file coffret discards — puts a temporary file into YOUR trash
#
# Manual: it is the one case in the workspace that reaches the trash of the
# desktop it runs on, so `test` and `check` skip it (it is `#[ignore]`d). It writes
# `coffret-desktop-trash-check.txt` into a temporary mapped folder and discards
# it the way a sync does, which leaves that file in the person's own trash —
# the Finder's on macOS, the freedesktop.org Trash on Linux — to be emptied
# whenever they like. A trash that refuses fails the case with the operating
# system's own error.
.PHONY: test-desktop-trash
test-desktop-trash:
	cd backend && cargo test -p coffret-local-fs --test desktop_trash -- --ignored

## fixtures: generate a synthetic benchmark library (OUT, PHOTOS, PAGES, PHOTO_SIZE, PAGE_SIZE override defaults)
.PHONY: fixtures
fixtures:
	cd backend && cargo run --release -p coffret-fixtures -- --out ../$(OUT) \
		--photos $(PHOTOS) --photo-size $(PHOTO_SIZE) \
		--pages $(PAGES) --page-size $(PAGE_SIZE)

## server: serve the Library named by LIBRARY (default main) at http://127.0.0.1:8787 (PORT overrides the port)
#
# The address numerically and not as `localhost`: the server admits the address
# it bound and no name that resolves to it, so a request addressed by name is
# refused. It asks for the Passphrase once and holds the derived keys until the
# Library is locked — by half an hour in which nothing is
# read from or written to the Library (COFFRET_IDLE_MINUTES, which is how the
# interval is given here: this target passes the binary no flag for it) —
# after which it is started again to unlock it. Which Libraries it can see is
# COFFRET_STATE_DIR's answer — the development state directory set at the top,
# unless the environment names another — so pointing it at what another run
# built is a matter of setting that, which is why this one target does not `cd`
# anywhere. Every other target here runs from `backend/`, and a relative
# COFFRET_STATE_DIR would then mean a directory under it rather than the one
# that was typed.
#
#   COFFRET_STATE_DIR=.tmp/drive-round-trip/second-state make server LIBRARY=main
.PHONY: server
server:
	cargo run --release --manifest-path backend/Cargo.toml -p coffret-server -- --library $(LIBRARY) --port $(PORT)

## web: build the explorer in watch mode and serve it at http://127.0.0.1:5173 through the development host, in front of the server on PORT (WEB_PORT moves it)
#
# Two processes: a build of the explorer in watch mode, in the background with
# its output in .tmp/dev/<LIBRARY>/build.log, which rewrites
# frontend/packages/apps/web/dist whenever a file it is built from changes,
# and `coffret-explorer-dev` in the foreground, which serves that directory and
# forwards /api to the server with the key the server drew as it started. The
# host is the one browser entrance, as the desktop app's is: there is no dev
# server of the frontend's own and no hot reload, and a change is picked up by
# reloading the tab once the build has written it.
#
# The host admits a browser only by a browser token, which the page gets by
# exchanging the ticket in the launch file the host writes and prints the path
# of: open that file in the browser. The address typed by hand shows a page
# saying so. The host writes the file again once its ticket is used, and afresh,
# ending every tab's session, when the server is started again. Which Library's
# key it reads comes from LIBRARY, the same variable `make server` takes, and
# from COFFRET_STATE_DIR, set at the top as it is for `server`. A relative
# COFFRET_STATE_DIR given in the environment means a directory under the
# repository root, as it does for `server`:
#
#   COFFRET_STATE_DIR=.tmp/drive-round-trip/second-state make web LIBRARY=main
.PHONY: web
web:
	./scripts/dev.sh web $(LIBRARY) $(PORT) $(WEB_PORT)

## web-dist: build the explorer into frontend/packages/apps/web/dist
#
# What coffret-explorer-host's `embed-web` feature compiles into the binary: that
# feature reads this output at build time, so a build with it fails until this
# has run. `web` and `dev` write the same directory with a build of their own,
# in watch mode, and serve it from disk.
.PHONY: web-dist
web-dist:
	cd frontend && pnpm --filter @coffret/web build

## dev: start the server for LIBRARY, the explorer's build in watch mode and the development host in front of the server, all in the background
#
# What `make server` and `make web` do, from one command and with the terminal
# given back once all three answer: each goes to the background with its
# output under .tmp/dev/<LIBRARY>/, and the command prints the launch file to
# open the explorer by. The Passphrase is still asked for, by the server
# itself, on this terminal. `down` stops all three, so `make down dev` is the
# restart — which is what a Library that has locked itself after idling needs,
# since the server is started afresh to unlock it, and the host then writes a
# fresh launch file to open again. It is that one line once LIBRARY is set in
# ~/.config/coffret/local.mk (`LIBRARY := books`), which is what the overrides
# at the top are for. PORT, WEB_PORT and COFFRET_STATE_DIR mean what they do
# for `server` and `web`, so this serves a Library under the development state
# directory; the installed desktop app serves the production Library
# (docs/guides/environments.md).
.PHONY: dev
dev:
	./scripts/dev.sh up $(LIBRARY) $(PORT) $(WEB_PORT)

## icons: regenerate the desktop app's icons (the bundles' under frontend/packages/apps/desktop/packaging/, the tray's and the development app's badged ones under its assets/) and the explorer's favicon from assets/icon/ (needs the resvg CLI, as the SVG rasteriser, and python3, which writes the .icns; the outputs are committed)
.PHONY: icons
icons:
	./scripts/gen-icons.sh

## desktop-build: bundle the desktop app for this host under frontend/packages/apps/desktop/release/ without installing it — the explorer, the Node-API addon (napi-addon), the Electron app, then electron-builder: Coffret_<version>_aarch64.dmg on macOS, coffret-desktop_<version>_amd64.deb on Linux
#
# The installed app. It carries the identifier io.github.x7c1.coffret and
# serves the Libraries under the binaries' default state directory, whatever
# this Makefile exports — the installed app is started from the desktop, not
# from here. scripts/desktop.sh says how the two apps are told apart, and
# frontend/packages/apps/desktop/electron-builder.config.js what the bundle
# carries.
.PHONY: desktop-build
desktop-build:
	./scripts/desktop.sh build

## desktop: build the desktop app (desktop-build), then install it — Linux: `sudo apt install --reinstall` the newest .deb; macOS: replace /Applications/Coffret.app
.PHONY: desktop
desktop: desktop-build
	./scripts/desktop.sh install

## desktop-dev-build: build the explorer, the Node-API addon (napi-addon) and the Electron app that desktop-dev runs, without starting it
.PHONY: desktop-dev-build
desktop-dev-build:
	./scripts/desktop.sh dev-build

## desktop-dev: desktop-dev-build, then run the Electron app from the checkout over the Libraries under COFFRET_STATE_DIR (the development state directory), as the development app (identifier io.github.x7c1.coffret.dev), beside an installed app
#
# The app (frontend/packages/apps/desktop) runs the server in its own process
# through the addon, and refuses to run without COFFRET_STATE_DIR, which this
# Makefile exports as the development state directory. On Ubuntu 24.04 and
# later it first refuses to start where Chromium's sandbox could not, for want
# of an AppArmor profile naming the checkout's Electron, and prints the one to
# install (docs/guides/environments.md, "The development app's sandbox on
# Linux").
.PHONY: desktop-dev
desktop-dev: desktop-dev-build
	./scripts/desktop.sh dev

## napi-addon: build the explorer, then the Node-API addon (coffret-napi) with the explorer compiled in, as backend/target/release/coffret.node
#
# The addon an Electron shell loads to run the server in its own process. Cargo
# writes a cdylib under the platform's library name (libcoffret_napi.dylib on
# macOS, libcoffret_napi.so on Linux); Node loads a `.node` file, so it is
# placed under that name beside it as a new file, so that a development app
# running the previous build keeps it (scripts/desktop.sh place-addon). Nothing
# here starts it: it opens no Library until a shell loads it and a Passphrase is
# typed into the door's window.
.PHONY: napi-addon
napi-addon: web-dist
	cargo build --release --locked --manifest-path backend/Cargo.toml -p coffret-napi --features embed-web
	./scripts/desktop.sh place-addon

## down: stop the server, the explorer's build and the development host that `dev` started for LIBRARY
.PHONY: down
down:
	./scripts/dev.sh down $(LIBRARY)

## local: serve a seeded Library on a local MinIO (Docker) — seeded on the first start, kept across restarts, restarted by running it again — with the explorer's build in watch mode and the development host, all in the background
#
# A Library to work on the explorer against without a cloud account: MinIO in a
# container, its data under .tmp/local/minio/, and a Library on it created and
# filled with a varied set of books and albums the first time this runs
# (`coffret-fixtures --scenario seed`), then the three processes `dev` starts,
# over that Library. Later runs find it, stop the three and MinIO where they
# are running, as `local-down` does, and start them again, keeping the
# Library. The Passphrase is fixed, written in scripts/local.sh and printed by
# this target, and the server is handed it rather than asking; the script says
# why that is acceptable for this Library and no other. Everything is under
# .tmp/local/; the development state directory is never touched. LOCAL_PORT,
# LOCAL_WEB_PORT and LOCAL_MINIO_PORT move the three ports; `local-down local`
# is the same restart.
.PHONY: local
local:
	./scripts/local.sh up $(LOCAL_PORT) $(LOCAL_WEB_PORT) $(LOCAL_MINIO_PORT)

## local-down: stop what `local` started — the three processes and the MinIO container — keeping everything under .tmp/local/
.PHONY: local-down
local-down:
	./scripts/local.sh down

## local-reset: local-down, then remove .tmp/local/, so that the next `local` seeds a fresh Library
.PHONY: local-reset
local-reset:
	./scripts/local.sh reset

## large-seed: create a Library of about a hundred thousand tiny files on a local MinIO (Docker) under .tmp/large/ (LARGE_FILES=1000000: a million, under .tmp/large-million/; LARGE_FILES=150000: a hundred and fifty thousand synced a Container each, under .tmp/large-containers/), to measure the explorer and the transfer against; does nothing where it is seeded already
#
# The same machinery as `local` — MinIO in a container, a device state under
# .tmp/, a fixed Passphrase — over a Library of its own, filled by
# `coffret-fixtures --scenario large` (`large-million` with LARGE_FILES=1000000)
# and frozen into Packs one series, author or year at a time, so that `local`'s Library is not disturbed.
# With LARGE_FILES=150000, `--scenario large-containers`, synced a year at a
# time, a Container a file. MinIO is stopped again once the seed is done.
# Not part of `check`: it needs Docker, and takes some minutes
# (docs/guides/environments.md says how many).
.PHONY: large-seed
large-seed:
	LARGE_FILES=$(LARGE_FILES) ./scripts/large.sh seed $(LARGE_MINIO_PORT)

## large-measure: against the Library large-seed made, time the full-scan match and the n most recent books over the Index, the same over paths normalized once and held in memory, GET /api/filter, the folder listing, and the tree's ↓ with ~5,000 and ~20,000 rows open in headless Chromium (LARGE_MEASURE=filter: the filter's alone, no browser), and print the report
#
# Starts MinIO, the server, the explorer's build and the development host for
# the measurements through the server and in the browser, and stops them all
# when it is done. Not part of `check`: it needs Docker, and a browser unless
# LARGE_MEASURE=filter. COFFRET_CHROMIUM names a Chromium
# to run instead of the one Playwright installs.
.PHONY: large-measure
large-measure:
	LARGE_FILES=$(LARGE_FILES) LARGE_MEASURE=$(LARGE_MEASURE) \
		./scripts/large.sh measure $(LARGE_PORT) $(LARGE_WEB_PORT) $(LARGE_MINIO_PORT)

## large-transfer: against the Library large-seed made, add one book and report what its commit wrote (the Keyring among it, beside the live Keyring), what the checkpoint after it wrote (beside the current Snapshot), and how long a new device takes to join, with the bytes it read
#
# Opt-in, a target of its own rather than part of large-measure: it changes
# the Library, pruning it and adding a book under Added/ every run. Starts
# MinIO, lists the bucket before and after each step, and stops MinIO when it
# is done. Not part of `check`: it needs Docker.
.PHONY: large-transfer
large-transfer:
	LARGE_FILES=$(LARGE_FILES) ./scripts/large.sh transfer $(LARGE_MINIO_PORT)

## large-down: stop anything large-seed, large-measure or large-transfer left running, keeping the Library under .tmp/large/ (or the one LARGE_FILES names)
.PHONY: large-down
large-down:
	LARGE_FILES=$(LARGE_FILES) ./scripts/large.sh down

## large-reset: stop anything large-seed, large-measure or large-transfer left running, and remove .tmp/large/ (or the Library LARGE_FILES names)
.PHONY: large-reset
large-reset:
	LARGE_FILES=$(LARGE_FILES) ./scripts/large.sh reset

## cli: run the command line with ARGS="…" against the development state directory, e.g. make cli ARGS="--help"
#
# The binary built in release and run with COFFRET_STATE_DIR and COFFRET_LOG_DIR
# as set at the top, so that `init`, `join`, `authorize` and the rest typed by
# hand land in the state directory `server` and `dev` serve from rather than in
# the binary's default. Run from here, without `cd`, for the reason `server`
# is: a relative COFFRET_STATE_DIR means a directory under the repository root.
# The commands the desktop app does not offer are run on the production Library
# by naming its state directory on the command line, which overrides the `?=`
# at the top: docs/guides/environments.md says when and how.
.PHONY: cli
cli:
	cargo build --release --manifest-path backend/Cargo.toml -p coffret-cli
	backend/target/release/coffret $(ARGS)

## deps: assert the layer boundaries both halves of the repository rest on
#
# Six things, all of which a compiler happily accepts and none of which anyone
# notices going wrong: coffret-model growing a dependency, one gateway reaching
# into another instead of meeting at the port, an app binary reaching past
# coffret-device for the domain, the explorer naming a route the server no
# longer serves, the web app talking to that server itself instead of through
# the gateway package that holds the wire contract, and the frontend's build
# configuration growing an entrance of its own in front of the server.
#
# The model's list is short and deliberately not empty: NFC is an invariant of
# `EntryPath` (spec: EP-1), which takes the Unicode composition tables, and
# `tinyvec` is what those pull in; `zeroize` is the overwrite every
# secret-bearing type in that crate is dropped through (spec: DK-7), which
# nothing in the standard library offers. It is taken without its derive
# feature, so `proc-macro2`, `quote`, and `syn` stay out of this list as well.
# Anything else appearing in that tree is a domain type reaching for a library,
# which is what this catches.
MODEL_DEPS := unicode-normalization tinyvec tinyvec_macros zeroize

# The two shells over coffret-device — the command line and the explorer's
# server — plus coffret-shell, which both of them start through,
# coffret-explorer-host, which serves the explorer in front of that server,
# coffret-desktop-core, which starts the server and the host in the desktop
# app's process, coffret-napi, the Node-API addon the app's Electron shell
# loads it through, and coffret-explorer-dev, which serves the explorer's build
# on disk through the host in front of a server already running, and what none
# of the seven may name directly. Every flow a shell drives is a call on
# coffret-device, so any shell can be replaced without a flow moving with it. A
# gateway or a use case named here would be a decision the other shells then
# have to make again, and differently. The remaining crates under `apps/` are
# tools rather than shells — the fixture generator draws images, the interop
# harness writes the format directly — and are deliberately not held to this.
#
# Direct dependencies only — `--depth 1` — because reaching the domain *through*
# coffret-device is the arrangement rather than the mistake. coffret-shell is on
# the list for that same reason inverted: it is the one other crate a binary
# reaches the domain through, so depth 1 on the binaries alone would not see past
# it. Dev-dependencies are outside `--edges normal` and so outside this: a case
# may build a Library out of the use case's in-memory adapters, which is not
# something the binary ships.
APPS := coffret-cli coffret-server coffret-shell coffret-explorer-host coffret-desktop-core coffret-napi coffret-explorer-dev
APP_FORBIDDEN := coffret-usecase coffret-local-fs coffret-sqlite-index google-drive-store s3-store

.PHONY: deps
deps:
	@cd backend && allowed=$$(echo "$(MODEL_DEPS)" | tr ' ' '|'); \
	extra=$$(cargo tree --quiet -p coffret-model --edges normal --prefix none \
		| tail -n +2 | awk '{print $$1}' | sort -u | grep -Ev "^($$allowed)$$"); \
	if [ -n "$$extra" ]; then \
		echo "coffret-model depends on nothing but $(MODEL_DEPS), found:"; \
		echo "$$extra"; \
		exit 1; \
	fi
	@cd backend && gateways="coffret-local-fs coffret-sqlite-index google-drive-store s3-store"; \
	for one in $$gateways; do \
		for other in $$gateways; do \
			[ "$$one" = "$$other" ] && continue; \
			if cargo tree --quiet -p $$one --edges normal | grep -q " $$other v"; then \
				echo "$$one must not depend on $$other: a gateway meets the rest of the backend at a port, not at another gateway"; \
				exit 1; \
			fi; \
		done; \
	done
	@cd backend && for app in $(APPS); do \
		direct=$$(cargo tree --quiet -p $$app --edges normal --prefix none --depth 1 \
			| tail -n +2 | awk '{print $$1}' | sort -u); \
		for one in $(APP_FORBIDDEN); do \
			if echo "$$direct" | grep -qx "$$one"; then \
				echo "$$app must reach the domain through coffret-device, and depends on $$one directly"; \
				exit 1; \
			fi; \
		done; \
	done
# The spike's routes, which the server does not serve and never will: a page
# still naming one asks for something nobody answers, and does it silently.
	@named=$$(grep -rnE 'api/(entries|image|thumb)' frontend/packages \
		--exclude-dir=node_modules --exclude-dir=dist --exclude-dir=dist-types || true); \
	if [ -n "$$named" ]; then \
		echo "the explorer names a route coffret-server no longer serves:"; \
		echo "$$named"; \
		exit 1; \
	fi
# Every request the explorer makes is a call on @coffret/api, which is where the
# server's serialization is mirrored. A `fetch` in the app package is a second
# reading of that contract, and it is the second one that goes out of date.
#
# `fetch` as a whole word, so that a name ending in it is left alone: the app has
# a `prefetch` module, and a check that failed on it would be reporting the
# reader's own policy as a call on the server. `window.fetch(` is still a call
# and is still caught — only an identifier character before it is not.
	@raw=$$(grep -rnE '(^|[^A-Za-z0-9_$$])fetch *\(' frontend/packages/apps/web/src || true); \
	if [ -n "$$raw" ]; then \
		echo "the web app must reach coffret-server through @coffret/api, and asks it directly:"; \
		echo "$$raw"; \
		exit 1; \
	fi
# The explorer host is the one browser entrance in every mode, and the only
# thing that holds the server's key on the page's behalf. A proxy in the
# frontend's build configuration, or a read of the key file there, would be a
# second entrance holding a credential.
	@second=$$(grep -nE 'proxy *[:=]|ProxyOptions|server-key|SERVER_KEY|readFileSync|x-coffret-key' \
		frontend/packages/apps/web/vite.config.ts || true); \
	if [ -n "$$second" ]; then \
		echo "vite.config.ts must read no key and define no proxy: the explorer host is the one entrance"; \
		echo "$$second"; \
		exit 1; \
	fi

## spec-citations: refuse a spec rule cited bare, as (KD-4), outside the register
#
# Per docs/spec/README.md a rule is cited bare only inside the register;
# anywhere else it takes the `spec:` prefix, `(spec: KD-4)`. The script
# searches the code under backend/ and frontend/; its header says what it
# cannot see.
.PHONY: spec-citations
spec-citations:
	./scripts/spec-citations.sh

## spec-rule-ids: refuse a cited spec rule with no home, or with two, and a test-bound rule no test names
#
# A rule is defined in exactly one place, per docs/spec/README.md: a
# `**KD-4.**` entry in the register by default, or the test module doc opening
# `//! KD-12: …` a `Form: test` rule was moved into. The script names every
# cited ID with neither home and every ID with both, every `Form: test` rule in
# the register no `// KD-4: …` comment names and no `unimplemented` mark
# exempts, and every rule so marked that one does name; its header says what it
# cannot see.
.PHONY: spec-rule-ids
spec-rule-ids:
	./scripts/spec-rule-ids.sh

## spec-rule-ids-test: show spec-rule-ids refusing a rule with no home, one with two, a test-bound rule no test names and a named rule marked unimplemented
#
# The check passes on this repository as it stands, which says nothing about
# whether it would refuse anything, so the script runs it against throwaway
# trees of its own and holds each answer against what the case expects.
.PHONY: spec-rule-ids-test
spec-rule-ids-test:
	./scripts/spec-rule-ids-test.sh

## field-numbers-guard: refuse a field-number registry edit that changes a row origin/main already holds
#
# docs/spec/format/field-numbers.json gives every field of every stored CBOR
# map the field number it travels under (spec: FM-9), and a row on main says
# for good what that field number means: Storage Objects outlive the build that
# wrote them.
# The script compares the registry with its version on the merge base of HEAD
# and origin/main and accepts only added rows and rows newly marked retired; its
# header says what it cannot see. It needs origin/main fetched, which is why
# CI's `spec` job checks out the whole history.
.PHONY: field-numbers-guard
field-numbers-guard:
	./scripts/field-numbers-guard.sh

## field-numbers-guard-test: show field-numbers-guard refusing every forbidden registry edit and taking the allowed ones
#
# The guard passes whenever nobody has edited the registry, which says nothing
# about whether it would refuse anything, so the script runs it against
# throwaway repositories of its own, one per kind of edit.
.PHONY: field-numbers-guard-test
field-numbers-guard-test:
	./scripts/field-numbers-guard-test.sh

## set-workspace-version-test: show set-workspace-version.sh setting the workspace version in Cargo.toml and Cargo.lock, and refusing what it cannot set
#
# The release PR's commit sets the workspace version through
# scripts/set-workspace-version.sh; this runs it against throwaway workspaces
# whose members take their version from the workspace, and checks the version
# cargo reads for each member, scripts/workspace-version.sh's answer, the
# Cargo.lock entries, and that `cargo metadata --locked --offline` accepts the
# result. Needs cargo and jq, and no network.
.PHONY: set-workspace-version-test
set-workspace-version-test:
	./scripts/set-workspace-version-test.sh

## desktop-dev-sandbox-test: show the check desktop-dev makes on Linux letting the development app start where Chromium's sandbox can, and refusing, with the AppArmor profile to install, where it cannot
#
# scripts/desktop.sh refuses to start the development app where
# kernel.apparmor_restrict_unprivileged_userns is 1 and neither an AppArmor
# profile nor a setuid chrome-sandbox lets its Electron create user namespaces;
# this runs that check alone, never Electron, over throwaway directories
# standing in for /proc, /etc/apparmor.d and the checkout, so it answers the
# same on any host.
.PHONY: desktop-dev-sandbox-test
desktop-dev-sandbox-test:
	./scripts/desktop-dev-sandbox-test.sh

## e2e-electron-display-test: show e2e-electron choosing the current display, choosing a headless weston where there is none or the screen is blanked, and refusing, saying why, where weston is not installed
#
# scripts/e2e-electron.sh makes that choice before it builds anything; this
# runs the choice alone, never weston or Electron, with a stand-in weston and a
# stand-in loginctl, so it answers the same on any host.
.PHONY: e2e-electron-display-test
e2e-electron-display-test:
	./scripts/e2e-electron-display-test.sh

## desktop-addon-test: show that napi-addon places the addon as a new file each time, so a running development app keeps the one it loaded
#
# scripts/desktop.sh place-addon renames a fresh copy of the library over
# coffret.node rather than copying onto it; this places a stand-in library
# twice in a throwaway directory and checks that the second placement is a
# different inode holding the second library, so it needs no built addon.
.PHONY: desktop-addon-test
desktop-addon-test:
	./scripts/desktop-addon-test.sh

## desktop-restart-notice-test: show that make desktop, after installing, asks for a restart only when the installed app is running, and gives the advice anyway, without failing, where the processes cannot be listed
#
# scripts/desktop.sh install-notice prints only what `install` prints after
# installing; this runs it, on the Linux and the macOS paths, over listings of
# a stand-in ps (the installed app's processes, none, the development app's, a
# bundle's from another path) and with ps failing or missing, so it needs no
# running app.
.PHONY: desktop-restart-notice-test
desktop-restart-notice-test:
	./scripts/desktop-restart-notice-test.sh

## container-images-test: show the scripts running the MinIO and AWS CLI images docker/ pins, and pinning none of their own
#
# scripts/lib/minio.sh reads each image from the FROM line of
# docker/minio/Dockerfile and docker/aws-cli/Dockerfile, where Dependabot can
# read and update it; this sources the script, against those files and against
# broken copies in a throwaway tree, and greps for digests written elsewhere. It
# pulls nothing, so it needs no container runtime.
.PHONY: container-images-test
container-images-test:
	./scripts/container-images-test.sh

## shell-lint: shellcheck and shfmt over every shell script in the repository
#
# The scripts under scripts/ include the real-Drive targets, which run only when
# a person gives OAuth consent, so a quoting bug or an unset variable in one of
# them would otherwise wait for the next such run to be found. The script's
# header says how it finds the scripts and why it fetches both tools at pinned
# versions rather than using the PATH's; CI's `spec` job runs this same target.
# What shfmt would change is printed as a diff; apply it with the command the
# run prints beneath it.
.PHONY: shell-lint
shell-lint:
	./scripts/shell-lint.sh

## deny: ask backend/deny.toml's four questions of the dependency tree
#
# The run the `cargo-deny` job in .github/workflows/ci.yml makes, reproduced
# here — otherwise a red job is only readable as a log, and there is nowhere to
# try an allowance before proposing it. Out of `make check` for the reason
# given below.
#
# cargo-deny is not part of what rust-toolchain.toml pins, so install it once,
# at the version that job sets in CARGO_DENY_VERSION — another version can
# reach another verdict on the same tree, which is the drift the pin exists to
# stop:
#
#     cargo install cargo-deny --locked --version <CARGO_DENY_VERSION>
#
# It runs through scripts/dependency-exemptions.sh, which also fails the run
# when an advisory deny.toml ignores is past its `review-by` date or has no
# such date, and refuses a deny.toml that lets an ignored advisory matching
# nothing in the tree pass with a warning; the script's header says how.
.PHONY: deny
deny:
	./scripts/dependency-exemptions.sh deny

## audit: ask the npm registry for advisories against frontend/pnpm-lock.yaml
#
# The frontend's counterpart to `deny`: the run the `Audit` step of the
# `frontend` job in .github/workflows/ci.yml makes, reproduced here for the
# reasons `deny` is. Out of `make check` for the reason `deny` is, given below.
# That step's comment says why development and test dependencies are asked
# about too; frontend/pnpm-workspace.yaml says how an advisory is allowed. The
# pnpm that frontend/package.json pins is the one that runs this.
#
# It runs through scripts/dependency-exemptions.sh, which also fails the run
# when an exempted advisory is past its `review-by` date or has no such date,
# and when one is exempted that the lockfile no longer has an advisory for,
# which pnpm itself passes over in silence; the script's header says how. That
# needs jq.
.PHONY: audit
audit:
	./scripts/dependency-exemptions.sh audit

## dependency-exemptions-test: show deny and audit refusing an exemption past its review date, one with no or a malformed date, and one that no longer matches
#
# `make deny` and `make audit` pass on the tree as it stands, which says nothing
# about whether they would refuse anything, and they ask the network. The script
# runs the check against throwaway trees with stand-ins for cargo and pnpm and
# today's date set, so it answers the same on any day and needs no network.
.PHONY: dependency-exemptions-test
dependency-exemptions-test:
	./scripts/dependency-exemptions-test.sh

## check: full pre-PR gate — deps + interop + spec-citations + spec-rule-ids (+ its test) + field-numbers-guard (+ its test) + set-workspace-version-test + desktop-dev-sandbox-test + e2e-electron-display-test + desktop-addon-test + desktop-restart-notice-test + container-images-test + dependency-exemptions-test + shell-lint + backend fmt/build/test/clippy/default check/doc + frontend build/typecheck/test/lint
#
# `cargo check` with warnings denied, beside the clippy run, because the two
# build different things. Clippy is given `--all-targets`, so the test targets
# are built in the same run, and the features their dev-dependencies ask for —
# `coffret-usecase`'s `conformance` above all — are turned on for every build
# of that crate in it, the one a binary links included. Code that compiles, or
# compiles without a warning, only while such a feature is on never fails
# there. That is how a test-only module once shipped in a release build. This
# one builds the workspace the way a binary is built: default features,
# default targets. It has a target directory of its own because RUSTFLAGS is
# part of what cargo fingerprints a build by, and sharing `target/` with the
# clippy run would have each of the two throw the other's artifacts away on
# every gate.
#
# What this gate does not run, and what covers it instead:
#
#   - `s3-store-it`: the ObjectStore conformance suites and the device-layer
#     cases against MinIO. It needs a container runtime; CI runs it on every
#     pull request as the `s3-store` job.
#   - `e2e-it`: the explorer's journeys in a real browser against MinIO. It
#     needs a container runtime and Chromium; CI runs it as the `e2e` job.
#   - `e2e-electron`: the desktop app's journey in the Electron app against
#     MinIO. It needs a container runtime and a display that draws, or weston
#     to start a headless one; CI runs it in the `e2e` job too, under xvfb-run.
#   - `drive-store-it`, `drive-round-trip-it`, `drive-index-layout-it`: the
#     same contracts and journeys against a real Google Drive account. They need
#     a person's OAuth consent and an account to spend, so nothing runs them
#     unattended, CI included; they are run by hand, each described at its own
#     target above. What stands for them here is the gateway's own cases over
#     its scripted transport, the ObjectStore, commit and sync suites over
#     `InMemoryMintingStore`, a double of Drive's minted ids, and the device
#     layer's cases that create and join a Library through a stub one.
#   - `deny` and `audit`: see below.
#
# `cargo doc` is here and not only in CI because a broken intra-doc link is the
# one failure mode a documentation-only change has, and the doc comments in this
# workspace carry the reasoning behind most of its decisions. RUSTDOCFLAGS is
# what makes a warning fail: rustdoc exits zero having printed one, and a step
# that prints a warning and succeeds is the same silence with more output.
# `--no-deps` keeps it to this workspace — a dependency's own rustdoc is not
# ours to fix.
#
# `cargo build --locked` rather than plain `cargo build`, which is what the CI
# step runs: a Cargo.lock a manifest edit has outgrown should stop this gate,
# not be quietly rewritten here and rejected on the pull request.
#
# Deliberately not `--document-private-items`. The two levels catch different
# things and neither contains the other: only the default level reports public
# documentation that links to a private item, which is what put this here.
# Private items' own links go unchecked in exchange, and asking for them today
# reports 38 further warnings — 19 `mod@` ambiguities between a function and the
# module of the same name, 18 redundant explicit link targets, and one
# unresolved link — so turning that on is a cleanup of its own rather than part
# of installing the guard.
#
# The second `cargo doc` builds `coffret-usecase` again with every feature on.
# The workspace build compiles it without its conformance features (no crate
# that is built for docs turns them on outside its dev-dependencies), so the
# doc comments of the contract suites — which carry most of the reasoning behind
# what each case asserts — would otherwise never be rendered, and a link in them
# that stopped resolving would pass unseen.
#
# `cargo deny` is deliberately absent. It fetches the RustSec advisory database,
# so it costs a network round trip on a run that otherwise needs none, and it
# answers a question that changes when an advisory is published rather than when
# this checkout does. CI runs it on every pull request instead — see the
# `cargo-deny` job in .github/workflows/ci.yml, and backend/deny.toml for what
# it asks — and `make deny` above runs that same check here, for when there is
# a reason to.
#
# `pnpm audit` is absent for the same reasons: it sends the lockfile's packages
# to the npm registry and answers from the advisories published there, which
# move without this checkout moving. The `frontend` job in CI runs it, and
# `make audit` above runs it here.
.PHONY: check
check: deps interop spec-citations spec-rule-ids spec-rule-ids-test field-numbers-guard field-numbers-guard-test set-workspace-version-test desktop-dev-sandbox-test e2e-electron-display-test desktop-addon-test desktop-restart-notice-test container-images-test dependency-exemptions-test shell-lint
	cd backend && cargo fmt --all -- --check && cargo build --locked && cargo test && cargo clippy --all-targets -- -D warnings && RUSTFLAGS="-D warnings" cargo check --locked --workspace --target-dir target/default-check && RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace && RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p coffret-usecase --all-features
	cd frontend && pnpm -r build && pnpm -r typecheck && pnpm -r test && pnpm -r lint
