use golaberto_odds::{
    model::{Key, Model, Request},
    rank_proof::{Limits, Options, RankProof},
    search::Cell,
};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

static NEXT_OUTPUT: AtomicUsize = AtomicUsize::new(0);

struct OutputDir(PathBuf);

impl Drop for OutputDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run_cli(packed: bool, reuse: bool, output: &Path) -> serde_json::Value {
    let mut command = Command::new(env!("CARGO_BIN_EXE_golaberto-odds"));
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("RUST_ODDS_")
            || key.to_string_lossy().starts_with("RARE_POSITION_")
        {
            command.env_remove(key);
        }
    }
    command
        // Keep this historical proof comparison separate from the default tail portfolio.
        .env("RUST_ODDS_TAIL_ALGORITHM", "off")
        .env("RUST_ODDS_LOG", "0")
        .env("RUST_ODDS_PACKED_WITNESS", if packed { "1" } else { "0" })
        .env(
            "RUST_ODDS_PACKED_WITNESS_REUSE",
            if reuse { "1" } else { "0" },
        )
        .arg("estimate")
        .arg(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/group-17045-2026-11-04.json"),
        )
        .arg(output)
        .arg("808")
        .arg("4");
    let result = command.output().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    serde_json::from_slice(&fs::read(output).unwrap()).unwrap()
}

fn snapshot_request() -> Request {
    serde_json::from_str(include_str!("fixtures/group-17045-2026-11-04.json")).unwrap()
}

fn assert_balanced_matrix(response: &serde_json::Value, label: &str) {
    let odds = response["team_odds"].as_object().unwrap();
    for (team, row) in odds {
        let positions = row["Pos"].as_array().unwrap();
        assert_eq!(positions.len(), 36, "{label}, team {team}");
        let values: Vec<_> = positions
            .iter()
            .map(|value| value.as_f64().unwrap())
            .collect();
        assert!(values
            .iter()
            .all(|value| value.is_finite() && (0. ..=100.).contains(value)));
        assert!(
            (values.iter().sum::<f64>() - 100.).abs() < 1e-12,
            "{label}, team {team}"
        );
    }
    for rank in 0..36 {
        let total: f64 = odds
            .values()
            .map(|team| team["Pos"][rank].as_f64().unwrap())
            .sum();
        assert!(
            (total - 100.).abs() < 1e-12,
            "{label}, rank {rank}: {total}"
        );
    }
}

#[test]
fn november_4_group_snapshot_has_consistent_identity_and_schedule() {
    let request = snapshot_request();
    let model = Model::new(request.clone()).unwrap();

    assert_eq!(request.id, 17045);
    let raw: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/group-17045-2026-11-04.json")).unwrap();
    assert_eq!(raw["name"], "Only");
    assert_eq!(request.phase.sort, "pt,gd,gf,g_away,w,name");
    assert_eq!(request.phase.championship.point_win, 3);
    assert_eq!(request.phase.championship.point_draw, 1);
    assert_eq!(request.phase.championship.point_loss, 0);
    assert_eq!(
        &model.keys[..5],
        &[Key::Pt, Key::Gd, Key::Gf, Key::Away, Key::W]
    );

    assert_eq!(model.n, 36);
    assert_eq!(
        model.ids,
        request
            .team_groups
            .iter()
            .map(|team| team.team_id)
            .collect::<Vec<_>>()
    );
    assert_eq!(request.games.len(), 144);
    assert_eq!(request.games.iter().filter(|game| game.played).count(), 72);
    assert_eq!(model.fixtures.len(), 72);

    let team_ids: HashSet<_> = model.ids.iter().copied().collect();
    let game_ids: HashSet<_> = request.games.iter().map(|game| game.id).collect();
    assert_eq!(team_ids.len(), 36);
    assert_eq!(game_ids.len(), request.games.len());

    let mut appearances = vec![0; model.n];
    for game in &request.games {
        assert!(
            team_ids.contains(&game.home_id),
            "home team {}",
            game.home_id
        );
        assert!(
            team_ids.contains(&game.away_id),
            "away team {}",
            game.away_id
        );
        assert_ne!(game.home_id, game.away_id, "game {}", game.id);
        appearances[model.indices[&game.home_id]] += 1;
        appearances[model.indices[&game.away_id]] += 1;
    }
    assert!(appearances.iter().all(|&count| count == 8));
}

