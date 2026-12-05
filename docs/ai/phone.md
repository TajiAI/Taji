# Reach your agent from your phone

You message your agent from a chat app and get its answers and your alerts there, or open the whole window on your phone. For a chat you need Taji running and an account on one of the apps below.

## Message it from a chat app

Link a chat account in Connections › Channels: alerts reach you there, your agent answers, and no order is approved from it. Only the paired account is heard; `taji help` lists its commands.

- [Discord](../../plugins/discord/README.md) or [Slack](../../plugins/slack/README.md): a direct message with your bot or app.
- [iMessage](../../plugins/imessage/README.md): your chat with yourself; [WhatsApp](../../plugins/whatsapp/README.md) too, as a linked device.
- [Webhook](../../plugins/webhook/README.md): alerts out to your URL, nothing back.

## Open the whole window instead

Remote Control, the [Tailscale](../../plugins/tailscale/README.md) plugin, is the other way to your phone: it opens Taji's window itself, reached through Tailscale Funnel and opened with Face ID once the phone is paired by passkey, with nothing installed on the phone. It does all the window does, orders and approvals included; a channel carries messages and approves no order. It needs a free Tailscale account and this device awake with Taji open.

## Next

- [Alerts](../guide/alerts.md): what fires, and which channels hear it.
- [Talk to your agent](voice.md): speak to it instead.
- [Connect your agent](../guide/agent.md): what your agent may do without you.
- [Security](../architecture/security.md): how Remote Control reaches your phone.
