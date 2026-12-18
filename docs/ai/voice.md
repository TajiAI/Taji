# Talk to your agent

You ask your agent out loud in a call and hear it answer, with the work done in Taji. You need an [OpenAI](../../plugins/openai/README.md) or [Gemini](../../plugins/gemini/README.md) key linked in Settings › Voice mode (Link, or Manage once one is linked), and an agent set up in [the conversation](../guide/agent.md#use-the-conversation).

## Start a call

Press Voice or `⌘⇧V`, then speak.

A call puts a realtime voice in front of the desk's agent: the voice talks and the agent does the work. The voice has no market knowledge, so asking it for a quote, a chart or a trade hands the request to the agent, and its answer comes back in the voice's own words. The voice is the one model Taji calls ([why](../decisions/0002-taji-embeds-no-model.md)).

1. **Choose a voice.** The first call opens a picker: `←` and `→` move through the provider's voices, each playing a sample, and **Use** keeps the one shown and starts the call. The voices are AI-generated. Settings › Voice mode changes the voice for the next call, and sets the provider (Off stops voice and keeps its key linked; Manage links and unlinks each key), the speed, the microphone and the volume.
2. **Watch the call bar.** It sits above the composer, with the status, the call's time and the words as they are spoken, yours as you speak, the voice's lit as it says them. Mute mic (`⌥M`) sends the provider silence, Mute voice (`⌥⇧M`) silences playback, the speed pill sets 0.75x, 1x or 1.25x without changing pitch, the same speed Settings sets, Minimize folds the captions away and **End** hangs up. With no composer on screen, a small pill holds the orb, Mute mic and End; drag it aside.
3. **Ask.** Say "keep me posted" for a spoken update every 30 s while the agent works, and "stop the updates" to end them; updates are off at each call's start. Say "cancel that" to stop the running task and "that's all" to end the call after a goodbye. An order is read back for your yes, and approving it happens in Taji's window alone.
4. **Type if you like.** A message you send in the conversation during the call is acknowledged by voice and its answer spoken.
5. **Leave it quiet.** After a minute of silence with nothing running, the voice asks whether you are there; 30 s later it says goodbye and ends the call.
6. **Look back.** A **Voice transcript** card appears at the composer: **Open** lists the lines for copying, **Dismiss** removes it, and a reload or the next call does too. What was said after your last request reaches the conversation, as background and never a task, with its next prompt.

## If the connection drops

A dropped connection or OpenAI's hourly cap reconnects without ending the call; the voice finishes a reply the drop cut, and says it is back after a gap of 5 s or more. Five failed tries end the call with a notice.

## Next

- [Connect your agent](../guide/agent.md): the conversation the voice sits in, and what your agent may do without you.
- [Reach your agent from your phone](phone.md): message it from a chat app, or open the window on your phone.
- [Security](../architecture/security.md): the tokens, the vault and what an agent with a shell can reach.
