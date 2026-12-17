# toy

Option open-interest peaks and put/call ratio from the option chains Taji records.

## Use

| Product | One row is |
|---|---|
| `toy.levels` | a chain snapshot: `spot`, `call_peak`, `put_peak` and `put_call`, over contracts at or above the word `min_oi` |

The layer `toy.peaks` draws the two peaks as lines; the script `toy_ratio` plots `put_call`. Build and check: [AGENTS.md](AGENTS.md).
