//! Real model evaluation is opt-in. The offline integration suite is not
//! model evidence. The publication gate requires a separate complete report.
#[path = "support/eval_mock.rs"]
mod eval_mock;

#[tokio::test]
async fn real_model_ab() {
    let required = [
        "BEACON_EVAL_MODEL_CMD",
        "BEACON_EVAL_JUDGE_CMD",
        "BEACON_EVAL_BASELINE_DIR",
        "BEACON_EVAL_MODEL_ID",
        "BEACON_EVAL_JUDGE_ID",
        "BEACON_EVAL_SETTINGS",
        "BEACON_EVAL_REPORT",
    ];
    if required
        .iter()
        .any(|key| std::env::var(key).map_or(true, |v| v.trim().is_empty()))
    {
        eprintln!("BLOCKED model A/B: provider, judge, baseline or report configuration missing");
        return;
    }
    let (_, candidate, candidate_ctx, candidate_token, candidate_tasks) = eval_mock::setup().await;
    let (_, _, baseline_ctx, baseline_token, baseline_tasks) = eval_mock::setup().await;
    let (_, oracle, oracle_ctx, oracle_token, oracle_tasks) = eval_mock::setup().await;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let result = tokio::task::spawn_blocking(move || {
        std::process::Command::new("python3")
            .arg(root.join("scripts/eval-model-ab.py"))
            .current_dir(&root)
            .env("BEACON_EVAL_CANDIDATE_URL", candidate)
            .env("BEACON_EVAL_CANDIDATE_FIXTURE", candidate_ctx.base_url)
            .env("BEACON_EVAL_BASELINE_FIXTURE", baseline_ctx.base_url)
            .env("BEACON_EVAL_ORACLE_URL", oracle)
            .env("BEACON_EVAL_ORACLE_FIXTURE", oracle_ctx.base_url)
            .status()
    })
    .await;
    for token in [candidate_token, baseline_token, oracle_token] {
        token.cancel();
    }
    for task in candidate_tasks
        .into_iter()
        .chain(baseline_tasks)
        .chain(oracle_tasks)
    {
        task.abort();
    }
    assert!(
        result.unwrap().unwrap().success(),
        "real model gate did not pass"
    );
}
