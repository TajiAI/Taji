# Shoot a README clip or still

Every image and clip in the README is shot from a mock scene in headless Chrome, never from a real account, so a re-shoot gives the same picture. You need Chrome, `bun` and `uv` on your PATH; run every command below in `ui/`.

| File | Reel or scenes | Command |
|---|---|---|
| `.github/hero.gif` | reel `hero` | `bun run mock/app/clip.ts ../.github/hero.gif` |
| `.github/readme/canvas.gif` | reel `canvas` | `bun run mock/app/clip.ts ../.github/readme/canvas.gif canvas` |
| `.github/readme/backtest.gif` | reel `backtest` | `bun run mock/app/clip.ts ../.github/readme/backtest.gif backtest` |
| `.github/readme/trading.png`, `data.png` | `readme-trading`, `readme-data` | `bun run mock/app/reach.ts <out dir> --scenes 'readme-*' --scale 2`, then copy `<out dir>/<scene>.png` |
| `.github/readme/phone-*.png` | `phone-needs`, `phone-chain-legs`, `phone-chats` | the same, `--scenes phone-needs,phone-chain-legs,phone-chats --scale 2` |
| `.github/social.png` | `readme-card` | the same, `--scenes readme-card --scale 1` |
| The landing page's film, `<out>.mp4`, `.json` and `.cues.json` | reel `site` | `bun run mock/app/film.ts <out>.mp4 site` (needs `ffmpeg` too) |
| The docs home's plugin loops, `docs-site/static/media/<reel>.mp4`, `.hevc.mp4`, `.av1.mp4` and `.jpg` | reels `orderflow`, `gex`, `darkpool`, `sectors` (`mock/app/film/plugins.ts`) | `bun run mock/app/film.ts <scratch>/<reel>.mp4 <reel>`, then `bun run mock/app/film/loop.ts <scratch>/<reel>.mp4 ../docs-site/static/media/<reel>` |

To look at one scene rather than land a file, `bun run mock/app/still.ts <out dir> <scene>[@<ms>] … [--bare] [--eid <eid>] [--scale 1|2] [--size 1440x900]` shoots each scene as `reach.ts` loads it: settled, or `<ms>` after its steps with motion on, so an animation is caught mid-flight. `--bare` hides the film layer and `--eid` shoots one element; it exits non-zero on a page error.

## Add a clip

1. **Pick or add its scenes** in `ui/mock/app/scenes.ts`: the tree, the book and the settings the clip starts from. Reuse a `clip-*` scene where one fits; `clip-desk` is one live SPY chart.
2. **Write the reel** as a function in `ui/mock/app/clip.ts` and add it to `REELS`. Compose it from the helpers there:
   - `load(scene)` cuts to a scene; `tick(timeframes)` moves every pane one price.
   - `shot(ms)` holds the page as it stands.
   - `press(target)` glides the pointer to a control and clicks it.
   - `drag(from, to, steps, ms)` holds and drags: a gallery card, a pane's `head(kind)`, or the longest gap, `sash("row" | "col")`.
   - `over(kind, zone)` is a drop point on a pane: `tab`, `left`, `right`, `above` or `below`.
   - `framed(nodes)` writes kernel nodes, as an agent's change lands.

   Target controls by `data-eid`, never by pixel.
3. **Render it** to a scratch path: `bun run mock/app/clip.ts <scratch>/reel.gif <reel>`.
4. **Review the frames**: `bun run mock/app/clipSheet.ts <scratch>/reel.gif <scratch>/sheet.png 6` lays every sixth frame on one sheet. A beat that did nothing, such as a press that missed or a drop that was refused, shows as two frames that match. `bun run mock/app/clipSheet.ts <scratch>/reel.gif <scratch>/beats` writes every beat held 300 ms or more at full size, with an `index.html` that steps through them by arrow key: open it to judge each one.
5. **Land it** at its path, and link it from the README with alt text that says what happens.

## Film a reel

`clip.ts` shoots each beat settled, so a GIF shows no motion. `mock/app/film.ts` films a reel frame by frame for the taji.is landing page instead: transitions, a streamed reply, a drag and a chart's redraws as they happen. Film time is stepped, not real: once a chapter rolls, the page's clock stands still, and each frame steps it 1/120 s and is captured, whatever the machine's speed, so a slow capture never shows as a hitch. It runs headed Chrome at 1440×900 and scale 2. It writes `<out>.mp4` (H.264), 2880×1800 at 120 fps; `<out>.json`, the chapter marks: one entry per chapter in order, `{ name, at }` (seconds) for a chapter in the reel and `null` for one that is not; and `<out>.cues.json`, the camera's cues for post, `{ t, name, box }`. It prints the frame count, the film's length and the wall ms per frame.

The film's reels are `ch<N>`, one a chapter, and `site`, every chapter in order, each filmed in its own Chrome in parallel and joined (about 3 minutes for the whole film); `probe` checks the recorder. A chapter is a module in `mock/app/film/`, listed in `film.ts`'s `REELS`, composed of `film/kit.ts`'s helpers:

