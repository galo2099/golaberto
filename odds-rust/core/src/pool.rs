use crate::{
    logging::RequestLog,
    model::{Key, Model},
    rng::{derive, Rng},
};
mod witnesses;
use serde::Serialize;
use serde_json::json;
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicUsize, Ordering},
    time::Instant,
};

#[derive(Clone, Serialize, Default)]
pub struct Estimate {
    pub probability: f64,
    #[serde(skip)]
    pub pool_guide: f64,
    #[serde(skip)]
    pub native_cohort_lower: f64,
    pub std_err: f64,
    pub samples: usize,
    pub hits: usize,
    pub ess: f64,
    pub mean_weight: f64,
    pub work_spent: u64,
    pub available: bool,
    pub meets_precision_goal: bool,
    pub relative_se: Option<f64>,
    pub max_event_weight_share: f64,
    pub zero_hit_upper_95: f64,
    pub design: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub reachability: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub conditional_mass: f64,
    #[serde(skip_serializing_if = "is_zero_usize")]
    pub conditional_samples: usize,
    #[serde(skip_serializing_if = "is_zero_usize")]
    pub conditional_hits: usize,
}
fn is_zero(v: &f64) -> bool {
    *v == 0.
}
fn is_zero_usize(v: &usize) -> bool {
    *v == 0
}
#[derive(Clone)]
pub struct Scout {
    pub samples: usize,
    pub ranks: Vec<usize>,
    pub joint: Vec<usize>,
    pub span: usize,
    pub offset: i32,
}
impl Scout {
    pub fn new(model: &Model, samples: usize) -> Self {
        let c = &model.request.phase.championship;
        let lo = c.point_win.min(c.point_draw).min(c.point_loss);
        let hi = c.point_win.max(c.point_draw).max(c.point_loss);
        let mut counts = vec![0; model.ids.len()];
        for f in &model.fixtures {
            counts[f.home] += 1;
            counts[f.away] += 1;
        }
        let max = *counts.iter().max().unwrap_or(&0);
        let offset = (max * lo).min(0);
        let span = (max * hi - offset + 1).max(1) as usize;
        Self {
            samples,
            ranks: vec![0; model.n * model.n],
            joint: vec![0; model.n * span * model.n],
            span,
            offset,
        }
    }
    #[inline]
    pub fn row(&self, t: usize, added: i32, n: usize) -> &[usize] {
        let p = added - self.offset;
        if p < 0 || p as usize >= self.span {
            return &[];
        }
        let start = (t * self.span + p as usize) * n;
        &self.joint[start..start + n]
    }
    pub fn subtract(&self, part: &Self) -> Self {
        Self {
            samples: self.samples - part.samples,
            span: self.span,
            offset: self.offset,
            ranks: self
                .ranks
                .iter()
                .zip(&part.ranks)
                .map(|(a, b)| a - b)
                .collect(),
            joint: self
                .joint
                .iter()
                .zip(&part.joint)
                .map(|(a, b)| a - b)
                .collect(),
        }
    }
}
pub fn scout(model: &Model, samples: usize, seed: i64) -> Scout {
    let n = model.n;
    let mut scout = Scout::new(model, samples);
    let mut rng = Rng::new(seed);
    let mut campaign = model.base.clone();
    let mut scores = model.empty_scores();
    let mut order = vec![0; n];
    for _ in 0..samples {
        campaign.copy_from_slice(&model.base);
        for (i, f) in model.fixtures.iter().enumerate() {
            let s = [
                f.home_sampler.sample(&mut rng),
                f.away_sampler.sample(&mut rng),
            ];
            scores[f.request_index] = s;
            model.add(&mut campaign, i, s);
        }
        model.standings(&mut order, &campaign, &scores, &mut rng);
        for (r, &t) in order.iter().enumerate() {
            scout.ranks[t * n + r] += 1;
            let p = (campaign[t].points - model.base[t].points - scout.offset) as usize;
            scout.joint[(t * scout.span + p) * n + r] += 1;
        }
    }
    scout
}
pub fn batched_scout(
    model: &Model,
    samples: usize,
    seed: i64,
    workers: usize,
) -> (Scout, Vec<Scout>) {
    let mut rng = Rng::new(seed);
    let seeds: Vec<_> = (0..10).map(|_| rng.int63()).collect();
    let simulate = |batch: usize| {
        let count = (batch + 1) * samples / 10 - batch * samples / 10;
        (batch, scout(model, count, seeds[batch]))
    };
    let next = AtomicUsize::new(0);
    let mut results = if workers <= 1 {
        (0..10).map(simulate).collect()
    } else {
        std::thread::scope(|scope| {
            let mut handles = Vec::new();
            for _ in 0..workers.min(4) {
                let next = &next;
                let simulate = &simulate;
                handles.push(scope.spawn(move || {
                    let mut local = Vec::new();
                    loop {
                        let batch = next.fetch_add(1, Ordering::Relaxed);
                        if batch >= 10 {
                            break;
                        }
                        local.push(simulate(batch));
                    }
                    local
                }));
            }
            handles
                .into_iter()
                .flat_map(|h| h.join().unwrap())
                .collect::<Vec<_>>()
        })
    };
    results.sort_by_key(|(i, _)| *i);
    let parts: Vec<_> = results.into_iter().map(|(_, r)| r).collect();
    let mut total = Scout::new(model, samples);
    for part in &parts {
        for (a, b) in total.ranks.iter_mut().zip(&part.ranks) {
            *a += b;
        }
        for (a, b) in total.joint.iter_mut().zip(&part.joint) {
            *a += b;
        }
    }
    (total, parts)
}
pub struct Bounds {
    pub current: Vec<i32>,
    pub min: Vec<i32>,
    pub max: Vec<i32>,
    // Closed-form conditional win bounds apply to standard 3/1/0 scoring
    // when wins are the second ranking key.
    current_wins: Vec<i32>,
    remaining: Vec<i32>,
    conditional_wins: bool,
    standard_scoring: bool,
}
impl Bounds {
    pub fn new(model: &Model) -> Self {
        let n = model.n;
        let current: Vec<_> = model.base[..n].iter().map(|c| c.points).collect();
        let current_wins: Vec<_> = model.base[..n].iter().map(|c| c.wins).collect();
        let mut remaining = vec![0; n];
        let mut min = current.clone();
        let mut max = current.clone();
        let c = &model.request.phase.championship;
        let w = if c.point_win < 0 { 3 } else { c.point_win };
        let d = if c.point_draw < 0 { 1 } else { c.point_draw };
        let l = if c.point_loss < 0 { 0 } else { c.point_loss };
        for f in &model.fixtures {
            for t in [f.home, f.away] {
                if t < n {
                    min[t] += w.min(d).min(l);
                    max[t] += w.max(d).max(l);
                    remaining[t] += 1;
                }
            }
        }
        let no_self_fixtures = model.fixtures.iter().all(|f| f.home != f.away);
        let conditional_wins = model.keys.starts_with(&[Key::Pt, Key::W])
            && c.point_win >= 0
            && c.point_draw >= 0
            && c.point_loss >= 0
            && model.request.phase.bonus_points == 0
            && no_self_fixtures;
        let standard_scoring = (c.point_win, c.point_draw, c.point_loss) == (3, 1, 0);
        Self {
            current,
            min,
            max,
            current_wins,
            remaining,
            conditional_wins,
            standard_scoring,
        }
    }
    #[inline]
    pub fn allowed(&self, t: usize, r: usize, added: i32) -> bool {
        let (first, last) = self.rank_range(t, added);
        (first..=last).contains(&r)
    }

