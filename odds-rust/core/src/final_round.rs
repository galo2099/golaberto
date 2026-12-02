//! Integrate the remaining independent matches, conditional on the target's scoreline.
//! Only the order inside a completely tied set can depend on other matches' scores.
use crate::{
    model::{Campaign, Key, Model},
    pool::{self, Estimate},
    rng::{derive, Rng},
};
use std::cmp::Ordering;

type Standing = [i32; 8];
const MAX_TEAMS: usize = 24;
const MAX_SCORE_COMPARISONS: usize = 24_000_000;
const TIE_DRAWS: usize = 4096;
const COUNTS: [(usize, usize); 6] = [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (2, 0)];

fn standing(c: Campaign, keys: &[Key]) -> Standing {
    let mut result = [0; 8];
    for (value, &key) in result.iter_mut().zip(keys) {
        *value = match key {
            Key::Pt => c.points,
            Key::W => c.wins,
            Key::Gd => c.gf - c.ga,
            Key::Gf => c.gf,
            Key::Away => c.away,
            Key::Bias => c.bias,
            Key::Gp | Key::Aet => 0,
            _ => unreachable!("eligibility checked before integrating"),
        };
    }
    result
}

struct Block {
    teams: Vec<usize>,
    outcomes: Vec<([Standing; 2], f64)>,
    low: Standing,
    high: Standing,
}

impl Block {
    fn counts(&self, target: &Standing) -> [f64; 6] {
        let mut result = [0.; 6];
        if self.high < *target {
            result[0] = 1.;
        } else if self.low > *target {
            result[if self.teams.len() == 2 { 5 } else { 3 }] = 1.;
        } else {
            for (keys, mass) in &self.outcomes {
                let (mut ahead, mut tied) = (0, 0);
                for key in &keys[..self.teams.len()] {
                    match key.cmp(target) {
                        Ordering::Greater => ahead += 1,
                        Ordering::Equal => tied += 1,
                        Ordering::Less => {}
                    }
                }
                result[[0, 3, 5][ahead] + tied] += mass;
            }
        }
        result
    }
}

fn blocks(model: &Model, keys: &[Key]) -> Option<Vec<Block>> {
    let mut seen = vec![false; model.n];
    let mut result = Vec::new();
    let mut entries = 0usize;
    let mut comparisons = 0usize;
    for game in &model.fixtures {
        if game.home >= model.n
            || game.away >= model.n
            || game.home == game.away
            || seen[game.home]
            || seen[game.away]
        {
            return None;
        }
        seen[game.home] = true;
        seen[game.away] = true;
        let home = game.home_sampler.native_masses()?;
        let away = game.away_sampler.native_masses()?;
        let pairs = home.len() * away.len();
        comparisons += 4 * entries * pairs;
        if comparisons > MAX_SCORE_COMPARISONS || pairs > 2048 {
            return None;
        }
        entries += pairs;
        let mut outcomes = Vec::new();
        let mut low = [i32::MAX; 8];
        let mut high = [i32::MIN; 8];
        for (h, &hp) in home.iter().enumerate() {
            for (a, &ap) in away.iter().enumerate() {
                let mass = hp * ap;
                if mass == 0. {
                    continue;
                }
                let mut c = [model.base[game.home], model.base[game.away]];
                let rules = &model.request.phase.championship;
                c[0].add(h as i32, a as i32, true, rules);
                c[1].add(a as i32, h as i32, false, rules);
                let pair = [standing(c[0], keys), standing(c[1], keys)];
                low = low.min(pair[0]).min(pair[1]);
                high = high.max(pair[0]).max(pair[1]);
                outcomes.push((pair, mass));
            }
        }
        result.push(Block {
            teams: vec![game.home, game.away],
            outcomes,
            low,
            high,
        });
    }
    for (team, seen) in seen.into_iter().enumerate() {
        if !seen {
            let key = standing(model.base[team], keys);
            result.push(Block {
                teams: vec![team],
                outcomes: vec![([key, key], 1.)],
                low: key,
                high: key,
            });
        }
    }
    Some(result)
}

