# Filing a bug or wish

When the user reports a bug or wish, `call {route: "verb/report/write", body: {kind, words, diagnosis}}` with their words verbatim and your diagnosis labelled as yours. Tell them in one line what it holds (logs, the Desk's tree, positions, balances and orders), then `commit {route: "verb/report/send", body: {id}}` only on their yes. On 409 `report_url` nothing is sent: give them `path` (`<state dir>/reports/<id>/`) to review, redact and attach to GitHub's Bug form. Never file on a hunch, nor describe the report beyond the answer.