    /// Whether a rank falls within the conservative interval implied by point bounds.
    /// A true result is not proof that the rank is reachable.
    pub fn rank_possible(&self, t: usize, r: usize) -> bool {
        if t >= self.current.len() || r >= self.current.len() {
            return false;
        }
        if self.min.len() != self.current.len() || self.max.len() != self.current.len() {
            return true;
        }
        let Some((&min_points, &max_points)) = self.min.get(t).zip(self.max.get(t)) else {
            return true;
        };
        let Some(min_added) = min_points.checked_sub(self.current[t]) else {
            return true;
        };
        let Some(max_added) = max_points.checked_sub(self.current[t]) else {
            return true;
        };
        let (best_first, _) = self.rank_range(t, max_added);
        let (_, worst_last) = self.rank_range(t, min_added);
        (best_first..=worst_last).contains(&r)
    }

    #[inline]
    fn rank_range(&self, t: usize, added: i32) -> (usize, usize) {
        let p = self.current[t] + added;
        let target_wins = self
            .conditional_wins
            .then(|| self.win_range(t, added))
            .flatten();
        let mut above = 0;
        let mut below = 0;
        for i in 0..self.current.len() {
            if i != t {
                if self.min[i] > p {
                    above += 1;
                } else if self.max[i] < p {
                    below += 1;
                } else if let Some((target_low, target_high)) = target_wins {
                    let rival_added = p - self.current[i];
                    if self.min[i] == p {
                        if let Some((low, _)) = self.win_range(i, rival_added) {
                            above += usize::from(low > target_high);
                        }
                    }
                    if self.max[i] == p {
                        if let Some((_, high)) = self.win_range(i, rival_added) {
                            below += usize::from(high < target_low);
                        }
                    }
                }
            }
        }
        (above, self.current.len() - 1 - below)
    }
    #[inline]
    fn win_range(&self, t: usize, added: i32) -> Option<(i32, i32)> {
        let matches = *self.remaining.get(t)?;
        let (min_added_wins, max_added_wins) = if self.standard_scoring {
            (
                (added - matches + 1).div_euclid(2).max(0),
                matches.min(added.div_euclid(3)),
            )
        } else {
            (0, matches)
        };
        (min_added_wins <= max_added_wins).then_some((
            self.current_wins[t] + min_added_wins,
            self.current_wins[t] + max_added_wins,
        ))
    }
    pub fn hard_bound(&self, t: usize, r: usize, pmf: &[(i32, f64)]) -> (f64, Vec<i32>) {
        let mut p = 0.;
        let mut totals = Vec::new();
        for &(added, mass) in pmf {
            if mass > 0. && self.allowed(t, r, added) {
                p += mass;
                totals.push(added);
            }
        }
        (p, totals)
    }
}
pub fn point_pmfs(model: &Model) -> Option<Vec<Vec<(i32, f64)>>> {
    if !point_proofs_supported(model) {
        return None;
    }
    if model
        .fixtures
        .iter()
        .any(|fixture| fixture.home == fixture.away)
    {
        return None;
    }
    if model
        .fixtures
        .iter()
        .any(|f| f.prob.iter().any(|p| !p.is_finite()))
    {
        return None;
    }
    let c = &model.request.phase.championship;
    let mut pmfs = Vec::new();
    for t in 0..model.n {
        let mut pmf = BTreeMap::from([(0, 1.)]);
        let mut remaining = 0;
        for f in &model.fixtures {
            if f.home != t && f.away != t {
                continue;
            }
            remaining += 1;
            if remaining > 39 {
                return None;
            }
            let gains = if f.home == t {
                [c.point_loss, c.point_draw, c.point_win]
            } else {
                [c.point_win, c.point_draw, c.point_loss]
            };
            let mut next = BTreeMap::new();
            for (added, p) in pmf {
                for o in 0..3 {
                    if f.prob[o] > 0. {
                        *next.entry(added + gains[o]).or_insert(0.) += p * f.prob[o];
                    }
                }
            }
            pmf = next;
        }
        pmfs.push(pmf.into_iter().collect());
    }
    Some(pmfs)
}
pub fn normalize(matrix: &mut [f64], n: usize) {
    for t in 0..n {
        let row = &mut matrix[t * n..(t + 1) * n];
        let sum: f64 = row.iter().sum();
        if sum > 0. {
            for p in row {
                *p /= sum;
            }
        }
    }
    for r in 0..n {
        let sum: f64 = (0..n).map(|t| matrix[t * n + r]).sum();
        if sum > 0. {
            for t in 0..n {
                matrix[t * n + r] /= sum;
            }
        }
    }
}
pub fn valid(matrix: &[f64], n: usize) -> bool {
    if matrix.iter().any(|p| !p.is_finite() || *p < 0. || *p > 1.) {
        return false;
    }
    (0..n).all(|t| (matrix[t * n..(t + 1) * n].iter().sum::<f64>() - 1.).abs() <= 1e-12)
        && (0..n).all(|r| ((0..n).map(|t| matrix[t * n + r]).sum::<f64>() - 1.).abs() <= 1e-12)
}

