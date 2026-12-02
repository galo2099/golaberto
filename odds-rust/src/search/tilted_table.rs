//! Importance-sample a team's actual fixtures near its unobserved finishing positions.
use super::{parallel, Cell};
use crate::{
    model::{Fixture, Model},
    pool::Estimate,
    rng::{derive, Rng},
};

fn outcome_law(game: &Fixture, beta: &[f64]) -> ([f64; 3], f64) {
    let shifts = [
        3. * beta[game.away],
        beta[game.home] + beta[game.away],
        3. * beta[game.home],
    ];
    let mass: [f64; 3] = std::array::from_fn(|k| game.prob[k] * shifts[k].exp());
    let z = mass.iter().sum::<f64>();
    (mass.map(|v| v / z), z.ln())
}

struct Proposal {
    beta: Vec<f64>,
    cdf: Vec<[f64; 2]>,
    log_z: f64,
}

impl Proposal {
    fn new(model: &Model, beta: Vec<f64>) -> Self {
        let mut log_z = 0.;
        let cdf = model
            .fixtures
            .iter()
            .map(|f| {
                let (q, z) = outcome_law(f, &beta);
                log_z += z;
                [q[0], if q[2] == 0. { 1. } else { q[0] + q[1] }]
            })
            .collect();
        Self { beta, cdf, log_z }
    }
}

fn moments(model: &Model, beta: &[f64]) -> (Vec<f64>, Vec<f64>) {
    let mut mean: Vec<_> = model.base.iter().map(|c| c.points as f64).collect();
    let mut var = vec![0.; model.n];
    for game in &model.fixtures {
        let (law, _) = outcome_law(game, beta);
        for (t, win) in [(game.home, law[2]), (game.away, law[0])] {
            let m = 3. * win + law[1];
            mean[t] += m;
            var[t] += 9. * win + law[1] - m * m;
        }
    }
    (mean, var)
}

fn proposal(model: &Model, cell: Cell, rivals: &[usize], mean: &[f64], var: &[f64]) -> Proposal {
    // The nearest consistent points table guides sampling only. Both teams in
    // every game retain their joint score distribution in the likelihood.
    let (mut lo, mut hi) = (
        mean.iter().copied().fold(f64::INFINITY, f64::min),
        mean.iter().copied().fold(f64::NEG_INFINITY, f64::max),
    );
    for _ in 0..28 {
        let x = (lo + hi) * 0.5;
        let slope = (x - mean[cell.team]) / var[cell.team].max(0.25)
            + rivals
                .iter()
                .enumerate()
                .map(|(r, &t)| {
                    (if r < cell.rank {
                        (x - mean[t]).max(0.)
                    } else {
                        (x - mean[t]).min(0.)
                    }) / var[t].max(0.25)
                })
                .sum::<f64>();
        if slope > 0. {
            hi = x;
        } else {
            lo = x;
        }
    }
    let target = (lo + hi) * 0.5;
    let mut beta = vec![0.; model.n];
    for _ in 0..8 {
        let (m, v) = moments(model, &beta);
        for (r, &t) in rivals.iter().enumerate() {
            let step = (target - m[t]) / v[t].max(1.);
            beta[t] = if r < cell.rank {
                (beta[t] + 0.5 * step).clamp(0., 4.)
            } else {
                (beta[t] + 0.5 * step).clamp(-4., 0.)
            };
        }
        let t = cell.team;
        beta[t] = (beta[t] + 0.5 * (target - m[t]) / v[t].max(1.)).clamp(-4., 4.);
    }
    Proposal::new(model, beta)
}

#[derive(Clone, Default)]
struct Evidence {
    sum: [f64; 2],
    squares: [f64; 2],
    max: f64,
    hits: usize,
}

impl Evidence {
    fn publish(&self, estimate: &mut Estimate, draws: usize) -> bool {
        let n = (draws / 2) as f64;
        if (0..2).any(|h| {
            self.sum[h] <= 0.
                || self.squares[h] <= 0.
                || self.sum[h].powi(2) < 10. * self.squares[h]
        }) {
            return false;
        }
        let sum = self.sum.iter().sum::<f64>();
        let p = sum / (2. * n);
        let variance: f64 = (0..2)
            .map(|h| ((self.squares[h] - self.sum[h].powi(2) / n) / (n * (n - 1.))).max(0.))
            .sum();
        let se = variance.sqrt() / 2.;
        let share = self.max / sum;
        if !p.is_finite()
            || p <= 0.
            || p > estimate.zero_hit_upper_95
            || !se.is_finite()
            || se > 0.3 * p
            || (self.sum[0] - self.sum[1]).abs() / n > 3. * variance.sqrt()
            || share > 0.1
        {
            return false;
        }
        estimate.probability = p;
        estimate.std_err = se;
        estimate.relative_se = Some(se / p);
        estimate.ess = sum.powi(2) / self.squares.iter().sum::<f64>();
        estimate.max_event_weight_share = share;
        estimate.conditional_samples = draws;
        estimate.conditional_hits = self.hits;
        estimate.meets_precision_goal = true;
        estimate.reachability = "witness".into();
        estimate.zero_hit_upper_95 = 0.;
        estimate.design = "tilted_table".into();
        true
    }
}

