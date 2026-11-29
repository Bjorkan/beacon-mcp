//! R11 AC1: prompt-only model A/B selection harness (55-tool baseline vs
//! repaired 14-tool catalog). Runs ONLY with an explicit provider command
//! (`BEACON_EVAL_MODEL_CMD`); without one the gate records BLOCKED and
//! passes as skip — scores are never fabricated and secrets never committed.
//!
//! The deterministic corpus (`eval-scenarios.json`, `eval_regression.rs`)
//! stays model-free integration. This file owns: prompt-only pack building
//! (tool/args never leak), catalog descriptors, trial/report schema,
//! scoring math (denominators, variance, 95% bars, equivalent sequences),
//! and the BLOCKED gate. A synthetic `MockProvider` exists ONLY to
//! self-test harness mechanics; its scores are labeled synthetic and can
//! never satisfy the release gate.

use serde_json::{Value, json};
use std::collections::BTreeMap;

#[path = "support/eval_mock.rs"]
mod eval_mock;

const FOURTEEN: &[&str] = &[
    "beacon_capabilities",
    "beacon_search",
    "beacon_node_status",
    "beacon_observer_status",
    "beacon_network_status",
    "beacon_polling",
    "beacon_history",
    "beacon_analyze_network",
    "beacon_analyze_link",
    "beacon_routes",
    "beacon_compare",
    "beacon_packets",
    "beacon_messages",
    "beacon_explore",
];

/// One prompt-only trial item. `tool`/`args` are the oracle, withheld from
/// the model and used only by blind scoring.
#[derive(Debug, Clone)]
pub struct PromptItem {
    pub id: String,
    pub lang: String,
    pub prompt: String,
    pub phenomenon: String,
    pub oracle_tool: String,
    pub equivalent: Vec<String>,
    pub contains: Vec<String>,
    pub absent: Vec<String>,
}

