DESK=$(curl -s -H "x-taji-token: $TOKEN" "localhost:$PORT/" | jq -r .active)
curl -sf -o /dev/null -H "x-taji-token: $TOKEN" -H "content-type: application/json" \
  -X POST "localhost:$PORT/verb/desk/$DESK/chart/1/set_timeframe" --data-binary '{"timeframe":"15m"}'