pub(super) fn estimate(
    model: &Model,
    cells: &[Cell],
    estimates: &mut [Estimate],
    seed: i64,
    workers: usize,
) -> (usize, u64) {
    let rules = &model.request.phase.championship;
    if !(8..=64).contains(&model.n)
        || model.fixtures.len() < model.n
        || model.ids.len() != model.n
        || (rules.point_win, rules.point_draw, rules.point_loss) != (3, 1, 0)
        || model.request.phase.bonus_points != 0
    {
        return (0, 0);
    }
    let mut by_team = vec![Vec::new(); model.n];
    for &cell in cells {
        let e = &estimates[cell.index(model.n)];
        if e.pool_guide > 0. && e.hits == 0 && e.probability == 0. {
            by_team[cell.team].push(cell);
        }
    }
    let count: usize = by_team.iter().map(Vec::len).sum();
    if count == 0 {
        return (0, 0);
    }
    // Every additional candidate shares a single native scouting pass's budget.
    let per_cell = (100_000 / count).min(4096) / 2 * 2;
    if per_cell < 256 {
        return (0, 0);
    }
    let (mean, var) = moments(model, &vec![0.; model.n]);
    let teams: Vec<_> = by_team.iter().filter(|c| !c.is_empty()).collect();
    let streams = parallel(teams.len(), workers, |index| {
        let cells = teams[index];
        let team = cells[0].team;
        let mut rivals: Vec<_> = (0..model.n).filter(|&t| t != team).collect();
        rivals.sort_by(|&a, &b| mean[b].total_cmp(&mean[a]).then_with(|| a.cmp(&b)));
        let proposals: Vec<_> = cells
            .iter()
            .map(|&c| proposal(model, c, &rivals, &mean, &var))
            .collect();
        let mut wanted = vec![false; model.n];
        for c in cells {
            wanted[c.rank] = true;
        }
        let draws = cells.len() * per_cell;
        let mut rng = Rng::new(derive(seed, &format!("tilted-table-{}", model.ids[team])));
        let mut campaigns = model.base.clone();
        let mut scores = model.empty_scores();
        let mut order = vec![0; model.n];
        let mut rank_evidence = vec![Evidence::default(); model.n];
        let mut added = vec![0.; model.n];
        for draw in 0..draws {
            let selected = &proposals[(rng.float() * proposals.len() as f64) as usize];
            campaigns.copy_from_slice(&model.base);
            for (i, (game, cdf)) in model.fixtures.iter().zip(&selected.cdf).enumerate() {
                let u = rng.float();
                let outcome = usize::from(u >= cdf[0]) + usize::from(u >= cdf[1]);
                let score = game.scores.sample(outcome, &mut rng);
                model.add(&mut campaigns, i, score);
                scores[game.request_index] = score;
            }
            model.standings(&mut order, &campaigns, &scores, &mut rng);
            let rank = order.iter().position(|&t| t == team).unwrap();
            if !wanted[rank] {
                continue;
            }
            for (t, v) in added.iter_mut().enumerate() {
                *v = (campaigns[t].points - model.base[t].points) as f64;
            }
            // Every sampled season informs every requested rank for this team.
            // The mixture density depends only on the actual added points.
            let density = proposals
                .iter()
                .map(|q| {
                    (q.beta.iter().zip(&added).map(|(b, x)| b * x).sum::<f64>() - q.log_z).exp()
                })
                .sum::<f64>()
                / proposals.len() as f64;
            let weight = 1. / density;
            let e = &mut rank_evidence[rank];
            let h = usize::from(draw >= draws / 2);
            e.sum[h] += weight;
            e.squares[h] += weight * weight;
            e.max = e.max.max(weight);
            e.hits += 1;
        }
        (rank_evidence, draws)
    });
    let mut accepted = 0;
    for (cells, (results, draws)) in teams.into_iter().zip(streams) {
        for c in cells {
            accepted +=
                usize::from(results[c.rank].publish(&mut estimates[c.index(model.n)], draws));
        }
    }
    (
        accepted,
        (count * per_cell) as u64 * crate::pool::work_per_sample(model),
    )
}
