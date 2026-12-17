#!/usr/bin/env bash
# Holds Dark pool's two products open at a min_usd of 100,000 from boot, as the window's layers will read them, so the
# kernel records their rows from the start; the capture ends it with the kernel.
bun -e '
const [url, token] = process.argv.slice(1);
const ws = new WebSocket(url, { headers: { "x-taji-token": token } });
ws.onopen = () => ["prints", "levels"].forEach((name) =>
  ws.send(JSON.stringify({ type: "stream", id: name, product: `taji-darkpool.${name}`, symbols: ["equity:DARK"], min_usd: "100000" })));
' "ws://127.0.0.1:$PORT/ws/market" "$TOKEN" > /dev/null 2>&1 &