fn integrated(model: &Model, blocks: &[Block]) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let n = model.n;
    let mut values = vec![0.; n * n];
    let mut certain = values.clone();
    let mut tied_mass = values.clone();
    let stride = n + 1;
    let mut layer = vec![0.; stride * stride];
    let mut next = layer.clone();
    let mut active = Vec::new();
    let mut queued = Vec::new();
    for (own, block) in blocks.iter().enumerate() {
        for (side, &team) in block.teams.iter().enumerate() {
            for (pair, mass) in &block.outcomes {
                let target = &pair[side];
                let opponent = (block.teams.len() == 2).then(|| pair[1 - side].cmp(target));
                let mut offset = usize::from(opponent == Some(Ordering::Greater)) * stride
                    + usize::from(opponent == Some(Ordering::Equal));
                layer[0] = *mass;
                active.push(0);
                for (index, rival) in blocks.iter().enumerate() {
                    if index == own {
                        continue;
                    }
                    let counts = rival.counts(target);
                    if let Some(i) = counts.iter().position(|&p| p == 1.) {
                        // A rounded unit mass can coexist with a representable tail.
                        if counts.iter().filter(|&&p| p > 0.).count() == 1 {
                            offset += COUNTS[i].0 * stride + COUNTS[i].1;
                            continue;
                        }
                    }
                    for k in active.drain(..) {
                        let weight = std::mem::take(&mut layer[k]);
                        for ((ahead, tied), p) in COUNTS.iter().zip(counts) {
                            let add = weight * p;
                            if add == 0. {
                                continue;
                            }
                            let j = k + ahead * stride + tied;
                            if next[j] == 0. {
                                queued.push(j);
                            }
                            next[j] += add;
                        }
                    }
                    std::mem::swap(&mut active, &mut queued);
                    std::mem::swap(&mut layer, &mut next);
                }
                for k in active.drain(..) {
                    let weight = std::mem::take(&mut layer[k]);
                    let (above, ties) = ((offset + k) / stride, (offset + k) % stride);
                    for r in above..=above + ties {
                        values[team * n + r] += weight / (1 + ties) as f64;
                        if ties > 0 {
                            tied_mass[team * n + r] += weight;
                        } else {
                            certain[team * n + r] += weight;
                        }
                    }
                }
            }
        }
    }
    (values, certain, tied_mass)
}

// The native sorter flips a coin at each tied comparison. Its distribution for three or
// more tied teams can differ from an even split. Estimate just that residual on paired worlds.
fn correct_ties(
    model: &Model,
    keys: &[Key],
    seed: i64,
    values: &mut [f64],
    certain: &[f64],
    tied: &[f64],
) -> Vec<f64> {
    let n = model.n;
    let mut rng = Rng::new(derive(seed, "final-round-ties"));
    let mut order = vec![0; n];
    let mut campaigns = model.base.clone();
    let mut scores = model.empty_scores();
    let mut standings = vec![[0; 8]; n];
    let mut delta = vec![0.; n * n];
    let mut squares = delta.clone();

    for _ in 0..TIE_DRAWS {
        campaigns.copy_from_slice(&model.base);
        for (i, game) in model.fixtures.iter().enumerate() {
            let score = [
                game.home_sampler.sample(&mut rng),
                game.away_sampler.sample(&mut rng),
            ];
            scores[game.request_index] = score;
            model.add(&mut campaigns, i, score);
        }
        model.standings(&mut order, &campaigns, &scores, &mut rng);
        for (k, c) in standings.iter_mut().zip(&campaigns) {
            *k = standing(*c, keys);
        }
        let mut first = 0;
        while first < n {
            let mut end = first + 1;
            while end < n && standings[order[first]] == standings[order[end]] {
                end += 1;
            }
            if end - first > 1 {
                let share = 1. / (end - first) as f64;
                for (at, &team) in order[first..end].iter().enumerate() {
                    for r in first..end {
                        let d = f64::from(r == first + at) - share;
                        delta[team * n + r] += d;
                        squares[team * n + r] += d * d;
                    }
                }
            }
            first = end;
        }
    }
    // A common scale preserves both margins and prevents sampling noise in a rare tie
    // from subtracting mass that belongs to unambiguous scorelines.
    let mut scale = 1.;
    for (i, d) in delta.iter_mut().enumerate() {
        *d /= TIE_DRAWS as f64;
        if *d < 0. {
            scale = f64::min(scale, (values[i] - certain[i]).max(0.) / (-*d));
        }
        if *d > 0. {
            scale = f64::min(
                scale,
                ((certain[i] + tied[i]).min(1.) - values[i]).max(0.) / *d,
            );
        }
        squares[i] = (squares[i] / TIE_DRAWS as f64 - d.powi(2)).max(0.).sqrt()
            / ((TIE_DRAWS - 1) as f64).sqrt();
    }
    for (p, d) in values.iter_mut().zip(delta) {
        if *p > 0. && d != 0. {
            *p += d * scale.min(0.999999999999);
        }
    }
    squares
}

