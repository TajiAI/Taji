(to_entries | map(select(.value.up != null or .value.down != null)) | last.key) as $i
| .[([$i - 9, 0] | max):$i + 1]