#[test]
fn wider_cohort_allowance_proves_top_teams_cannot_finish_33rd_or_34th() {
    let model = Model::new(snapshot_request()).unwrap();
    let proof = RankProof::new(&model).unwrap();

    // The default 512-cohort preflight skips these; this records their reference impossibility.
    for team_id in [401, 855] {
        let team = model.indices[&team_id];
        for rank in [32, 33] {
            let report = proof.prove_floor_with_limits(
                Cell { team, rank },
                rank,
                1_000,
                Options::default(),
                None,
                Limits {
                    max_cohorts: 100_000,
                    max_depth: 512,
                },
            );
            assert!(report.impossible, "team {team_id}, rank {rank}");
            assert!(report.stats.nodes <= 1_000, "team {team_id}, rank {rank}");
        }
    }
}

#[test]
fn packed_witness_construction_resolves_fixture_without_changing_estimates() {
    let output_dir = OutputDir(std::env::temp_dir().join(format!(
        "group-17045-witness-{}-{}",
        std::process::id(),
        NEXT_OUTPUT.fetch_add(1, Ordering::Relaxed)
    )));
    fs::create_dir_all(&output_dir.0).unwrap();
    let baseline = run_cli(false, false, &output_dir.0.join("baseline.json"));
    let packed = run_cli(true, false, &output_dir.0.join("packed.json"));
    let reused = run_cli(true, true, &output_dir.0.join("reused.json"));

    let baseline_odds = baseline["team_odds"].as_object().unwrap();
    let packed_odds = packed["team_odds"].as_object().unwrap();
    let reused_odds = reused["team_odds"].as_object().unwrap();
    let baseline_estimates = baseline["rare_position_estimates"].as_object().unwrap();
    let packed_estimates = packed["rare_position_estimates"].as_object().unwrap();
    let reused_estimates = reused["rare_position_estimates"].as_object().unwrap();
    let team_290_rank_32_baseline = &baseline_estimates["290"]["32"];
    let team_290_rank_32_packed = &packed_estimates["290"]["32"];
    let team_290_rank_32_reused = &reused_estimates["290"]["32"];
    assert!(matches!(
        team_290_rank_32_baseline["reachability"].as_str(),
        Some("undecided" | "reachable")
    ));
    assert_eq!(team_290_rank_32_packed["reachability"], "reachable");
    assert_eq!(team_290_rank_32_reused["reachability"], "reachable");
    assert_eq!(team_290_rank_32_baseline["probability"], 0.0);
    assert_eq!(team_290_rank_32_packed["probability"], 0.0);
    assert_eq!(team_290_rank_32_reused["probability"], 0.0);
    assert_eq!(baseline_estimates["401"]["24"]["reachability"], "undecided");
    assert!(matches!(
        packed_estimates["401"]["24"]["reachability"].as_str(),
        Some("undecided" | "reachable")
    ));
    assert_eq!(reused_estimates["401"]["24"]["reachability"], "reachable");
    for team in ["401", "855"] {
        for rank in ["32", "33"] {
            let before = &baseline_estimates[team][rank];
            let after = &packed_estimates[team][rank];
            assert_eq!(before["reachability"], "undecided");
            assert_eq!(after["reachability"], "impossible");
            assert_eq!(after["probability"], 0.0);
            assert_eq!(after["zero_hit_upper_95"], 0.0);
            assert_eq!(reused_estimates[team][rank], *after);
        }
    }
    assert_eq!(baseline_odds.len(), 36);
    assert_eq!(packed_odds.len(), 36);
    assert_eq!(reused_odds.len(), 36);
    assert_eq!(baseline_estimates.len(), 36);
    assert_eq!(packed_estimates.len(), 36);
    assert_eq!(reused_estimates.len(), 36);
    assert_eq!(baseline["game_importance"], packed["game_importance"]);
    assert_eq!(baseline["game_importance"], reused["game_importance"]);

    let mut packed_reuse_pair = packed.clone();
    let mut reused_pair = reused.clone();
    let mut baseline_undecided = 0;
    let mut packed_undecided = 0;
    let mut reused_undecided = 0;
    let mut borrowed_probability = 0.0;
    let mut largest_baseline_change = 0.0_f64;
    for team in snapshot_request().team_groups {
        let key = team.team_id.to_string();
        let before = baseline_estimates[&key].as_object().unwrap();
        let after = packed_estimates[&key].as_object().unwrap();
        let reused_after = reused_estimates[&key].as_object().unwrap();
        assert_eq!(before.len(), 36);
        assert_eq!(after.len(), 36);
        assert_eq!(reused_after.len(), 36);
        for rank in 0..36 {
            let old = &before[&rank.to_string()];
            let new = &after[&rank.to_string()];
            let final_estimate = &reused_after[&rank.to_string()];
            let old_state = old["reachability"].as_str().unwrap();
            let new_state = new["reachability"].as_str().unwrap();
            let final_state = final_estimate["reachability"].as_str().unwrap();
            let refuted = matches!((key.as_str(), rank), ("401" | "855", 32 | 33));
            assert!(
                new_state == old_state
                    || (old_state == "undecided"
                        && (new_state == "reachable" || (refuted && new_state == "impossible"))),
                "team {key}, rank {rank}: {old_state} -> {new_state}"
            );
            if new_state == "undecided" {
                packed_undecided += 1;
            }
            if old_state == "undecided" {
                baseline_undecided += 1;
            }
            assert_eq!(
                final_state == new_state
                    || (new_state == "undecided" && final_state == "reachable"),
                true,
                "team {key}, rank {rank}: {new_state} -> {final_state}"
            );
            if final_state == "undecided" {
                reused_undecided += 1;
            }
            packed_reuse_pair["rare_position_estimates"][&key][&rank.to_string()]["reachability"] =
                serde_json::Value::Null;
            reused_pair["rare_position_estimates"][&key][&rank.to_string()]["reachability"] =
                serde_json::Value::Null;
            let old_probability = old["probability"].as_f64().unwrap();
            let new_probability = new["probability"].as_f64().unwrap();
            if old_probability > 0.0 {
                assert!(
                    new_probability > 0.0,
                    "packed witness erased baseline positive team {key}, rank {rank}"
                );
                largest_baseline_change =
                    largest_baseline_change.max((new_probability - old_probability).abs());
                for field in [
                    "samples",
                    "hits",
                    "ess",
                    "std_err",
                    "work_spent",
                    "available",
                    "max_event_weight_share",
                    "zero_hit_upper_95",
                    "meets_precision_goal",
                ] {
                    assert_eq!(old[field], new[field], "team {key}, rank {rank}: {field}");
                }
            } else if new_probability > 0.0 {
                borrowed_probability += new_probability;
                assert_eq!(new["design"], "matched_point_pool");
                assert_eq!(new["hits"], 0);
                assert_eq!(new["samples"], 100_000);
                assert_eq!(new["meets_precision_goal"], false);
                assert!(new["relative_se"].is_null());
                let zero_hit_bound = new["zero_hit_upper_95"].as_f64().unwrap();
                assert!(new_probability <= zero_hit_bound);
                assert!(new_probability <= 3.0 / 100_000.0);
            }
            assert_eq!(
                packed_reuse_pair["rare_position_estimates"][&key][&rank.to_string()],
                reused_pair["rare_position_estimates"][&key][&rank.to_string()],
                "team {key}, rank {rank} numeric fields"
            );
        }
    }
    assert!(packed_undecided < baseline_undecided);
    assert_eq!(reused_undecided, 0);
    assert!(borrowed_probability > 0.0);
    assert!(
        largest_baseline_change <= borrowed_probability,
        "largest baseline-cell exchange {largest_baseline_change} exceeds borrowed mass {borrowed_probability}"
    );
    let mut impossible: HashSet<(i32, usize)> = HashSet::new();
    for (team, ranks) in [
        (401, &[32, 33, 34, 35][..]),
        (855, &[32, 33, 34, 35][..]),
        (1455, &[0, 1][..]),
    ] {
        let key = team.to_string();
        for &rank in ranks {
            impossible.insert((team, rank));
            assert_eq!(
                reused_estimates[&key][rank.to_string()]["reachability"],
                "impossible"
            );
        }
    }
    assert_eq!(impossible.len(), 10);
    for team in snapshot_request().team_groups {
        let key = team.team_id.to_string();
        for rank in 0..36 {
            let expected = if impossible.contains(&(team.team_id, rank)) {
                "impossible"
            } else {
                "reachable"
            };
            assert_eq!(
                reused_estimates[&key][rank.to_string()]["reachability"],
                expected,
                "team {}, rank {rank}",
                team.team_id
            );
        }
    }
    for rank in 0..36 {
        let total: f64 = reused_odds
            .values()
            .map(|team| team["Pos"][rank].as_f64().unwrap())
            .sum();
        assert!((total - 100.).abs() < 1e-12, "rank {rank}: {total}");
    }
    assert_eq!(packed_reuse_pair, reused_pair);
    assert_balanced_matrix(&baseline, "baseline");
    assert_balanced_matrix(&packed, "packed witness");
    assert_balanced_matrix(&reused, "packed witness reuse");
}
