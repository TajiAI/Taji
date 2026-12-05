# Security

Taji trusts you and the processes you run; it does not trust your agent, the window's page, a process plugin or an installed plugin's pane. One kernel process, `taji`, holds every key, token and outbound connection, and each untrusted caller reaches it only through a boundary: a scoped token, the vault, the OS sandbox. This page tells you what each boundary stops, what it does not, and the test that holds each claim. To report a vulnerability, see [SECURITY.md](../../SECURITY.md).

## Who does Taji trust?

```mermaid
flowchart LR
  you["You"] -->|"by-hand token"| win["Window"]
  win -->|"page and sheet tokens"| kern["Kernel"]
  agent["Your agent"] -->|"agent token"| kern
  local["Local scripts"] -->|"local token"| kern
  kern --- vault[("Vault")]
  kern -->|"stdio"| proc["Process plugin, sandboxed"]
  frame["Installed pane, framed"] -->|"host bridge"| win
  kern -->|"keys, to their vendor"| vendors["Vendors"]
```

Read it from the left. Your hand in the window carries the only token that approves. The window's page and sheet, your agent and your local scripts each reach the kernel with a token of their own scope. The kernel alone opens the vault and sends a key, and only to its vendor. A process plugin holds no token: it speaks to the kernel over stdio from inside the OS sandbox. An installed pane runs in a sandboxed frame and hears the kernel only through the window.

| Trusted | Not trusted |
|---|---|
| You and your account's OS processes | External MCP agents |
| The kernel binary | The web page (`/app/`) |
| Compiled-in (tier 1) plugins, which run in the kernel's process, unsandboxed, under build-time grants ([the plugin platform](plugins.md)) | Process (tier 2) plugins |
| | Installed plugins' frames (`/plugin/<id>/frame`) |

## How does the kernel know who is calling?

By the token in `x-taji-token`, and nothing else. The kernel trusts no caller-supplied identity header. On the local wire (`127.0.0.1`) each token is random and new every launch (`engine/crates/taji/src/wire/mod.rs`, [the wire reference](../reference/wire.md)).

| Token | Where it lives | Who holds it |
|---|---|---|
| `local` | `<state dir>/wire-token` (`0600`) | `taji ui`, `taji-link`, the window's main process, your local scripts |
| `agent` | `<state dir>/agent-token` (`0600`) | the MCP bridge |
| `page` | in memory, bought with a single-use 60-second nonce (`POST /app/token`) | the window's page |
| `sheet` | in memory, bought with a nonce only the main process can buy (`ui/sheet` admits `local` alone) | the sheet (`window/src/sheet.ts`) |
| by-hand | in memory, an elevated `page` token bought with the window key the kernel passes on stdin when it starts the window (`POST /verb/ui/window`) | the window you launched |

With `TAJI_UI_DIR` the kernel starts the window unkeyed, so its page holds a plain `page` token (`engine/crates/taji/src/wire/tests.rs`: `ui_window_spawns_the_window_keyed_on_stdin_with_its_own_env`, `a_kernel_with_a_ui_dir_spawns_it_unkeyed`).

Every `0600` on this page is Unix. On Windows a file takes its directory's ACL: owner-only under the default `%LOCALAPPDATA%\Taji`, but not under a `TAJI_STATE_DIR` or `TAJI_HOME` elsewhere.

Process plugins hold no wire token and never dial the wire. They read the hub only by a grant-checked stdio `ask`.

## What can each token do?

Every `POST` route checks the caller's scope against `engine/crates/taji/src/wire/routes.rs` before any handler runs (`the_agent_reaches_no_human_verb`, `the_page_is_refused_what_the_sheet_holds`).

Your agent's token is also budgeted: 600 reads (`GET`) and 120 other requests a sliding minute (`engine/crates/taji/src/wire/agents.rs`). A call refused its scope still counts. Past either budget the answer is `429 rate_limited` with `rest_after` (`engine/crates/taji/src/wire/tests.rs`: `the_agents_reads_past_its_budget_are_refused_naming_the_release`, `the_agents_writes_are_budgeted_apart_from_its_reads`, `an_agent_call_refused_its_scope_still_counts`, `no_other_token_is_budgeted`, `a_spent_budget_admits_again_once_its_window_slides`). No other token is budgeted.

