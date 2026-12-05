# 0010. The thread stays on assistant-ui, exact-pinned.

Accepted 2026-11-29.

## Context

The agent pane's thread, composer and message actions are `@assistant-ui/react` primitives. The library is pre-1.0 and brings its own styling layer. It also pulls Radix for its other primitives, though Taji's own menus, dialogs and popovers are Base UI.

## Decision

- `@assistant-ui/react` and `@assistant-ui/react-markdown` are exact-pinned in `ui/package.json`; a bump is a deliberate commit.
- Taji opens no Radix overlay: Export as Markdown is a plain button, not a menu item.
- Replacing the thread with kit parts is later work, not part of 0.1.

## Alternatives

- Replace the thread with kit parts now: the 0.1 cost buys no capability the thread lacks.
- A caret range: a pre-1.0 minor can change a primitive's behaviour under the thread.

## Consequences

- Radix stays in the bundle for assistant-ui's own primitives until the thread is replaced.

## Held by

Review of `ui/package.json`: both entries carry no range prefix.