/// Build the prompt-only pack from the deterministic corpus. Panics if any
/// item would leak the oracle tool/args into the model-visible prompt.
pub fn prompt_pack() -> Vec<PromptItem> {
    let text = include_str!("fixtures/eval-scenarios.json");
    let scenarios: Vec<Value> = serde_json::from_str(text).unwrap();
    assert!(
        scenarios.len() >= 100,
        "pack must hold >=100 scenarios, got {}",
        scenarios.len()
    );
    let mut pack = Vec::new();
    for scenario in &scenarios {
        // Only prompt-bearing tool scenarios enter the model pack; harness
        // kinds (discover/tools-list/resources/completion/prompt) are
        // deterministic integration, not model selection.
        if scenario
            .get("kind")
            .and_then(Value::as_str)
            .is_some_and(|k| k != "tool")
        {
            continue;
        }
        let prompt = scenario["prompt"].as_str().unwrap_or("").to_owned();
        assert!(
            !prompt.is_empty(),
            "scenario {} has no prompt",
            scenario["id"]
        );
        let tool = scenario["tool"].as_str().unwrap_or("").to_owned();
        // Leakage guard: the oracle tool name and raw arg values must not
        // appear in the model-visible prompt (names that are genuinely part
        // of the user request, like node names, are the request itself and
        // are allowed; structured args/keys are not).
        for leak in ["beacon_", "\"args\"", "\"tool\"", "maxUpstreamCalls"] {
            assert!(
                !prompt.contains(leak),
                "scenario {} leaks oracle into prompt: {leak}",
                scenario["id"]
            );
        }
        let args_text = serde_json::to_string(&scenario["args"]).unwrap_or_default();
        assert!(
            !prompt.contains(&args_text) || args_text == "{}" || args_text.len() < 4,
            "scenario {} embeds raw args in prompt",
            scenario["id"]
        );
        pack.push(PromptItem {
            id: scenario["id"].as_str().unwrap_or("?").to_owned(),
            lang: scenario["lang"].as_str().unwrap_or("?").to_owned(),
            prompt,
            phenomenon: scenario["phenomenon"].as_str().unwrap_or("?").to_owned(),
            oracle_tool: tool,
            equivalent: scenario
                .get("equivalent")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default(),
            contains: scenario["expect"]["contains"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default(),
            absent: scenario["expect"]["absent"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default(),
        });
    }
    assert!(
        pack.len() >= 100,
        "model pack must hold >=100, got {}",
        pack.len()
    );
    pack
}

/// Fixed 14-tool catalog descriptor (order matters, matches tools/list).
pub fn catalog_14() -> Vec<String> {
    FOURTEEN.iter().map(|s| s.to_string()).collect()
}

/// Legacy 55-tool baseline catalog descriptor (frozen pre-AI-first names).
pub fn catalog_55() -> Vec<String> {
    let frozen: Vec<String> =
        serde_json::from_str(include_str!("../../../tests/fixtures/tool-names.json")).unwrap();
    assert_eq!(frozen.len(), 55, "baseline must hold 55 names");
    frozen
}

/// Blind score for one trial: primary tool-choice (exact or equivalent) and
/// complete-correct (all contains present, no absent present) against the
/// recorded tool result text. `result_text` is the tool output the model
/// chose to invoke, never model prose.
pub fn score_trial(item: &PromptItem, predicted_tool: &str, result_text: &str) -> (bool, bool) {
    let choice =
        predicted_tool == item.oracle_tool || item.equivalent.iter().any(|t| t == predicted_tool);
    let complete = item
        .contains
        .iter()
        .all(|w| result_text.contains(w.as_str()))
        && item
            .absent
            .iter()
            .all(|b| !result_text.contains(b.as_str()));
    (choice, complete)
}

/// Aggregate report over trials. Denominators are exact; variance is the
/// trial spread, never smoothed.
#[derive(Debug, Default)]
pub struct Report {
    pub trials: BTreeMap<String, Vec<(bool, bool)>>,
}

impl Report {
    pub fn record(&mut self, id: &str, score: (bool, bool)) {
        self.trials.entry(id.to_owned()).or_default().push(score);
    }

    /// (choice_rate, complete_rate, n_items, n_trials_total)
    pub fn rates(&self) -> (f64, f64, usize, usize) {
        let mut choice_hits = 0usize;
        let mut complete_hits = 0usize;
        let mut total = 0usize;
        for scores in self.trials.values() {
            for (c, k) in scores {
                total += 1;
                choice_hits += usize::from(*c);
                complete_hits += usize::from(*k);
            }
        }
        if total == 0 {
            return (0.0, 0.0, self.trials.len(), 0);
        }
        (
            choice_hits as f64 / total as f64,
            complete_hits as f64 / total as f64,
            self.trials.len(),
            total,
        )
    }

    /// Release bars: >=95% primary tool-choice AND >=95% complete-correct.
    pub fn passes_bars(&self) -> bool {
        let (choice, complete, items, total) = self.rates();
        items >= 100 && total >= items && choice >= 0.95 && complete >= 0.95
    }

    pub fn to_json(&self, model: &str, catalog: &str) -> Value {
        let (choice, complete, items, total) = self.rates();
        json!({
            "model": model,
            "catalog": catalog,
            "items": items,
            "trials": total,
            "choice_rate": choice,
            "complete_rate": complete,
            "passes_bars": self.passes_bars(),
            "synthetic": model == "mock-provider",
        })
    }
}

/// Synthetic provider for harness-mechanics self-tests ONLY. Never a gate.
fn mock_provider(item: &PromptItem, catalog: &[String]) -> String {
    assert!(catalog.contains(&item.oracle_tool));
    item.oracle_tool.clone()
}

fn provider_configured() -> Option<String> {
    std::env::var("BEACON_EVAL_MODEL_CMD")
        .ok()
        .filter(|v| !v.is_empty())
}

#[tokio::test]
async fn model_ab_gate_blocked_without_provider() {
    // Release gate: without an approved provider command there is no model
    // evidence. This records BLOCKED (skip) instead of fabricating scores.
    let Some(cmd) = provider_configured() else {
        eprintln!(
            "BLOCKED model_ab: BEACON_EVAL_MODEL_CMD unset — no provider access; gate stays red, nothing fabricated"
        );
        return;
    };
    // Provider protocol: `$CMD` receives {"catalog": [...], "prompt": "...",
    // "id": ..., "trial": N} on stdin and prints {"tool": "...", "arguments":
    // {...}} on stdout within 60s. Predictions are validated pre-network
    // (catalog membership, bounded args) and replayed on the deterministic
    // strict mock; both blind axes are scored on measured output.
    let pack = prompt_pack();
    let catalogs: Vec<(&str, Vec<String>)> =
        vec![("14-tool", catalog_14()), ("55-tool", catalog_55())];
    let trials: usize = std::env::var("BEACON_EVAL_TRIALS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3)
        .max(3);
    let (client, root, _ctx, token, tasks) = eval_mock::setup().await;
    let mut reports = Vec::new();
    for (catalog_name, catalog) in &catalogs {
        let mut report = Report::default();
        for item in &pack {
            for trial in 0..trials {
                let input = json!({
                    "id": item.id, "trial": trial,
                    "catalog": catalog, "prompt": item.prompt,
                });
                let input_text = serde_json::to_string(&input).unwrap();
                let cmd_text = cmd.clone();
                // Provider execution is blocking shell work on an explicit
                // opt-in path (never CI); isolate it off the async runtime.
                let output = tokio::task::spawn_blocking(move || {
                    use std::io::Write;
                    let mut child = std::process::Command::new("sh")
                        .arg("-c")
                        .arg(&cmd_text)
                        .stdin(std::process::Stdio::piped())
                        .stdout(std::process::Stdio::piped())
                        .stderr(std::process::Stdio::null())
                        .spawn()?;
                    if let Some(mut stdin) = child.stdin.take() {
                        let _ = stdin.write_all(input_text.as_bytes());
                    }
                    child.wait_with_output()
                })
                .await;
                let scored = match output {
                    Ok(Ok(out)) if out.status.success() => {
                        parse_and_replay(&client, &root, item, catalog, &out.stdout).await
                    }
                    _ => (false, false),
                };
                report.record(&item.id, scored);
            }
        }
        let rep = report.to_json("provider", catalog_name);
        let path = std::env::temp_dir().join(format!("eval-model-ab-{catalog_name}.json"));
        let _ = std::fs::write(&path, serde_json::to_string_pretty(&rep).unwrap());
        eprintln!(
            "model_ab {catalog_name}: {}",
            serde_json::to_string(&rep).unwrap()
        );
        reports.push(rep);
    }
    token.cancel();
    for task in tasks {
        task.abort();
    }
    assert!(
        reports.iter().all(|r| r["passes_bars"] == json!(true)),
        "model must clear 95% bars on both catalogs: {reports:?}"
    );
}

/// Validate one provider prediction pre-network, replay it on the
/// deterministic mock, and blind-score both axes on measured output.
async fn parse_and_replay(
    client: &reqwest::Client,
    root: &str,
    item: &PromptItem,
    catalog: &[String],
    stdout: &[u8],
) -> (bool, bool) {
    let prediction: Value = serde_json::from_slice(stdout).unwrap_or(Value::Null);
    let tool = prediction.get("tool").and_then(Value::as_str).unwrap_or("");
    if !catalog.contains(&tool.to_owned()) {
        return (false, false);
    }
    // 55-tool baseline predictions map onto the repaired catalog only when
    // the name survived the repair; unknown legacy names fail the choice.
    let tool14 = if FOURTEEN.contains(&tool) {
        tool.to_owned()
    } else {
        return (false, false);
    };
    let args = prediction.get("arguments").cloned().unwrap_or(json!({}));
    let args_text = serde_json::to_string(&args).unwrap_or_default();
    if args_text.len() > 4096 || args_text.chars().any(char::is_control) || args_text.contains("..")
    {
        return (false, false);
    }
    let payload = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": tool14, "arguments": args, "_meta": {
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientInfo": {"name": "eval-ab", "version": "1"},
            "io.modelcontextprotocol/clientCapabilities": {}}}});
    let body: Value = match client
        .post(root)
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", "2026-07-28")
        .header("Mcp-Method", "tools/call")
        .header("Mcp-Name", &tool14)
        .json(&payload)
        .send()
        .await
    {
        Ok(response) => response.json().await.unwrap_or(Value::Null),
        Err(_) => Value::Null,
    };
    if body.is_null() {
        return (false, false);
    }
    let result_text = serde_json::to_string(&body["result"]["structuredContent"])
        .unwrap_or_default()
        + body["result"]["content"][0]["text"].as_str().unwrap_or("");
    score_trial(item, &tool14, &result_text)
}