## What waits for your approval?

While an account's approvals are on, a send from the `local`, `agent` or unkeyed `page` token waits or is refused. Only a by-hand token approves. An account parks at most `PENDING_MAX` (5) approvals (`engine/crates/taji/src/wire/approvals.rs`). Approvals turn off by hand alone, and on by anyone (`engine/crates/taji/src/wire/tests.rs`: `a_local_send_is_held_where_approvals_are_on`, `routing_a_live_row_waits_unless_by_hand`, `only_a_by_hand_token_approves`, `approvals_turn_off_by_hand_alone_and_on_by_anyone`, `an_agents_withdrawal_of_a_protective_exit_waits_for_approval`, `a_plain_pages_send_is_refused_saying_reopen_taji`; `engine/crates/taji/src/wire/routes.rs`: `every_trading_row_is_gated_unless_named`). [The order path](orders.md) shows where an order waits, and [0008](../decisions/0008-live-orders-wait-for-approval.md) says why.

## Where do you type a key, and where is it kept?

You type a key in the sheet: an isolated `WebContentsView` for secrets and install consent that the page cannot script, cover or call. It has its own in-memory Electron partition and runs no plugin code (`ui/src/boundaries.test.ts`). The window's title says "Taji is asking" only while the sheet shows with keyboard focus (`window/test/sheet.test.ts`; `engine/crates/taji/scripts/frame_gate.sh`, row `trust`).

No MCP tool takes a key, except one your agent made in a guided flow, which `flow/secret` carries to the sheet. The page is refused the secret-entry verbs (`engine/crates/taji/src/wire/routes.rs`), and process plugins get only markers ([0005](../decisions/0005-no-key-reaches-a-client.md)).

Provider keys and credentials live in `<state dir>/secrets/vault.taji` (`0600`), not the OS keychain. `engine/crates/taji-secrets` (`#![forbid(unsafe_code)]`) keeps it:

- **Records.** A random 32-byte per-vault data key (DEK) encrypts each record with XChaCha20-Poly1305 and a 24-byte random nonce (`engine/crates/taji-secrets/src/envelope.rs`). The `provider` id is the record's AAD (`engine/crates/taji-secrets/src/format.rs`), so Taji checks a key's presence without a prompt or a decryption (`engine/crates/taji-secrets/src/vault.rs`: `VaultHandle::present`).
- **Key slots.** The password slot wraps the DEK in `K_wrap = Argon2id(password, salt)`, with the header prefix as AAD (`engine/crates/taji-secrets/src/kdf.rs`: `PROD_M_COST_KIB` 64 MiB, `PROD_T_COST` 3, `PROD_P_COST` 2). An optional device slot wraps it by `HKDF-SHA256` over a 32-byte device sensor secret (`engine/crates/taji-secrets/src/device.rs`).
- **Memory.** The vault's keys, passwords, DEKs and Argon2id buffer are zeroized on drop (`engine/crates/taji-secrets/src/kdf.rs`, `engine/crates/taji-secrets/src/tests.rs`). Locking zeroizes the DEK.
- **Integrity.** Live accounts' `approved` and `approvals` flags live outside the vault, so each carries a DEK-derived HKDF-SHA256 MAC (`UnlockedVault::mac`).

## How does a plugin sign in without seeing your key?

Through the kernel's relay. A process plugin that declares `[sign_in]` sees only opaque markers (`taji-ref-<32 hex>`, in its `hello`). The relay (`engine/crates/taji-host/src/relay.rs`) swaps each marker for its real secret on the way out to the `[sign_in] hosts`, and redacts the secret back to its marker on the way in, across chunk boundaries (`engine/crates/taji-host/tests/process.rs`: `the_hello_never_carries_access_token`; `engine/crates/taji-host/tests/relay.rs`: `a_marker_in_a_query_a_header_and_a_body_reaches_the_vendor_as_its_value`, `an_echoed_value_reaches_the_plugin_as_its_marker`, `a_value_split_across_two_parts_reaches_the_plugin_as_its_marker`).

