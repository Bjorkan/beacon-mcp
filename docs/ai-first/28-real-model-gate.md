# Real model A/B evaluation and release hold

The earlier A/B harness incorrectly rejected every legacy tool name and scored
tool output instead of the model's answer. It is superseded by
`scripts/eval-model-ab.py`. The real gate is **BLOCKED** until a maintainer runs
the harness with real provider and independent judge adapters, reviews the
traces, and commits the report. Offline mocks are not model evidence.

Prepare a clean checkout of baseline
`5af17545640c0d84c1669ee1201557c117e7ccce`. Set:

- `BEACON_EVAL_BASELINE_DIR`: path to that checkout.
- `BEACON_EVAL_MODEL_CMD` and `BEACON_EVAL_JUDGE_CMD`: executable commands
  (no shell expansion) reading a JSON object from stdin and emitting JSON.
- `BEACON_EVAL_MODEL_ID`, `BEACON_EVAL_JUDGE_ID`: actual model identifiers.
- `BEACON_EVAL_SETTINGS`: JSON object with the actual inference settings.
- `BEACON_EVAL_TRIALS`: at least 3, at most 10.
- `BEACON_EVAL_REPORT`: output path, preferably
  `docs/ai-first/release-evidence.json` in the candidate checkout.

Run `cargo +1.99.1 test -p beacon-mcp --test eval_model_ab -- --nocapture`.
The adapters must implement the JSON contract in the script. The model
returns either `{"type":"tool_call","name":"...","arguments":{}}` or
`{"type":"final","answer":"..."}`. The judge returns three booleans:
`choice`, `complete`, `unsupported_claim`. Provider credentials remain in
the developer environment, not this repo, CI or production.

The test starts separate loopback mock instances for baseline, candidate and
reference; transient fixture state is reset before each trial. The actual
pinned baseline binary is built and its full 55-tool discovery is used, not
mapped onto the 14 candidate names. The model sees only the user prompt, live
descriptors and results of its own calls. Tool sequence and final answer are
scored separately; inspect judge quality and fixture coverage independently.
The release check requires every prompt-bearing scenario in both arms,
three or more trials each, >=95% candidate choice and completion, and zero
unsupported candidate claims. Baseline performance is measured, not required
to meet the candidate threshold. The report binds to tracked source contents;
after changing code, fixtures, docs or scripts, rerun it. The report is
reviewable evidence, not cryptographic proof of provider execution.

The CI publish job refuses release if this check fails. No intermediate
AI-first PR should be merged to main before the final release candidate is
reviewed, since ancestor workflows do not contain this hold.

No MCP Apps are in the release scope. No provider has been run as part of this
change. The report remains BLOCKED.