- `mark(chapter, name)` names the chapter the next `load` starts; its mark is that load's first frame.
- `load(scene, film?, steps?)` cuts to a scene on a new page, its `Date` running from the scene's `now`. Filming stops while it loads and its entrances run; `film` is the chapter's opening film state in place of the scene's, and with `steps` the scene's steps play off camera.
- `at(s, step)` runs `step` `s` seconds after the chapter's cut: a chapter is a table of these on the storyboard's clock.
- `film(patch)` patches the film layer; `tween(s, draw)` runs a counter. `landing(s, takeaway)` frames the answer at its desk's `desk/<id>/takeaway`, which `ui/takeaway` serves as the newest, the card revealing its facts one a second, its `held` the time it has been read: nothing replaces the card before it. A chapter pushes its turn's answer post (a `verb/ui/takeaway` call) and `done` through `agent` at the same `s`. `send()` presses the composer's send button; the composer clears 0.3 s after it, in the step that pushes the turn's first plan.
- `agent(scene, frames)` pushes frames on the scene's chat (`chatOf`), built with `site.ts`'s `said`: the working card's question, status rows and spotlight come from them, as the product's do. `present(eid, text?)` throws unless the element is drawn, so a reel without the card fails.
- `framed(nodes)` writes kernel nodes, as an agent's change or an alert's fire lands. Inside a chapter nothing cuts: a desk's change lands this way, with the nodes of the scene it becomes.
- `press(target)`, `glide(to, ms)`, `drag(from, to, ms)` move the pointer; `yOf(pane, price)` is the window y of a price on a chart, so a drag lands on it exactly.
- `cue(name, eids?)` cues the camera, framing those elements, or the whole window with none.
- `wait(ms)` lets the page run; `page` is the page being filmed.

A target is a `data-eid`, or a locator for a control that has none. The mock streams an agent's answer to a prompt a few words at a time (`kernel.ts` `__agentPace`), so pressing Send shows the reply arriving; `__agent(session, frames)` frames its batch at once and keeps it for a later subscription, so a chapter times each frame.

The camera is added in post: `bun run mock/app/film/post.ts <in.mp4> <out-stem>` (from `ui/`, needs ffmpeg) reads `<in>.json` and `<in>.cues.json` and moves the storyboard's camera over the recording: a settle at each mark, scale 1.04 to 1 over 2.6 s, and a 2.2× zoom from a `zoom-in` cue to `zoom-out`. It writes `<out-stem>.mp4` (H.264, the fallback), `.hevc.mp4` and `.av1.mp4`, 1920×1200 at 120 fps, HEVC and AV1 near 1.6 Mb/s and H.264 near 4 Mb/s; `.json`, the marks; and `.jpg`, the poster, chapter 3's last frame. taji.is plays them from `public/film/site.*`.

A plugin loop is a reel of `film/plugins.ts`: one pane filmed in a window sized so its `frame` cue (the chart's plot and axes, past its toolbar and range bar) is 1200×750, its motion the mock's pushes (`__product`, `__bar`) at even beats, cued `loop` 0.6 s before its end. The crossfade hides a small change of state, not a large one: a plot filled over the loop would be seen to snap back. Order flow scrolls instead: its mock tape (`HeatSpec.period`) repeats every four hours, and each beat adds a bar and steps the page's clock a minute, so after 240 bars the plot is back where it began. Its crop leaves out the time axis, whose labels would change at the join, and its reel frames its view once the window is sized, cueing `start` 0.5 s later. `film/loop.ts <in.mp4> <out-stem>` cuts the film from `start` (else its first frame) to `loop`, crops it to the `frame` cue, crossfades the film past `loop` over the loop's first frames so its end runs into its start, and writes the three encodes at 1920×1200 (H.264 capped at 2.4 Mb/s, a loop's 2 MB) and `.jpg`, the poster, its first frame at the best quality within 300 KB.

Never install Playwright's clock in a film: it fakes `performance.now()` from its install, so on a later page motion's fades start in the future and a float stays undrawn while it takes presses (`reel.e2e.ts`).

## Limits

- The encoder writes 896×560 in 255 colours, a frame taking a palette of its own when the one before would print it off its colours, and draws only the pixels that change: the 13-second canvas clip weighs 2.8 MB and the 34-second hero 4.2 MB. Fewer colours make a smaller file with the wrong colours. GitHub refuses an image over 10 MB.
- The window is dark only, so one image serves both GitHub themes.
- Two runs differ by raster noise of a frame or so, so a clip isn't byte-identical run to run.

## If it fails

- **`the encode failed`**: `uv` can't fetch Pillow. Run `uv run --with pillow python -c 'import PIL'`.
- **A `pageerror` or `console.error`**: the scene throws on load. Open it in the mock (`pnpm --filter @taji/ui mock:app`, then `localhost:7793/app/?scene=<id>`) and fix the scene or the window first.
- **A drag moves nothing**: the press landed on another control. The middle of a sash can sit where a crossing sash meets it, which is why `sash` presses three quarters along.