The relay refuses a marker sent toward an undeclared host or on a `POST` route the plugin's rule does not admit (`engine/crates/taji-host/tests/relay.rs`: `a_marker_toward_an_undeclared_host_sends_nothing`, `a_marker_in_a_post_off_the_rule_sends_nothing`). A `seal` response caps at 8 MiB (`a_ninth_socket_and_a_body_over_8_mib_are_refused`).

A `400` or `401` on token refresh unlinks the login, lapses its streams and clears its markers (`engine/crates/taji-host/tests/process.rs`: `a_refused_refresh_forgets_lapses_and_recycles`; `engine/crates/taji-open/tests/signs_in.rs`: `a_refused_refresh_unlinks`).

## What stops a process plugin?

The OS sandbox. Every tier 2 plugin runs in one (`engine/crates/taji-host/src/sandbox.rs`, `engine/crates/taji-host/src/process.rs`), and none runs until the sandbox proves itself. Before any spawn, a probe and a canary (`taji __canary`), run under the plugin policy behind a proxy that admits no host, must fail all 14 `sandbox::CHECKS`:

- reading the sentinel, `taji.lock`, `wire-token`, `agent-token` and `secrets/vault.taji`;
- writing `$HOME/../escape`;
- DNS, UDP, and raw TCP to `1.1.1.1:443`, the private `192.168.1.1:80` and a loopback listener;
- loopback ICMP;
- inheriting file descriptors past 2;
- a proxy `CONNECT example.com:443`, which must be refused and logged.

A failed probe or canary refuses every process row (`no sandbox …`) and spawns nothing (`engine/crates/taji/src/plugin.rs`: `a_shut_gate_refuses_every_process_row_with_its_sentence_and_spawns_nothing`; `engine/crates/taji-host/tests/process.rs`: `a_shut_gate_spawns_nothing`). A release build cannot skip the gate: `Backend::Unsandboxed` compiles only under `debug_assertions` (`engine/crates/taji-host/src/sandbox.rs`).

On every OS, the sandbox holds these:

- **Files.** A process reads only its code directory, the Python runtime and its lock-synced environment, and writes only `<state dir>/plugins/<id>/{data,tmp}`. Its `run[0]` must lie in its directory (`engine/crates/taji-host/tests/process.rs`: `a_program_outside_its_directory_is_refused`). A program it starts meets only the OS policy.
- **Descriptors.** File descriptors past 2 without `FD_CLOEXEC` close before the spawn (`engine/crates/taji-host/tests/sandbox.rs`: `a_descriptor_the_kernel_left_open_is_closed_in_the_child`).
- **Lifecycle.** A crash restarts after a backoff, and five exits in 10 minutes disable the plugin. A hung call answers `504`. Boot reaps orphans (`engine/crates/taji-host/tests/process.rs`: `a_crash_restarts_after_its_backoff_and_the_fifth_exit_turns_it_off`, `a_hung_call_answers_504_and_the_next_still_answers`, `stop_leaves_no_pid_and_reap_kills_a_left_child`).
- **Egress.** A plugin with `[grants] net.hosts` or `[sign_in]` gets only its own `127.0.0.1` proxy (`engine/crates/taji-host/src/proxy.rs`). The proxy tunnels only declared public hosts, never Taji's ports. Every other plugin gets no network (`engine/crates/taji-host/tests/proxy.rs`: `an_undeclared_host_is_refused_403_naming_the_line_and_logged`, `a_never_port_is_refused_though_declared`).
- **Install.** Installing checks the `ed25519`-signed registry index, the consent digest and the package's SHA-256. Boot re-checks only the consent lines against the record (`engine/crates/taji/src/install.rs`: `recorded`, `a_wrong_digest_answers_the_lines_and_digest`, `the_digest_moves_with_any_line_and_the_sha`, `a_record_whose_package_drifted_boots_enabled_false`, `another_publisher_asks_every_line`; `engine/crates/taji/scripts/plugin_install_gate.sh`).

