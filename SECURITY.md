# Security

Report a vulnerability through GitHub private vulnerability reporting: https://github.com/TajiAI/Taji/security/advisories/new, or without a GitHub account to taji@taji.is, "security" in the subject. Never in a public issue or on Discord.

You will get an acknowledgement within 48 hours and an assessment within 7 days. A confirmed vulnerability is fixed on `main` and in the next release, a critical one (an approvals bypass or a key leaving the vault) within 30 days, then published as a GitHub security advisory that credits you unless you ask otherwise. Give us 90 days from your report before publishing it yourself; we will tell you if a fix needs longer.

Test only on your own machine, against `taji_sim` or a paper or sandbox account that is yours. Never test against another person's install or account, or a brokerage's or data provider's own systems: a flaw there is theirs. Research that follows this policy is authorised and draws no legal action from us; we cannot speak for a brokerage or data provider.

A report carries the commands that reproduce it, run by you (`CONTRIBUTING.md`, "Agent-written contributions").

The latest release and `main` are supported.

In scope: what `docs/architecture/security.md` says the plugin boundary holds on macOS, Windows and Linux, and a way around it; an agent getting past approvals (an order, or a setting held for approval, applied without the window's approval); the vault (a key leaving it other than to its vendor); the update notice (a check that sends more than a bare GET, or installs anything); and the wire, loopback or Remote Control (a request served without its token, outside its scope or on the wrong listener, or a pairing or passkey sign-in got around). That page's "What does Taji not protect yet?" section lists what the boundary does not hold; a report that one is worse than stated is in scope too.

CI runs `cargo vet`; a dependency with no published audit is an unreviewed exemption in `supply-chain/config.toml`.

No third-party review has been done. There is no bug bounty.