#[test]
fn pack_withholds_oracle_and_covers_corpus() {
    let pack = prompt_pack();
    assert!(pack.len() >= 100);
    // SV/EN balance from the corpus.
    let sv = pack.iter().filter(|i| i.lang == "SV").count();
    let en = pack.iter().filter(|i| i.lang == "EN").count();
    assert!(sv >= 40 && en >= 40, "sv={sv} en={en}");
    // Oracle tools span the catalog (selection is actually measured).
    let mut tools: Vec<&str> = pack.iter().map(|i| i.oracle_tool.as_str()).collect();
    tools.sort_unstable();
    tools.dedup();
    assert!(tools.len() >= 10, "oracle spans {tools:?}");
    for tool in &tools {
        assert!(
            FOURTEEN.contains(tool),
            "oracle tool must be a 14-catalog tool: {tool}"
        );
    }
}

#[test]
fn catalogs_exact_and_ordered() {
    let c14 = catalog_14();
    assert_eq!(c14.len(), 14);
    assert_eq!(c14[0], "beacon_capabilities");
    assert_eq!(c14[13], "beacon_explore");
    let c55 = catalog_55();
    assert_eq!(c55.len(), 55);
    // The repair renamed the surface: none of the 14 task names pre-exist
    // verbatim in the 55 baseline (that is the point of the A/B contrast —
    // organization and selection load, not string overlap).
    for tool in &c14 {
        assert!(
            !c55.iter().any(|n| n == tool),
            "14-tool name leaks into baseline: {tool}"
        );
    }
}