### Which hosts can a plugin never reach?

A compiled-in venue's. A plugin that could reach a venue's host could place orders outside the venue arm, its approvals and its journal, so Taji refuses:

- a compiled-in venue's host in `[sign_in] hosts` or `net.hosts`: `409 claim`, at install and at boot;
- an installed plugin's loopback or private IP literal: `409 manifest`;
- a venue arm beside an agent-callable verb;
- to every process plugin, a compiled-in venue's local order endpoint: the IB Gateway's default ports on loopback, at boot and at the proxy's `CONNECT`, and the Gateway a link sealed, at `CONNECT` once the vault opens.

The tests: `engine/crates/taji/src/install.rs`: `a_venue_host_in_sign_in_or_net_hosts_is_claim`, `a_loopback_or_private_literal_is_refused_to_an_installed_plugin`; `engine/crates/taji/src/plugin.rs`: `a_venue_arm_beside_an_agent_verb_is_refused`, `a_venues_local_endpoint_is_refused_to_a_dev_plugin`; `engine/crates/taji-host/src/proxy.rs`: `a_venue_endpoint_is_refused_on_its_port_by_any_local_address`; `engine/crates/taji/src/kernel.rs`: `a_sealed_gateway_is_refused_at_connect`.

### On macOS: Seatbelt, macOS 26 or later

`mxc-sdk` enforces filesystem allowlists, a cleared environment, an exact `argv` and a network that reaches only the loopback proxy (`engine/crates/taji-host/tests/sandbox.rs`: `the_canary_holds_under_the_proxied_policy`, `unconfined_the_canary_opens_what_a_hole_would`, `a_canary_granted_the_state_dir_fails_naming_the_check`, `a_state_dir_without_its_lock_fails_naming_it_and_no_vault_holds`, `a_spawned_child_sees_only_the_policys_env`, `a_confined_child_gets_its_argv_exactly`). Its baseline permits file metadata queries, sandboxed child binaries, and reads under `/System`, `/Library`, `/usr`, `/bin`, `/sbin` and `/private/etc`.

Seatbelt blocks `trustd`, so a proxied process trusts `SSL_CERT_FILE` alone (`/private/etc/ssl/cert.pem`; `engine/crates/taji-host/tests/python.rs`: `a_proxied_worker_checks_tls_against_the_system_roots_file`).

### On Linux: Bubblewrap

`/etc` and the system trees are read-only, and programs there may run. Seccomp covers socket families and `io_uring` only. Nested user namespaces, `mount` and the keyring calls (`add_key`, `keyctl`) stay open, so a Linux kernel bug reached through them is not stopped; the fix is owed upstream, in `mxc`.

The sandbox needs `bwrap`, `slirp4netns`, `iptables`, `ip` and unprivileged user namespaces, or the gate shuts (`engine/crates/taji-host/src/sandbox.rs`: `sandbox::probe`). It exempts the `--userns` descriptor that `bwrap` 0.11 leaves open (`inherited`).

`cargo test --locked -p taji-host --test sandbox` passes 10/10 non-root on Debian 13, with `/usr/sbin` on `PATH`. Ubuntu 24.04 is untested: CI runs the suite there only after `sudo sysctl -w kernel.apparmor_restrict_unprivileged_userns=0` (`.github/workflows/ci.yml`), so Ubuntu's default AppArmor is unmeasured.

### On Windows: ProcessContainer, Windows 11 24H2 build 26100.9278 or later

The sandbox needs `mxc-sdk`'s ProcessContainer at `BaseContainer` (`floor`), or the gate shuts. It enforces filesystem allowlists and an exact `argv`.