// A sparse balancing workspace keeps active cells in their original row-major
// order. That preserves the additions performed by normalize: row values are
// still added from left to right, and each column's values are added from top
// to bottom. Zeros can be omitted because adding either signed zero does not
// change a sum containing nonnegative values.
struct SparseBalance {
    indices: Vec<usize>,
    columns: Vec<usize>,
    row_offsets: Vec<usize>,
    column_sums: Vec<f64>,
    values: Vec<f64>,
}

impl SparseBalance {
    fn new(matrix: &[f64], n: usize) -> Option<Self> {
        let len = n.checked_mul(n)?;
        if n < 32 || matrix.len() != len || matrix.iter().any(|p| !p.is_finite() || *p < 0.) {
            return None;
        }

        let nonzero_count = matrix.iter().filter(|&&value| value != 0.).count();
        if nonzero_count > len / 4 {
            return None;
        }

        let mut indices = Vec::with_capacity(nonzero_count);
        let mut columns = Vec::with_capacity(nonzero_count);
        let mut row_offsets = Vec::with_capacity(n + 1);
        let mut values = Vec::with_capacity(nonzero_count);
        row_offsets.push(0);
        for row in 0..n {
            for column in 0..n {
                let index = row * n + column;
                if matrix[index] != 0. {
                    indices.push(index);
                    columns.push(column);
                    values.push(matrix[index]);
                }
            }
            row_offsets.push(indices.len());
        }

        Some(Self {
            indices,
            columns,
            row_offsets,
            column_sums: vec![0.; n],
            values,
        })
    }

    fn normalize(&mut self, n: usize) {
        for row in 0..n {
            let start = self.row_offsets[row];
            let end = self.row_offsets[row + 1];
            let sum: f64 = self.values[start..end].iter().sum();
            if sum > 0. {
                for value in &mut self.values[start..end] {
                    *value /= sum;
                }
            }
        }

        self.column_sums.fill(0.);
        for (&value, &column) in self.values.iter().zip(&self.columns) {
            self.column_sums[column] += value;
        }
        for (value, &column) in self.values.iter_mut().zip(&self.columns) {
            let sum = self.column_sums[column];
            if sum > 0. {
                *value /= sum;
            }
        }
    }

    fn copy_to_dense(&self, matrix: &mut [f64]) {
        for (&index, &value) in self.indices.iter().zip(&self.values) {
            matrix[index] = value;
        }
    }
}

pub fn balance(matrix: &mut [f64], n: usize) -> bool {
    if n.checked_mul(n) != Some(matrix.len()) {
        return false;
    }
    if balance_legacy(matrix, n) {
        return true;
    }

    let len = match n.checked_mul(n) {
        Some(len) if n > 0 && matrix.len() == len => len,
        _ => return false,
    };
    if matrix
        .iter()
        .any(|value| !value.is_finite() || !(0.0..=1.0).contains(value))
    {
        return false;
    }
    let row_residual = (0..n)
        .map(|row| (matrix[row * n..(row + 1) * n].iter().sum::<f64>() - 1.0).abs())
        .fold(0.0_f64, f64::max);
    let column_residual = (0..n)
        .map(|column| ((0..n).map(|row| matrix[row * n + column]).sum::<f64>() - 1.0).abs())
        .fold(0.0_f64, f64::max);
    if row_residual.max(column_residual) > 1e-6 {
        return false;
    }

    if let Some(repaired) = balance_additive(matrix, n) {
        if repaired.len() == len && valid(&repaired, n) {
            matrix.copy_from_slice(&repaired);
            return true;
        }
    }

    // A valid support can also converge too slowly for the legacy iteration
    // limit. Give only small, already near-valid matrices a bounded scaling
    // tail after the additive repair declines. Exact zeros remain zero under
    // row/column normalization; the unchanged `valid` tolerance is still the
    // sole success condition.
    if n <= 64 {
        let mut scaled = matrix.to_vec();
        for iteration in 0..40_000 {
            normalize(&mut scaled, n);
            if iteration % 100 == 0 && valid(&scaled, n) {
                matrix.copy_from_slice(&scaled);
                return true;
            }
        }
        if valid(&scaled, n) {
            matrix.copy_from_slice(&scaled);
            return true;
        }
    }
    false
}

fn balance_legacy(matrix: &mut [f64], n: usize) -> bool {
    if let Some(mut sparse) = SparseBalance::new(matrix, n) {
        for i in 0..20000 {
            sparse.normalize(n);
            if i % 100 == 0 {
                sparse.copy_to_dense(matrix);
                if valid(matrix, n) {
                    return true;
                }
            }
        }
        sparse.copy_to_dense(matrix);
        valid(matrix, n)
    } else {
        for i in 0..20000 {
            normalize(matrix, n);
            if i % 100 == 0 && valid(matrix, n) {
                return true;
            }
        }
        valid(matrix, n)
    }
}

