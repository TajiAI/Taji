# Each trade's row, numbered, with the wins so far, from the kernel's `ret`; then the latest bar.
[foreach to_entries[] as $e ({trade: 0, wins: 0};
  if $e.value.ret == null then . else .trade += 1 | .wins += (if $e.value.ret > 0 then 1 else 0 end) end;
  {start_dt: $e.value.start_dt, bar: ($e.key + 1), trade, wins, ret: $e.value.ret, avg_return: $e.value.avg_return})] as $all
| ($all | map(select(.ret != null)))[-10:] + [$all[-1]]
