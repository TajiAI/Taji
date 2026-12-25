# Contributing

## Issues

Welcome: a bug with steps to reproduce it, a docs gap, a plugin the platform cannot express. Forms: `.github/ISSUE_TEMPLATE/bug.yml` for a bug, `request.yml` for a feature, provider, plugin or docs request. A vulnerability goes to `SECURITY.md`. Discussion: [Discord](https://discord.gg/xSPSSp3VFb).

## Pull requests

Welcome. A fix, a docs change or a small feature can come straight as a pull request; a new feature, provider, plugin, or a change to the API (below) opens an issue first, so the shape is agreed before the code. One change per pull request, held to `AGENTS.md`'s rules: a bug fix carries a regression test seen failing first, and what your change makes false is deleted in the same change. `ci-pass` is the one check that must be green. A maintainer approves each run of an outside contributor's workflows before its checks start, and merges; if nothing happens in a week, comment. Pull requests are squash-merged, so `main` stays one commit per change. What you contribute is licensed under Apache-2.0, as its section 5 provides.

## Changes

[Build from source](docs/guide/install.md) sets up a checkout, [Checks a change needs](docs/contribute/testing.md) says what to run before you push, and `AGENTS.md` holds every command and the repository's rules.

## Agent-written contributions

Use any agent, but what you send is yours: you ran it, understand it, and can answer for it without the agent. A report states, in your own words, what you observed and the commands that reproduce it. We close a report we cannot reproduce; comment with steps and we reopen it. Fabricated findings get the sender blocked. Nothing is accepted from an agent acting alone, unread by a person, pull requests included. A pull request names the agents that took part and what they wrote; its template asks.

## API changes

Taji's API is `schema/wire.json` (the wire, OpenAPI 3.1, generated from the kernel's routes and answer types) and `schema/taji.json` (the plugin contract). `git log -p -- schema/` lists every change; `docs/reference/compatibility.md` says which break a client. A change is never a side effect of other work. An issue asking for one names the route, word or member, its platform product or interface, and a second provider to fill it. A new route's answer and body are types in `engine/crates/taji/src/wire/answers.rs`. Changes are held to the decisions in `docs/decisions/`. A change that stops a tool an earlier release left (`engine/crates/taji/tests/fixtures/made/<version>/`) is fixed in the kernel or the SDK: never edit a frozen tool to pass.

## Dependencies

A direct dependency stays at its latest stable release; a transitive one at the newest version its parent's latest release admits, raised past that only to clear an advisory (Cargo, npm, the Go sidecar). `cargo update --dry-run`, in the root and `substrate/`, reports nothing when the locks are current; `--verbose` lists what a parent holds back.

## Maintainers

The maintainers decide what is accepted and released, and hold repository admin, the release key in `.github/allowed_signers` and the project inbox `SECURITY.md` names, which answers its reports and `CODE_OF_CONDUCT.md`'s.

## Plugins

Plugin authors: `docs/plugins/README.md`. A vendor that objects to a plugin writes to the inbox `SECURITY.md` names; it is withdrawn in a patch release, named in `CHANGELOG.md`.

## Releases

A release is a tag `vX.Y.Z` on `main`, signed with a key in `.github/allowed_signers`, and a GitHub release whose notes are that version's `CHANGELOG.md` section. `engine/crates/taji/scripts/tag.sh` cuts one and prints its publishing steps; its header has the checks. The commit that sets the version also runs `cargo test -p taji --lib made::write_this_releases_tools -- --ignored` and adds the folder it writes. While at 0.x any release may break a client; `docs/reference/compatibility.md` says how the wire and the plugin contract are versioned. The name and icon: `TRADEMARK.md`.

A bad release is not edited: delete the draft, or, once published, cut the next patch with a `CHANGELOG.md` section saying it supersedes it. To rotate the signing key, give `.github/allowed_signers` the new key's line with `valid-after="YYYYMMDD"` and the old line `valid-before` of that date, in a commit the old key signs; a leaked key is rotated the same day. Checking an older release then needs its date, `ssh-keygen -Y verify ... -Overify-time=YYYYMMDD`, else its signature fails; `git tag -v` applies the tag's own date.