/// Conservatively repairs an approximately doubly-stochastic candidate by
/// moving probability mass additively within bounded per-cell adjustments.
/// Exact zeros stay locked at zero, and very small positive cells stay fixed.
/// The factor bounds are numerical adjustment guards, not confidence bounds;
/// upstream estimator and uncertainty semantics remain unchanged.
pub fn balance_additive(matrix: &[f64], n: usize) -> Option<Vec<f64>> {
    let len = n.checked_mul(n)?;
    if n == 0 || matrix.len() != len || matrix.iter().any(|p| !p.is_finite() || *p < 0. || *p > 1.)
    {
        return None;
    }
    if valid(matrix, n) {
        return Some(matrix.to_vec());
    }
    // Dense residual flow is intended for the small finalist matrices where
    // multiplicative scaling stalls; bound both graph size and augmentation work.
    if n > 64 {
        return None;
    }

    #[derive(Clone)]
    struct Edge {
        to: usize,
        rev: usize,
        cap: f64,
        cost: f64,
    }
    fn add_edge(graph: &mut [Vec<Edge>], from: usize, to: usize, cap: f64, cost: f64) -> usize {
        let forward = graph[from].len();
        let reverse = graph[to].len();
        graph[from].push(Edge {
            to,
            rev: reverse,
            cap,
            cost,
        });
        graph[to].push(Edge {
            to: from,
            rev: forward,
            cap: 0.,
            cost: -cost,
        });
        forward
    }

    let source = 2 * n;
    let sink = source + 1;
    let mut graph = vec![Vec::<Edge>::new(); sink + 1];
    let mut balances = vec![0.; 2 * n];
    for row in 0..n {
        let sum: f64 = matrix[row * n..(row + 1) * n].iter().sum();
        balances[row] = 1. - sum;
    }
    for col in 0..n {
        let sum: f64 = (0..n).map(|row| matrix[row * n + col]).sum();
        balances[n + col] = sum - 1.;
    }

    let mut operations = Vec::new();
    for row in 0..n {
        for col in 0..n {
            let index = row * n + col;
            let value = matrix[index];
            if value == 0. || value <= 1e-15 || value * 0.5 == 0. {
                continue;
            }
            let lower = value * 0.5;
            let upper = (value * 2.).min(1.);
            let cost = 1. - value.ln();
            let add_cap = upper - value;
            if add_cap > 0. {
                let edge = add_edge(&mut graph, row, n + col, add_cap, cost);
                operations.push((index, row, edge, add_cap, 1.));
            }
            let remove_cap = value - lower;
            if remove_cap > 0. {
                let edge = add_edge(&mut graph, n + col, row, remove_cap, cost);
                operations.push((index, n + col, edge, remove_cap, -1.));
            }
        }
    }

    let mut required = 0.;
    for (node, &balance) in balances.iter().enumerate() {
        if balance > 1e-15 {
            add_edge(&mut graph, source, node, balance, 0.);
            required += balance;
        } else if balance < -1e-15 {
            add_edge(&mut graph, node, sink, -balance, 0.);
        }
    }
    if !required.is_finite() || required == 0. {
        return None;
    }

    let mut sent = 0.;
    let node_count = graph.len();
    let mut augmentations = 0usize;
    let mut edge_visits = 0usize;
    while required - sent > 1e-15 {
        augmentations += 1;
        if augmentations > 20_000 {
            return None;
        }
        let mut distance = vec![f64::INFINITY; node_count];
        let mut previous = vec![None::<(usize, usize)>; node_count];
        distance[source] = 0.;
        for _ in 0..node_count {
            let mut changed = false;
            for from in 0..node_count {
                if !distance[from].is_finite() {
                    continue;
                }
                for (edge_index, edge) in graph[from].iter().enumerate() {
                    edge_visits += 1;
                    if edge_visits > 8_000_000 {
                        return None;
                    }
                    if edge.cap <= 1e-15 {
                        continue;
                    }
                    let next = distance[from] + edge.cost;
                    if next < distance[edge.to] - 1e-14 {
                        distance[edge.to] = next;
                        previous[edge.to] = Some((from, edge_index));
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        if previous[sink].is_none() {
            return None;
        }
        let mut amount = required - sent;
        let mut at = sink;
        let mut hops = 0usize;
        while at != source {
            hops += 1;
            if hops > node_count {
                return None;
            }
            let (from, edge) = previous[at]?;
            amount = amount.min(graph[from][edge].cap);
            at = from;
        }
        if !amount.is_finite() || amount <= 1e-15 {
            return None;
        }
        at = sink;
        hops = 0;
        while at != source {
            hops += 1;
            if hops > node_count {
                return None;
            }
            let (from, edge_index) = previous[at]?;
            let to = graph[from][edge_index].to;
            let reverse = graph[from][edge_index].rev;
            graph[from][edge_index].cap -= amount;
            graph[to][reverse].cap += amount;
            at = from;
        }
        sent += amount;
    }

    let mut result = matrix.to_vec();
    for (index, from, edge, original_cap, sign) in operations {
        let used = (original_cap - graph[from][edge].cap).max(0.);
        result[index] += sign * used;
    }
    if valid(&result, n)
        && result.iter().zip(matrix).all(|(after, before)| {
            if *before == 0. || *before <= 1e-15 || *before * 0.5 == 0. {
                after.to_bits() == before.to_bits()
            } else {
                let lower = *before * 0.5;
                let upper = (*before * 2.).min(1.);
                let slack = 4. * f64::EPSILON * before;
                *after > 0. && *after + slack >= lower && *after <= upper + slack
            }
        })
    {
        Some(result)
    } else {
        None
    }
}
pub fn matched(
    model: &Model,
    scout: &Scout,
    pmfs: &[Vec<(i32, f64)>],
    bounds: &Bounds,
) -> Vec<f64> {
    let n = model.n;
    let means: Vec<f64> = pmfs
        .iter()
        .enumerate()
        .map(|(t, p)| bounds.current[t] as f64 + p.iter().map(|(s, p)| *s as f64 * p).sum::<f64>())
        .collect();
    let weights: Vec<f64> = (0..n * n)
        .map(|i| (-(means[i / n] - means[i % n]).abs() / 3.).exp())
        .collect();
    let mut raw = vec![0.; n * n];
    for t in 0..n {
        let mut matched = vec![0.; n];
        let mut shrunk = vec![0.; n];
        for &(added, mass) in &pmfs[t] {
            if mass <= 0. {
                continue;
            }
            let final_points = bounds.current[t] + added;
            let mut group = vec![0; n];
            let mut weighted = vec![0.; n];
            let mut group_total = 0;
            let mut weight_total = 0.;
            for donor in 0..n {
                let row = scout.row(donor, final_points - bounds.current[donor], n);
                let count: usize = row.iter().sum();
                if count == 0 {
                    continue;
                }
                let w = weights[t * n + donor];
                group_total += count;
                weight_total += count as f64 * w;
                for (r, &hits) in row.iter().enumerate() {
                    group[r] += hits;
                    weighted[r] += hits as f64 * w;
                }
            }
            if group_total == 0 {
                continue;
            }
            let own = scout.row(t, added, n);
            let own_count: usize = own.iter().sum();
            let (first_rank, last_rank) = bounds.rank_range(t, added);
            for r in 0..n {
                if r < first_rank || r > last_rank {
                    continue;
                }
                if weight_total > 0. {
                    matched[r] += mass * weighted[r] / weight_total;
                }
                let hits = own.get(r).copied().unwrap_or(0);
                shrunk[r] += mass * (hits as f64 + 5. * group[r] as f64 / group_total as f64)
                    / (own_count + 5) as f64;
            }
        }
        for r in 0..n {
            raw[t * n + r] = if scout.ranks[t * n + r] <= 10 {
                matched[r]
            } else {
                shrunk[r]
            };
        }
    }
    for _ in 0..100 {
        normalize(&mut raw, n);
    }
    raw
}

fn effective_impossible_ranks(proved: &[bool], hits: &[usize]) -> Vec<bool> {
    (0..hits.len())
        .map(|i| proved.get(i).copied().unwrap_or(false) && hits[i] == 0)
        .collect()
}

pub fn zero_upper(samples: usize) -> f64 {
    if samples == 0 {
        1.
    } else {
        -((0.05f64).ln() / samples as f64).exp_m1()
    }
}

pub fn point_proofs_supported(model: &Model) -> bool {
    let c = &model.request.phase.championship;
    model.keys.first() == Some(&Key::Pt)
        && model.request.phase.bonus_points == 0
        && c.point_win >= 0
        && c.point_draw >= 0
        && c.point_loss >= 0
}

fn clipped_zero_upper(samples: usize, hard_bound: f64, rank_possible: bool) -> f64 {
    if !rank_possible {
        0.
    } else if hard_bound > 0. {
        zero_upper(samples).min(hard_bound)
    } else {
        zero_upper(samples)
    }
}

pub fn work_per_sample(model: &Model) -> u64 {
    if model.fixtures.is_empty() {
        (model.n + 1) as u64
    } else {
        (model.fixtures.len() + model.n) as u64
    }
}
const POOL_SAMPLES: usize = 100_000;

pub fn production(model: &Model, seed: i64, workers: usize) -> Vec<Estimate> {
    production_logged(model, seed, workers, None)
}
pub fn production_logged(
    model: &Model,
    seed: i64,
    workers: usize,
    log: Option<&RequestLog>,
) -> Vec<Estimate> {
    let samples = POOL_SAMPLES;
    let phase = Instant::now();
    let (scout, _) = batched_scout(model, samples, derive(seed, "pooled-point-scout"), workers);
    if let Some(log) = log {
        log.stage(
            "pool.mc",
            phase,
            json!({"samples":samples,"batches":10,"workers":workers,
            "work":samples as u64 * work_per_sample(model),
            "stream_seed":derive(seed,"pooled-point-scout")}),
        );
    }
    let phase = Instant::now();
    let work = work_per_sample(model) * samples as u64;
    let bounds = Bounds::new(model);
    let rank_proof_compatible = point_proofs_supported(model);
    let pmfs = point_pmfs(model);
    if let Some(log) = log {
        log.stage(
            "pool.point_pmfs",
            phase,
            json!({"supported":pmfs.is_some()}),
        );
    }
    // An observed native season is itself a concrete reachability witness. If
    // it contradicts a conservative screen, keep the observation authoritative.
    let impossible =
        effective_impossible_ranks(&crate::rank_support::impossible_ranks(model), &scout.ranks);
    let phase = Instant::now();
    let guide = if scout
        .ranks
        .iter()
        .zip(&impossible)
        .any(|(&hits, &excluded)| hits == 0 && !excluded)
    {
        pmfs.as_ref()
            .map(|pmfs| matched(model, &scout, pmfs, &bounds))
    } else {
        None
    };
    if let Some(log) = log {
        log.stage(
            "pool.matched_guide",
            phase,
            json!({"supported": guide.is_some()}),
        );
    }
    let mut estimates = Vec::with_capacity(model.n * model.n);
    for t in 0..model.n {
        for r in 0..model.n {
            let index = t * model.n + r;
            let hits = scout.ranks[index];
            let p = hits as f64 / samples as f64;
            let se = (p * (1. - p) / (samples - 1) as f64).sqrt();
            let mut upper = if hits == 0 { zero_upper(samples) } else { 0. };
            let mut hard_bound = 0.;
            let mut rank_possible = true;
            let proved_impossible = impossible.get(index).copied().unwrap_or(false);
            if hits == 0 {
                if rank_proof_compatible {
                    rank_possible = bounds.rank_possible(t, r);
                }
                if let Some(pmfs) = pmfs.as_ref() {
                    hard_bound = bounds.hard_bound(t, r, &pmfs[t]).0;
                }
                upper = clipped_zero_upper(samples, hard_bound, rank_possible);
            }
            if proved_impossible {
                upper = 0.;
            }
            let pool_guide = if hits == 0 && hard_bound > 0. && rank_possible && !proved_impossible
            {
                guide.as_ref().map_or(0., |matrix| matrix[index])
            } else {
                0.
            };
            let pool_guide = if pool_guide.is_finite() {
                pool_guide
            } else {
                0.
            };
            estimates.push(Estimate {
                probability: p,
                pool_guide,
                std_err: se,
                samples,
                hits,
                ess: hits as f64,
                meets_precision_goal: hits >= 10 && p > 0. && se / p <= 0.5,
                max_event_weight_share: if hits > 0 { 1. / hits as f64 } else { 0. },
                mean_weight: 1.,
                work_spent: work,
                available: true,
                relative_se: if p > 0. { Some(se / p) } else { None },
                design: "plain_mc".into(),
                reachability: if proved_impossible {
                    "impossible_by_points".into()
                } else {
                    String::new()
                },
                zero_hit_upper_95: upper,
                ..Default::default()
            });
        }
    }
    if model.n > 64 {
        // For large tables, one concrete season can settle many ranks whose
        // donor estimate already contradicts the native sample.
        witness_guides(model, &mut estimates, seed, true);
    }
    estimates
}

fn plausible_donor(estimate: &Estimate, native_samples: usize) -> bool {
    estimate.probability == 0.
        && estimate.hits == 0
        && !estimate.reachability.starts_with("impossible")
        && estimate.pool_guide > 0.
        && estimate.pool_guide <= zero_upper(native_samples).min(estimate.zero_hit_upper_95)
}

fn witness_guides(model: &Model, estimates: &mut [Estimate], seed: i64, oversized_only: bool) {
    let needed: Vec<_> = estimates
        .iter()
        .map(|e| {
            e.pool_guide > 0.
                && (!oversized_only || e.pool_guide > e.zero_hit_upper_95)
                && e.probability == 0.
                && e.hits == 0
                && !e.reachability.starts_with("impossible")
                && !matches!(
                    e.reachability.as_str(),
                    "witness" | "reachable_by_construction"
                )
        })
        .collect();
    let found = witnesses::find(model, &needed, derive(seed, "pooled-point-witness"));
    for (e, witnessed) in estimates.iter_mut().zip(found) {
        if witnessed {
            e.reachability = "witness".into();
        }
    }
}

pub fn borrow_remaining(model: &Model, estimates: &mut [Estimate], seed: i64) {
    witness_guides(model, estimates, seed, false);
    // Retain a verified zero if the final few fixtures exceed the integration budget.
    if model.fixtures.len() <= 2 {
        return;
    }
    allocate_borrowed(estimates, model.n, POOL_SAMPLES);
}

fn allocate_borrowed(estimates: &mut [Estimate], n: usize, native_samples: usize) {
    let upper = zero_upper(native_samples);
    let mut candidates: Vec<_> = estimates
        .iter()
        .enumerate()
        .filter_map(|(i, e)| {
            (matches!(
                e.reachability.as_str(),
                "witness" | "reachable_by_construction"
            ) && plausible_donor(e, native_samples))
            .then_some(i)
        })
        .collect();
    if candidates.is_empty() {
        return;
    }
    candidates.sort_by(|&a, &b| estimates[b].pool_guide.total_cmp(&estimates[a].pool_guide));
    let mut checks = 100_000usize;
    // A four-cell exchange preserves both margins without rescaling measured tails.
    // Spend at most 1% of any observed cell, shared across all exchanges.
    let mut spare: Vec<_> = estimates
        .iter()
        .map(|e| {
            if e.design == "plain_mc" && e.hits > 0 {
                e.probability * 0.01
            } else {
                0.
            }
        })
        .collect();
    let mut team_budget = vec![upper; n];
    let mut rank_budget = team_budget.clone();
    for i in candidates {
        if checks == 0 {
            break;
        }
        let (team, rank) = (i / n, i % n);
        let p = estimates[i].pool_guide;
        if p > team_budget[team].min(rank_budget[rank]) {
            continue;
        }
        let mut best = None;
        let mut capacity = 0.;
        'rectangle: for (s, &a) in spare[team * n..(team + 1) * n].iter().enumerate() {
            if a < p || a <= capacity {
                continue;
            }
            for t in 0..n {
                if checks == 0 {
                    break 'rectangle;
                }
                checks -= 1;
                let available = a.min(spare[t * n + rank]).min(spare[t * n + s]);
                if available >= p && available > capacity {
                    capacity = available;
                    best = Some((team * n + s, t * n + rank, t * n + s));
                }
            }
        }
        if let Some((a, b, c)) = best {
            for (peer, delta) in [(a, -p), (b, -p), (c, p)] {
                estimates[peer].probability += delta;
                spare[peer] -= p;
                estimates[peer].relative_se =
                    Some(estimates[peer].std_err / estimates[peer].probability);
            }
            team_budget[team] -= p;
            rank_budget[rank] -= p;
            estimates[i].probability = p;
            estimates[i].design = "matched_point_pool".into();
            estimates[i].meets_precision_goal = false;
            estimates[i].relative_se = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{balance, balance_additive, valid, Bounds};
    use crate::{
        model::{Championship, Game, Model, Phase, Request, Team},
        rng::Rng,
    };

    fn model_with_unplayed_game(bonus_points: i32, home_id: i32, away_id: i32) -> Model {
        Model::new(Request {
            id: 1,
            zones: vec![],
            phase: Phase {
                sort: "pt".into(),
                championship: Championship {
                    point_win: 3,
                    point_draw: 1,
                    point_loss: 0,
                },
                bonus_points,
                bonus_points_threshold: 0,
            },
            games: vec![Game {
                id: 1,
                home_id,
                away_id,
                home_score: 0,
                away_score: 0,
                home_power: 1.,
                away_power: 1.,
                played: false,
            }],
            team_groups: vec![
                Team {
                    team_id: 1,
                    add_sub: 0,
                    bias: 0,
                },
                Team {
                    team_id: 2,
                    add_sub: 0,
                    bias: 0,
                },
            ],
        })
        .unwrap()
    }

    #[test]
    fn point_pmfs_reject_bonus_scoring_and_unplayed_self_fixtures() {
        let bonus = model_with_unplayed_game(1, 1, 2);
        assert!(super::point_pmfs(&bonus).is_none());

        let self_fixture = model_with_unplayed_game(0, 1, 1);
        assert!(super::point_pmfs(&self_fixture).is_none());

        let supported = model_with_unplayed_game(0, 1, 2);
        assert!(super::point_pmfs(&supported).is_some());
    }

    #[test]
    fn borrowing_is_a_last_resort_at_the_observed_sample_size() {
        let samples = 20_000;
        let cells = || {
            [0., 0.5, 0.5, 0.5, 0.25, 0.25, 0.5, 0.25, 0.25].map(|p| super::Estimate {
                probability: p,
                hits: (p * samples as f64) as usize,
                samples,
                design: "plain_mc".into(),
                ..Default::default()
            })
        };
        for (donor, evidence, expected) in [
            (0.05, "witness", 0.),
            (0.0001, "undecided", 0.),
            (0.0001, "impossible_by_points", 0.),
            (0.0001, "witness", 0.0001),
        ] {
            let mut e = cells();
            e[0].pool_guide = donor;
            e[0].zero_hit_upper_95 = super::zero_upper(samples);
            e[0].reachability = evidence.into();
            super::allocate_borrowed(&mut e, 3, samples);
            assert_eq!(e[0].probability, expected);
            assert!(valid(&e.map(|x| x.probability), 3));
        }
        let mut e = cells();
        e[4].hits = 0;
        e[4].pool_guide = 0.0001;
        e[4].reachability = "reachable_by_construction".into();
        e[4].design = "conditioned".into();
        super::allocate_borrowed(&mut e, 3, samples);
        assert_eq!(e[4].probability, 0.25);
    }

    #[test]
    fn multiple_borrowed_places_cannot_exceed_the_zero_hit_budget_for_a_zone() {
        let samples = 20_000;
        let mut e = [
            0., 0., 0.5, 0.5, 0.5, 0.5, 0., 0., 0.25, 0.25, 0.25, 0.25, 0.25, 0.25, 0.25, 0.25,
        ]
        .map(|p| super::Estimate {
            probability: p,
            hits: (p * samples as f64) as usize,
            samples,
            design: "plain_mc".into(),
            ..Default::default()
        });
        for cell in &mut e[..2] {
            cell.pool_guide = 0.0001;
            cell.zero_hit_upper_95 = super::zero_upper(samples);
            cell.reachability = "witness".into();
        }
        super::allocate_borrowed(&mut e, 4, samples);
        assert_eq!(e[0].probability + e[1].probability, 0.0001);
        assert!(valid(&e.map(|cell| cell.probability), 4));
    }

    #[test]
    fn native_standings_hit_overrides_conflicting_impossibility_bit() {
        let model = model_with_unplayed_game(0, 1, 2);
        let scout = super::scout(&model, 64, 11);
        let observed = scout.ranks.iter().position(|&hits| hits > 0).unwrap();
        let mut proved = vec![false; model.n * model.n];
        proved[observed] = true;

        let effective = super::effective_impossible_ranks(&proved, &scout.ranks);
        assert!(!effective[observed]);
        assert!(effective
            .iter()
            .enumerate()
            .all(|(i, &impossible)| !impossible || scout.ranks[i] == 0));
    }

    #[test]
    fn rank_possible_respects_forced_point_order_and_invalid_indexes() {
        let bounds = Bounds {
            current: vec![0, 0],
            min: vec![0, 1],
            max: vec![0, 1],
            current_wins: vec![0, 0],
            remaining: vec![0, 0],
            conditional_wins: false,
            standard_scoring: false,
        };
        assert!(!bounds.rank_possible(0, 0));
        assert!(bounds.rank_possible(0, 1));
        assert!(!bounds.rank_possible(2, 0));
        assert!(!bounds.rank_possible(0, 2));

        let missing_bounds = Bounds {
            current: vec![0, 0],
            min: Vec::new(),
            max: vec![0, 1],
            current_wins: vec![0, 0],
            remaining: vec![0, 0],
            conditional_wins: false,
            standard_scoring: false,
        };
        assert!(missing_bounds.rank_possible(0, 0));
        let truncated_rival_bounds = Bounds {
            current: vec![0, 0],
            min: vec![0],
            max: vec![0, 1],
            current_wins: vec![0, 0],
            remaining: vec![0, 0],
            conditional_wins: false,
            standard_scoring: false,
        };
        assert!(truncated_rival_bounds.rank_possible(0, 0));

        let unrepresentable_bounds = Bounds {
            current: vec![i32::MIN],
            min: vec![i32::MAX],
            max: vec![i32::MAX],
            current_wins: vec![0],
            remaining: vec![0],
            conditional_wins: false,
            standard_scoring: false,
        };
        assert!(unrepresentable_bounds.rank_possible(0, 0));
    }

    #[test]
    fn unsupported_gd_first_model_keeps_empirical_upper_for_zero_hit_rank() {
        let model = Model::new(Request {
            id: 2,
            zones: vec![],
            phase: Phase {
                sort: "gd,pt".into(),
                championship: Championship {
                    point_win: 3,
                    point_draw: 1,
                    point_loss: 0,
                },
                bonus_points: 0,
                bonus_points_threshold: 0,
            },
            games: vec![Game {
                id: 1,
                home_id: 1,
                away_id: 2,
                home_score: 0,
                away_score: 20,
                home_power: 1.,
                away_power: 0.1,
                played: true,
            }]
            .into_iter()
            .chain((2..5).map(|id| Game {
                id,
                home_id: 1,
                away_id: 2,
                home_score: 0,
                away_score: 0,
                home_power: 2.,
                away_power: 0.,
                played: false,
            }))
            .collect(),
            team_groups: vec![
                Team {
                    team_id: 1,
                    add_sub: -100,
                    bias: 0,
                },
                Team {
                    team_id: 2,
                    add_sub: 0,
                    bias: 0,
                },
            ],
        })
        .unwrap();
        assert!(!super::point_proofs_supported(&model));
        assert!(!Bounds::new(&model).rank_possible(0, 0));

        let mut campaign = model.base.clone();
        let mut scores = model.empty_scores();
        let mut order = vec![0; model.n];
        for i in 0..model.fixtures.len() {
            let score = [7, 0];
            scores[model.fixtures[i].request_index] = score;
            model.add(&mut campaign, i, score);
        }
        model.standings(&mut order, &campaign, &scores, &mut Rng::new(1));
        assert_eq!(order[0], 0, "supported 7–0 scorelines reach first place");

        let estimate = super::production(&model, 19, 1)[0].clone();
        assert_eq!(estimate.hits, 0);
        assert_eq!(estimate.probability, 0.);
        assert!(estimate.zero_hit_upper_95 > 0.);
        assert_eq!(
            estimate.zero_hit_upper_95,
            super::zero_upper(estimate.samples)
        );
    }

    #[test]
    fn additive_balance_repairs_small_ill_conditioned_matrix() {
        let matrix = vec![1. - 1e-6, 1e-6, 2e-6, 1. - 2e-6];
        let mut multiplicative = matrix.clone();
        assert!(!super::balance_legacy(&mut multiplicative, 2));
        let balanced = balance_additive(&matrix, 2).expect("bounded additive repair");
        assert!(valid(&balanced, 2));
        assert!(balanced.iter().all(|p| (0.0..=1.0).contains(p)));
        for (&before, &after) in matrix.iter().zip(&balanced) {
            assert!(after >= before * 0.5 && after <= (before * 2.).min(1.));
            assert!(after > 0.);
        }
    }

    #[test]
    fn balance_falls_back_to_bounded_additive_repair_after_legacy_exhaustion() {
        let mut matrix = vec![1. - 1e-6, 1e-6, 2e-6, 1. - 2e-6];
        assert!(balance(&mut matrix, 2));
        assert!(valid(&matrix, 2));
        assert!(matrix.iter().all(|value| *value > 0.));
    }

    #[test]
    fn additive_balance_leaves_already_valid_matrix_bitwise_unchanged() {
        let matrix = vec![0.8, 0.2, 0.2, 0.8];
        let balanced = balance_additive(&matrix, 2).unwrap();
        assert_eq!(
            balanced
                .iter()
                .map(|value| value.to_bits())
                .collect::<Vec<_>>(),
            matrix
                .iter()
                .map(|value| value.to_bits())
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn additive_balance_keeps_zeros_and_fails_atomically_without_support() {
        let matrix = vec![1., 0., 0., 0.];
        assert_eq!(balance_additive(&matrix, 2), None);
        assert_eq!(matrix, vec![1., 0., 0., 0.]);
        let incompatible = vec![1. - 1e-6, 1e-6, 1e-9, 1. - 1e-9];
        assert_eq!(balance_additive(&incompatible, 2), None);
        let mut incompatible_legacy = incompatible.clone();
        assert!(!balance(&mut incompatible_legacy, 2));
    }

    #[test]
    fn additive_balance_locks_tiny_cells_and_checks_bad_inputs() {
        let tiny = vec![
            1. - 3e-6,
            3e-6,
            1e-40,
            1e-6,
            1. - 4e-6,
            3e-6,
            2e-6,
            2e-6,
            1. - 3e-6,
        ];
        let balanced = balance_additive(&tiny, 3).expect("repair while retaining tiny mass");
        assert_eq!(balanced[2].to_bits(), tiny[2].to_bits());
        assert!(valid(&balanced, 3));
        assert_eq!(balance_additive(&[f64::NAN, 0., 0., 1.], 2), None);
        assert_eq!(balance_additive(&[-0.1, 0., 0., 1.], 2), None);
        assert_eq!(balance_additive(&[0., 1.], 2), None);
    }

    #[test]
    fn integrated_repair_preserves_tiny_cell_at_legacy_exhaustion() {
        let tiny = vec![
            1. - 3e-6,
            3e-6,
            1e-40,
            1e-6,
            1. - 4e-6,
            3e-6,
            2e-6,
            2e-6,
            1. - 3e-6,
        ];
        let mut legacy = tiny.clone();
        assert!(!super::balance_legacy(&mut legacy, 3));
        assert!(legacy[2] <= 1e-15);

        let mut repaired = tiny;
        assert!(balance(&mut repaired, 3));
        assert_eq!(repaired[2].to_bits(), legacy[2].to_bits());
        assert!(valid(&repaired, 3));
    }

    #[test]
    fn additive_balance_repairs_nontrivial_near_deterministic_matrix() {
        let matrix = vec![
            1. - 3e-6,
            3e-6,
            0.,
            1e-6,
            1. - 4e-6,
            3e-6,
            2e-6,
            2e-6,
            1. - 3e-6,
        ];
        let balanced = balance_additive(&matrix, 3).expect("bounded repair");
        assert!(valid(&balanced, 3));
        assert_eq!(balanced[2].to_bits(), 0f64.to_bits());
        assert!(matrix.iter().zip(&balanced).all(|(before, after)| {
            if *before == 0. {
                *after == 0.
            } else {
                *after >= before * 0.5 && *after <= (before * 2.).min(1.)
            }
        }));
    }
}