A proxied process's loopback grant opens only its proxy's port, but its `privateNetworkClientServer` capability also reaches the resolver and any private network; the canary's DNS and private-address checks are exempt there. So an installed plugin with `net.hosts` or `[sign_in]` is refused on Windows (`engine/crates/taji-host/tests/sandbox.rs`: `an_installed_plugin_with_a_proxy_is_refused_under_processcontainer`).

Win32k stays unlocked: the kernel and bundled CPython's `libcrypto-3.dll` (`ssl`) import `user32.dll`, whose DLL init fails when it is locked. The job bars the clipboard and input injection.

Stopping a process, or killing its host, ends its children and clears its container's `LOCALAPPDATA` and temp (`engine/crates/taji-host/tests/sandbox.rs`: `stop_leaves_no_grandchild`, `a_killed_host_leaves_no_child`, `a_spawned_child_sees_only_the_policys_env`, `a_confined_child_writes_in_its_temp_dir`; `.github/workflows/platforms.yml` runs them on Windows arm64, nightly and before a release).

## What can an indicator script do?

More than a plugin can, so read one as code you run. Indicator scripts run as TypeScript in one V8 isolate (V8 15.2.124.1 under `v8` 152.2.0) on a kernel thread (`engine/crates/taji-script/src/lane.rs`), unsandboxed, beside the vault's keys, the wire token and live brokerage sessions. That covers an agent's script from `indicators/write` (its own, or converted from Pine) and a process plugin's `[[kernel.indicators]]`.

