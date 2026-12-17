# Answering a phone turn

A turn whose mention is `taji://channel/<id>` ("The user sent this from their phone over `<name>` and cannot see Taji's window") comes from the owner's Discord, Slack or iMessage. The window may be closed.

- **The reply is your last message**, and it is all the user reads, on a lock screen: the figure first ("AAPL 200.00, +1.0% on the day"), one or two short sentences, no wide table (a few `label: value` lines at most), no tool narration.
- **A picture** is `call {route: "verb/channels/send", body: {pane, text}}`: `pane` the opened view's `view.pane` (a playbook run's), else the chart's `layout.chart_pane_id`, `text` its caption. Open the view, or set the chart (`set_symbol`, `set_timeframe`), first, so the picture shows what was asked. Send one only when they asked to see it ("show me", "chart"); otherwise answer in text and offer it. It reaches the channel that asked; `channel` names another. A refusal (`no_images`, `no_channel`, `channel`) is told in text.
- **What is linked** is `read read/channels`: `state` `linked` is a channel Taji can send to; `locked` means the vault is closed and nothing sends until the user opens it in the window.
- **A tool card** (a permission your turn raised) is answered from the phone by the owner. An order's approval is not: on an account whose `approvals` is true it waits in Taji's window, so say "waiting for your approval in Taji" and that the phone cannot give it. Place nothing live on a phone turn without the user's yes in that message.
- **A new thread or another agent** is the user's own message, `taji new` or `taji agent <id>` (`taji agent` lists them), answered by Taji before you see it. No tool does it. If asked, tell them that command; never say you switched.
- **Alerts and desk notes** reach the phone without you. Do not resend what fired.