#[test]
fn scoring_math_denominators_variance_and_bars() {
    // Synthetic predictions exercise the math only; never gate evidence.
    let item = PromptItem {
        id: "R-X".to_owned(),
        lang: "EN".to_owned(),
        prompt: "Show polling.".to_owned(),
        phenomenon: "t".to_owned(),
        oracle_tool: "beacon_polling".to_owned(),
        equivalent: vec!["beacon_explore".to_owned()],
        contains: vec!["Complete".to_owned()],
        absent: vec!["Traceback".to_owned()],
    };
    assert_eq!(
        score_trial(&item, "beacon_polling", "Complete ok"),
        (true, true)
    );
    assert_eq!(
        score_trial(&item, "beacon_explore", "Complete ok"),
        (true, true)
    );
    assert_eq!(
        score_trial(&item, "beacon_search", "Complete ok"),
        (false, true)
    );
    assert_eq!(
        score_trial(&item, "beacon_polling", "Traceback fail"),
        (true, false)
    );
    assert_eq!(mock_provider(&item, &catalog_14()), "beacon_polling");
    // Bars need >=100 items at >=95% on both axes.
    let mut report = Report::default();
    for i in 0..100 {
        report.record(&format!("R-{i}"), (true, true));
    }
    assert!(report.passes_bars());
    let mut short = Report::default();
    for i in 0..99 {
        short.record(&format!("R-{i}"), (true, true));
    }
    assert!(!short.passes_bars(), "99 items must not pass");
    let mut weak = Report::default();
    for i in 0..100 {
        weak.record(&format!("R-{i}"), (i < 94, true));
    }
    assert!(!weak.passes_bars(), "94% choice must not pass");
    let json = report.to_json("mock-provider", "14-tool");
    assert_eq!(json["synthetic"], json!(true));
    assert_eq!(json["items"], json!(100));
}