- **What bounds it.** A CPU budget on the lane's thread (1 s to compile, run history, a check or a test; 50 ms an instance or a step) and a 256 MB heap fault the script, not the kernel (`a_turbofan_fill_loop_is_a_budget_fault`). `ta`'s wasm memory, outside that heap, stops at 64 MiB. The budget asks V8 to terminate, so it holds only while V8 obeys. TurboFan, whose loops ignored it (rusty_v8#2088), is off. The lane is not `--jitless`, because `ta` is wasm.
- **What does not contain it.** Without V8's heap sandbox or pointer compression, a script that exploits a V8 memory-safety bug runs native code as the kernel, past the plugin sandbox and the wire's scopes. The pinned V8 lacks the 45 later 15.2-branch merges (36 V8 CVEs, two exploited in the wild, as of 2026-11-26), and no `v8` release has them. Read an agent's or a plugin's indicator before it draws.
- **Not built yet.** A sandboxed child-process lane that `Lane::ask` kills and respawns.

## What can an installed pane reach?

An installed plugin's window half runs in a sandboxed iframe (`GET /plugin/<id>/frame`), in Taji's window or on a paired phone. The frame has an opaque origin, no token and `connect-src 'none'`. It loads assets only from its `ui/` bundle, its mark, `/app/frame/kit.css` and the door's own `/app/logo/` (`engine/crates/taji/src/wire/plugin_ui.rs`).

In Taji's window, Electron disables non-proxied WebRTC UDP, routes Chromium's resolver to `~NOTFOUND` except `127.0.0.1`, and proxies the page through the kernel, so external WebRTC TCP fails (`window/src/main.ts`; `engine/crates/taji/scripts/frame_gate.sh`, row `contained`). On a phone, the browser alone contains the frame. No browser enforces CSP `webrtc`, so there WebRTC and its lookups reach the internet, the local network and the tailnet, carrying anything the plugin's manifest lets it read. The page's `default-src 'self'` keeps navigation on the phone's origin.

A framed pane hears `/ws/live` only through the host bridge, which filters `changed` and `failed` paths to the frame's floor and strips `link`, `rate_limits` and trading state. It cannot trade: an order's stage, place, cancel, close and reverse are refused `scope` (`packages/plugin/frame/host.test.ts`: `an order's stage, place, cancel, close and reverse are refused scope, and the wire hears none of them`).

## Who reaches your agent through a channel?

You alone. A linked chat channel is an authenticated remote into the conversation: a card reply runs with the card's permissions, which can be a shell command, or an order where approvals are off. Only the owner, bound once by a pairing code, reaches the agent; anyone else's message drops unanswered (`engine/crates/taji/src/wire/channels.rs`: `only_the_owner_reaches_the_agent`). The channel's credentials seal in the vault as `channel_<id>`; the owner's id is in `<state dir>/channels.json` (`0600`).

## What does a voice call send, and to whom?

Voice is the one model Taji calls ([0002](../decisions/0002-taji-embeds-no-model.md)). It runs over a provider socket the kernel holds, and only `/app/`'s document may ask for the microphone. Its six tools (`engine/crates/taji-plugin/src/voice.rs`: `Tool`) answer no card. Only a turn your speech began may send, stop, open a desk, switch progress on or hang up (`engine/crates/taji/src/wire/voice.rs`: `a_turn_a_tell_began_may_read_and_nothing_else`). Anything the microphone hears, played replies included, can trigger a request, so the agent reads orders back and approvals hold them.

**The provider hears** your microphone for as long as the call runs, and transcribes it. While Mute mic is on it hears zeros of the same length, so a muted call stays open (`ui/src/agent/voice.ts`). It is also told, in `Tell` lines the kernel writes (`engine/crates/taji/src/wire/voice.rs`):

- an answer, up to `ANSWER_CHARS` (1,000) characters, code and tables replaced by a placeholder, headed by the request's first 80 characters;
- a card's line, up to `CARD_BODY_CHARS`, or a question the agent asks, either of which can name an order's symbol, side, quantity and price;
- the first 200 characters of a message you typed into the conversation;
- a progress step: a plan entry's first 80 characters, or a phrase for the kind of tool call, never a tool call's title, which can hold a path or a token;
- the last 80 characters the voice said before a reconnect cut it.

Its `read` tool returns the conversation's last six messages, 400 characters each, and `open_desk` can return your desks' names. After an OpenAI reconnect, the fresh session is told the call's last 12 lines (2,000 characters) and given back up to 10 s of unanswered microphone audio (`plugins/openai/src/lib.rs`: `State::earlier`, `State::replay`). Gemini resumes on its own handle, and Taji resends nothing.

**The agent receives** what the voice's `send` writes, with `<voice_instructions>` on the first send to each conversation in a call. It also receives the lines said since its last request as a `<voice_transcript>`, 12 lines and 2,000 characters at most, a reply you cut only as far as you heard it (`Session::lines`). When the call ends, the lines said after the last request reach the conversation's next prompt as one `taji://voice` mention (`Agent::aside`, held in memory, 32 KiB at most).

Nothing logs audio or transcripts (the `//!` heads of `wire/voice.rs` and both arms). The kernel holds the lines only while the call runs; the window keeps its transcript card until you dismiss it or reload.

## How does Remote Control reach your phone?

Through a second door, apart from the loopback wire (`engine/crates/taji/src/wire/remote.rs`). A paired phone is the window over the internet. The list of how that door holds lives only in [Tailscale's behaviour and limits](../../plugins/tailscale/README.md#behaviour-and-limits).

## What does Taji contact before you link a key?

With no vendor key linked, Taji contacts only these:

| Host | When, and what it learns |
|---|---|
| Yahoo Finance | at boot, for the default chart and live quotes (`plugins/yahoo/src/lib.rs`: `HOSTS`; `plugins/yahoo/src/stream.rs`: `URL`) |
| `https://logos.taji.is`, the logo relay (`engine/crates/taji/src/wire/app.rs`) | for symbol logos; it sees your IP and every symbol drawn, positions and order tickets included. `TAJI_LOGO_URL=` empty turns it off |
| `registry.npmjs.org`, via `npm ci` | once per adapter version, with Node 22+ on `PATH`: opening the window warm-starts Claude Code's adapter before any conversation, and a `claude` or `codex` adapter installs its own (`engine/crates/taji/src/agent.rs`: `warm`) |
| SEC and Cboe | on a filings read or a Cboe daily history read (`plugins/edgar/src/lib.rs`: `HOSTS`; `plugins/cboe-daily/src/lib.rs`: `HOST`) |
| `pypi.org`, `files.pythonhosted.org` | once per Python environment (`engine/crates/taji-host/src/python.rs`: `PYPI`) |
| `https://api.github.com/repos/TajiAI/Taji/releases/latest`, the update notice, set by the installers' build | a bare GET at boot and every 24 h, carrying only `User-Agent: taji/<version>` and `Accept`, installing nothing. A source build, or `"update_url": ""`, asks nothing; `TAJI_NO_UPDATE_CHECK=1` turns it off (`engine/crates/taji/src/update.rs`: `each_answer_settles_the_node_and_frames_update_when_it_moves`, `no_update_url_fetches_nothing_and_shows_no_notice`) |
| your `report_url` | only with `report_url` set and the report confirmed (`engine/crates/taji/src/report.rs`: `no_report_url_is_409_naming_the_setting_and_posts_nothing`) |

## What do you take on yourself?

These boundaries are yours to keep, before you link a channel or run local code you did not write. The controls are in [the agent guide](../guide/agent.md).

- **Linked channels.** WhatsApp runs via Baileys `7.0.0-rc14` (`plugins/whatsapp/sidecar/package.json`), with its session state in `<state dir>/whatsapp/`, and each open fetches Baileys' current version from GitHub (`plugins/whatsapp/sidecar/main.ts`). WhatsApp's terms forbid unofficial clients, so you risk a ban. The sidecar's Signal crypto is upstream code Taji has not reviewed: `libsignal` 6.0.0 rests on `curve25519-js` 0.0.4 (2019, one maintainer), and Baileys on an unattested WASM, `whatsapp-rust-bridge` 0.5.4 (`pnpm-lock.yaml`). iMessage (`plugins/imessage/src/lib.rs`) reads `~/Library/Messages/chat.db` with Full Disk Access, which lets Taji read any file your macOS user can.
- **`TAJI_PLUGINS`.** A plugin run from it escapes the public-only host rule, so it may name a loopback or private literal and reach that listener through Taji's proxy, outside the Policy gate, approvals and the journal. An IB Gateway on its default ports, or where its link sealed it, is refused to it; until the vault opens, only the default ports are. Run only plugins you wrote or read.
- **Same-user processes.** Any process under your account, your agent's shell included, can read `wire-token` (`taji-cli --wire-token`), drive the window by OS accessibility, debug an unsigned Electron build, or modify Taji's checkout.
- **External links.** The window opens https URLs from served link forms, asks before other https URLs, and refuses the rest and any URL carrying credentials (`window/src/allowed.ts`).

## What does Taji not protect yet?

Each item below is a gap the boundaries above leave open today.

- **Memory**: with no `mlockall` or `RLIMIT_CORE` limit, an unlocked DEK can reach swap or a core dump (`engine/crates/taji-secrets/src/lib.rs`). Decrypted provider credentials and channel and voice keys are plain `String`s, never zeroized, alive past a lock until exit (`engine/crates/taji-secrets/src/pair.rs`).
- **Unknown brokers**: consent warnings flag `[sign_in] posts` prefixes as order-capable (`engine/crates/taji/src/install.rs`: `lines_name_every_grant`), but a process plugin can trade through an unknown broker's key by `posts` or a relayed WebSocket.
- **Unheld acts**: plugin verbs never wait for approval. Neither do `orders/{order}/cancel`, `orders/cancel_all` and `plans/disarm`, except your agent's withdrawing a protective exit while approvals are on ([0008](../decisions/0008-live-orders-wait-for-approval.md)). Paper, simulated and approvals-off accounts execute any admitted token's sends. So an agent steered by text it read (`DESK.md`, a desk note, whose author is forgeable, filings, news, plugin output, messages) can send these; with approvals off it can cancel resting stops and disarm Taji-held exits, leaving shares unprotected. The reply says so, and each cancel lands in `read/events`.
- **Plain page token**: one bought without the window key (a `TAJI_UI_DIR` window, or a keyless `ui/open`) passes as by-hand except at the trading gates, so it can change settings the agent token must ask for.
- **Registration probe**: `data/register` lets the page and agent tokens probe any path, read back a CSV's header and first bad line, and copy a non-CSV file from outside the state dir into the store (`engine/crates/taji/src/wire/register.rs`).
- **Website detection**: any website can detect a running Taji and its port, and trigger logo fetches, through the tokenless `/app/` (`engine/crates/taji/src/wire/app.rs`), unless the browser's Local Network Access blocks it (Chrome and Firefox do; Safari does not).
- **Robinhood sign-in**: it opens an unauthenticated Chrome debugging port on `127.0.0.1` for up to 5 minutes (`agent/src/mcp/robinhood.ts`), which another user on a shared Mac can reach.
- **Adapters**: all six run outside the plugin sandbox, on an allowlisted environment and your vendor login (`engine/crates/taji/src/agent.rs`). Claude Code's and Codex's are installed from Taji's lockfiles with scripts off (Codex runs in its own sandbox). Antigravity, Grok, Cursor and Muse are your own CLIs on `PATH`, which Taji does not install or review. Cursor loads your `~/.cursor/mcp.json` servers beside Taji's, and Muse's isolation from your setup is unmeasured.
- **Frames**: a framed pane can reach loopback or link-local ports by WebRTC, probe symbol interest by `/app/logo/<category>/<symbol>` (`engine/crates/taji/src/wire/app.rs`), spoof UI forms in its frame, or infer activity from `/ws/live` sequence numbers and timing. In full screen, or under a titlebar-less window manager, the sheet's cue hides until the pointer reaches the top edge.
- **Sandbox and proxy**: `schema/taji.json` validates output shape, not accuracy, and plugin CPU, memory and home disk are unbounded. On macOS an orphaned grandchild that called `setsid` keeps Seatbelt permission for its dead proxy's port, and the rule permits `[::1]:P` and UDP to `P`. The egress proxy's `public` check passes the 6to4 and Teredo IPv6 ranges, and it resolves declared names without a trailing dot (`engine/crates/taji-host/src/proxy.rs`).
- **Relay and vault**: the relay carries at most one `Sec-WebSocket-Protocol`, without returning the vendor's pick, and refuses chunked request bodies with `411` (`engine/crates/taji-host/src/relay.rs`). `POST /verb/link/vault/mint` echoes the password in its body (`engine/crates/taji/src/wire/mod.rs`). FRED redaction masks only 32-character lowercase alphanumerics, so a mistyped key shows in errors (`plugins/fred/src/lib.rs`). OAuth authorize URLs on `link.linking.url` carry the non-secret client id. WebSocket frames and bridge-only calls (`wait`) are unbudgeted.
- **Remote availability**: 16 sources with 16 slow tokenless forwards each fill the tokenless pool, refusing sign-ins, pages and sockets. About 67 sources at the tokenless rate fill the 10,000-entry challenge queue in its 5-minute window, evicting a pending sign-in or pairing (`engine/crates/taji/src/wire/remote.rs`: `CEREMONIES`).
- **Ignored advisories**: `deny.toml` ignores `quick-xml` 0.39's (`RUSTSEC-2026-0194`, `RUSTSEC-2026-0195`, on XML paths Taji's Parquet scans never use) and the unmaintained-crate ones (`bincode`, `chrono`, `chrono-tz`, `humantime`, `paste`).

## See also

- [Architecture](overview.md): processes, clients, boundaries, platforms.
- [The order path](orders.md): where an order waits for approval.
- [The plugin platform](plugins.md): how plugins are composed, loaded and hosted.
- [Connect your agent](../guide/agent.md): what your agent can and cannot do, and how you bound it.
- [0005](../decisions/0005-no-key-reaches-a-client.md): why no key reaches a client.
- [SECURITY.md](../../SECURITY.md): how to report a vulnerability, and what is in scope.
