. as $r | ([range(1; length) | select($r[.].prior_high == null and $r[. - 1].prior_high != null)] | last) as $i | $r[$i - 3:$i + 7]