fn small_score_space(model: &Model) -> Option<Vec<Estimate>> {
    if model.fixtures.len() > 2 || model.n > MAX_TEAMS || model.request.phase.bonus_points != 0 {
        return None;
    }
    let limit = if model.keys.contains(&Key::Head) {
        2048
    } else {
        16_384
    };
    let mut laws = Vec::new();
    let mut worlds = 1usize;
    for f in &model.fixtures {
        let h = f.home_sampler.native_masses()?;
        let a = f.away_sampler.native_masses()?;
        worlds = worlds.checked_mul(h.len() * a.len())?;
        if worlds > limit {
            return None;
        }
        laws.push(
            h.iter()
                .enumerate()
                .flat_map(|(x, &p)| {
                    a.iter().enumerate().filter_map(move |(y, &q)| {
                        (p * q > 0.).then_some(([x as i32, y as i32], p * q))
                    })
                })
                .collect::<Vec<_>>(),
        );
    }
    let mut budget = limit;
    let mut scores = model.empty_scores();
    let mut campaigns = model.base.clone();
    let mut values = vec![0.; model.n * model.n];
    for mut state in 0..laws.iter().map(Vec::len).product() {
        campaigns.copy_from_slice(&model.base);
        let mut mass = 1.;
        for (i, law) in laws.iter().enumerate() {
            let (score, p) = law[state % law.len()];
            state /= law.len();
            mass *= p;
            scores[model.fixtures[i].request_index] = score;
            model.add(&mut campaigns, i, score);
        }
        model.integrate_fixed_scores(&campaigns, &scores, mass, &mut values, &mut budget)?;
    }
    if !pool::valid(&values, model.n) {
        return None;
    }
    let impossible = crate::rank_support::impossible_ranks(model);
    Some(
        values
            .into_iter()
            .enumerate()
            .map(|(i, p)| Estimate {
                probability: p,
                available: true,
                mean_weight: 1.,
                meets_precision_goal: p > 0.,
                work_spent: (limit - budget) as u64,
                design: "integrated_scorelines".into(),
                reachability: if p > 0. {
                    "reachable_by_construction"
                } else if impossible[i] {
                    "impossible_by_points"
                } else {
                    "undecided"
                }
                .into(),
                ..Default::default()
            })
            .collect(),
    )
}

pub fn estimate(model: &Model, seed: i64) -> Option<Vec<Estimate>> {
    if model.fixtures.is_empty() {
        return None;
    }
    if let Some(estimates) = small_score_space(model) {
        return Some(estimates);
    }
    if model.n > MAX_TEAMS
        || model.fixtures.len() > model.n / 2
        || model.request.phase.bonus_points != 0
        || model.keys.first() != Some(&Key::Pt)
        || !matches!(model.keys.last(), Some(Key::Name | Key::Random))
    {
        return None;
    }
    let keys = &model.keys[..model.keys.len() - 1];
    if keys.len() > 8
        || keys
            .iter()
            .any(|k| matches!(k, Key::Head | Key::Average | Key::Name | Key::Random))
    {
        return None;
    }
    let blocks = blocks(model, keys)?;
    let (mut values, certain, tied) = integrated(model, &blocks);
    let se = correct_ties(model, keys, seed, &mut values, &certain, &tied);
    if !pool::valid(&values, model.n) {
        return None;
    }
    let impossible = crate::rank_support::impossible_ranks(model);
    Some(
        values
            .into_iter()
            .enumerate()
            .map(|(i, p)| Estimate {
                probability: p,
                std_err: se[i],
                available: true,
                mean_weight: 1.,
                relative_se: (p > 0.).then(|| se[i] / p),
                meets_precision_goal: p > 0. && tied[i] <= 0.5 * p,
                design: "final_round_scorelines".into(),
                reachability: if p > 0. {
                    "reachable_by_construction"
                } else if impossible[i] {
                    "impossible_by_points"
                } else {
                    "undecided"
                }
                .into(),
                ..Default::default()
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Request;
    use serde_json::json;

    #[test]
    fn one_fixture_integrates_the_score_law_and_the_tied_comparison() {
        // The away side never scores. Half the home scorelines are 0–0,
        // and the native sorter flips a fair coin for that tie.
        let request: Request = serde_json::from_value(json!({
            "id":1, "zones":[],
            "phase":{"sort":"pt,gd,name","championship":{"point_win":3,"point_draw":1,"point_loss":0}},
            "team_groups":[{"team_id":1},{"team_id":2}],
            "games":[{"id":1,"home_id":1,"away_id":2,"home_power":std::f64::consts::LN_2,"away_power":0.0}]
        })).unwrap();
        let model = Model::new(request).unwrap();
        let result = estimate(&model, 1).unwrap();
        for (cell, expected) in result.iter().zip([0.75, 0.25, 0.25, 0.75]) {
            assert_eq!(cell.design, "integrated_scorelines");
            assert!(
                (cell.probability - expected).abs() < 1e-12,
                "{}",
                cell.probability
            );
        }
    }
}
