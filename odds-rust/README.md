# Rust odds and ratings service

The native Rust odds and ratings service first tries final-round scoreline
integration. Otherwise it uses cost-selected outcome stratification when
affordable, or each team's own rank frequencies across 100,000 simulated seasons.
Matches on final points guide recovery of unobserved ranks; bounded borrowing
requires a verified complete season under the competition's tiebreak rules.
A separate scout measures game importance.
The pipeline also uses exact point PMFs, impossibility proofs, conditional sampling, rank-directed
importance sampling, neighborhood and constructive witnesses, point-tilt/gap
rescues, cross-team witness reuse, directional/constraint peer rescues, propagated
domains, reduced fixtures, and final matrix reconciliation.

The executable does not call Go and does not read the golden probabilities.
The former Go odds/ratings service has been removed. Saved Go oracle fixtures
remain for regression tests; historical comparison tools require a frozen Go
test binary or an earlier checkout. The separate Rust SofaScore fetcher lives in
`sofascore-fetch-rust/` and is built by Rails setup and deployment. See its
README for browser emulation and native build prerequisites.
The default coverage profile
adds a bounded portfolio for remaining zero cells, targeting order-of-magnitude
estimates. Earlier sampling stages and acceptance gates are preserved; the
additional portfolio uses deterministic work limits and the documented
rough-estimate gates below.
`RUST_ODDS_RARE_TAIL=0` disables the additional portfolio.

After the bounded portfolio and the existing recovery stages, coverage gives
unresolved cells additional sampling outside the portfolio's work cap. This
applies to points-first groups of up to 64 teams with 3/1/0 scoring, no bonus
points, and 1–256 remaining fixtures. Every fixture must be between group teams.
Estimation and confirmation each train an independent proposal for the target
team's results.
Each stream divides a budget of 524,288 final draws across eligible cells.
A pilot of up to 4,096 draws estimates how many draws the cell needs to reach
128 effective samples. The final batch targets at least 16,384 draws when the
cell's share of the budget allows it.

For positions still unresolved near either end of the table, a particle filter
simulates the target team's matches first. It then completes each rival's
schedule in turn, resampling partial seasons according to the points still
available to the other rivals. Independent groups of particles provide the
estimate and its uncertainty. Both stages preserve previously established
probability bounds. Set `RUST_ODDS_TAIL_ALGORITHM=conditioned` or `particles`
to run either stage alone, or `off` to disable both.

The [small-group benchmark](../experiments/rare_positions/results/all-group-sizes-tail-coverage.csv)
compares the previous size cutoff with the expanded sampler on 17 fixtures
at seed 808. Seeds 809 and 810 repeat the four snapshots with gaps and one
20-team control. Counts use the final response from `estimate` with four
workers. Timing columns record elapsed seconds for separate, sequential
release runs on six fixtures at seed 808. To compare the sampler on a small
fixture, run `golaberto-odds estimate INPUT OUTPUT SEED 4` with the default
settings and again with `RUST_ODDS_TAIL_ALGORITHM=off`.

The conditional sampler schedules estimation and confirmation independently.
When a target outcome pattern is sampled repeatedly, it can reuse the valid
outcomes and rank probabilities for each team's reachable point totals. In the
rank calculation, a rival with probability one shifts the required count by
one, and only rivals with fractional probabilities need multiplication.

The [sampler benchmark results](../experiments/rare_positions/results/odds-sampler-speed.csv)
include two elapsed-time measurements per release build on eight fixtures.
Each timing used `golaberto-odds estimate INPUT OUTPUT 808 4` with request
logging disabled. The total time averaged 133.94 seconds before the change
and 64.69 seconds after it. All 43 fixture and seed combinations in the file
also returned identical JSON through `POST /odds`.

The coverage profile also enables the bounded **family fallback** by default.
It learns rival points/wins patterns from failed native confirmation batches,
then fits proposals only for cells still at zero after all native searches.
Successful native estimates are preserved. No enabling flags are needed;
`RUST_ODDS_FAMILY_FALLBACK=0` disables this fallback. Rebuild and restart the
Rust service to apply the change.

The coverage profile enables the **lean target-overflow tree fallback** by
default. It handles remaining zeros with 1–256 target-result paths, processing
65–256-path candidates before smaller trees. Its five-draw pilots and two-draw
leaf minimum use the remaining original confirmation budget, after native and
family searches.
No enabling flags are needed; `RUST_ODDS_TARGET_OVERFLOW_TREE=0` disables it.
Rebuild and restart the Rust service to apply the default.

Large-league native recovery (33–64 teams) admits constructors and pilots by
conservative modeled work costs. It considers up to 128 candidates as a safety
limit, replacing the former 28-cell default and equal per-cell quotas. Training
uses at most two thirds of the existing native stage capacity, reserving the
rest for independent final sampling. Pilots request 256 draws, with a 32-draw
minimum. Unused constructor and sampling grants return to the budget at
deterministic barriers. The smaller-league Union/adaptive training path retains
its established proposal selection and training limits.

Ordinary final pairs and additional confirmations use proposal-specific upper
work bounds, including fixed preparation for each independent sampler call.
Confirmation rounds recycle unused main/check grants before considering more
candidates; an expensive candidate does not block cheaper later candidates.
Main-only results cannot publish. Deterministic draw-budget mode retains draw
counts as its accounting unit. Existing total work capacities and quality
thresholds are retained. Analytic zero recovery also rejects conflicting
evidence from completed native samples.

Expected-cohort and late complete-tree recovery also use a secondary 128-cell
safety limit. Cohorts admit bounded construction and pilots first, then price
final work from the constructed proposal. Sampled cohort requests derive from
pilot costs and a work ceiling, with a conservative 1,000-draw pair admission
floor. Each next draw requires its conservative allowance; a partial fixed-length
stream cannot publish. Complete-tree root
counting now requires a conservative setup/enumeration allowance before work
starts; unused grants are returned before the next candidate.

The target-overflow fallback admits remaining cells with 1–256 target paths by
default. Candidates with 65–256 paths retain priority and ordering ahead of
1–64-path candidates. `RUST_ODDS_EXPERIMENT_TARGET_TREE_MIN_ROOTS=65` restores
the former eligibility boundary; values clamp to 1–65. The fallback retains the
same confirmation bank and publication gates, and uses only
leftover work for these candidates. Broader eligibility can increase CPU and
latency. See the [separate and combined measurements](../experiments/rare_positions/2026-10-07-isolated-recovery-changes/README.md).

The native service serves `/spi`, `/eval`, `/historic_ratings`, and
`/player_ratings` alongside `/odds`. It does not run or proxy another service.
The standalone Diesel `stats` service has been removed; its active player
formulas and regression fixtures now live in the local `player-ratings` crate.
One release binary serves all five application endpoints on port 6577.

## Outcome stratification and general search

The odds API tries final-round integration before outcome stratification and
simulation. It integrates small supported score spaces with at most two
remaining fixtures, or combines disjoint remaining matches conditional on the
target team's scoreline, with residual tied comparisons sampled separately.
Eligibility includes at most 24 teams and no bonus points. Unsupported or
unaffordable requests continue through the general pipeline. A completely
integrated request skips targeted search and borrowing.

The Rust standings sorter follows Ruby's numeric head-to-head rules.
It builds comparison mini-tables from the teams tied on points and recursively
resolves narrower ties. When the whole current table is tied, or it contains
only two teams, it skips head-to-head and continues with the next ranking key.
Point adjustments and bias are retained in mini-tables. Games are applied as
played history followed by simulated fixtures; the latest result in each
home/away direction is used for head-to-head comparisons.
The model indexes those directed results once. Each comparison visits only
games touching the compared teams, retaining the same recursive mini-table
rules without rescanning the match history.

The odds API compares the estimated work of outcome stratification with a
100,000-season simulation of the same model.
The checked plan accounts for outcome paths, score support, campaign copies,
ranking comparisons, and conditional draws. These are logical work estimates,
rather than a wall-clock deadline. Team count and a `pt,head` sort
prefix do not select the strategy. Cheap plans can use other ranking orders,
repeated pairings, and opponents outside the group. Bonus-point rules and
Poisson means above 32 still use the general estimator.

The strategy enumerates win/draw/loss paths and calculates their prior
probabilities from the existing Poisson score distributions. Score-independent
ranking comparisons contribute their full path mass directly; unresolved
comparisons use conditional scores and the production standings sorter.

For compatible `pt,head` schedules with unique internal pairings, an optional
refinement groups future scores for teams tied on final points by their complete
head-to-head comparison against the played results. This integrates rare
goal-difference reversals with their own probability mass. A bucket retains
its conditional score distribution, including equal-margin cases decided by
away goals. Paths with certified fixed comparisons contribute their full mass
directly. Tied cohorts of three or more teams and ties in a two-team group
remain score-dependent; their pair buckets cannot certify the full ranking.
Score-dependent ties receive at least 128 conditional score samples per stratum.
When affordable, that minimum rises toward 1,024 to improve coverage of rare
conditional scores. The increase uses at most one quarter of the conditional
work allowance; plans with many strata retain the 128-draw minimum.
Each unresolved stratum requests 100,000 times its prior probability mass,
subject to that minimum. If the requests exceed the remaining work allowance,
the allocation above the minimum is scaled down deterministically before
sampling. The allowance is a ceiling; analytically resolved mass does not
consume conditional draws.
Every draw uses the standings sorter. Weighted permutations
preserve team and position totals without matrix balancing.

The plan allows at most 50,000 strata and 100,000 conditional draws; exceeding
the cost allowance or either cap uses the general estimator. These caps exclude scouting and any
subsequent rare-event rescue. The regression fixtures for groups 17058 and
17064 cover 729 and 81 outcome paths respectively. Group 17064 verifies all
16 team/position estimates, including the all-eight-points tie. The separate
20,000-season game-importance scout remains unchanged for requests with zones.
Requests without zones return zero importance for each in-group fixture side
without scouting. RNG streams depend on
the seed and stratum, so the odds are identical with one or four workers.

The response design is `outcome_path_stratified`. `samples` and `hits` describe
conditional score draws, excluding analytic contributions. Standard errors
combine the independent stratum variances; ESS and maximum event weight share
describe the sampled contribution. `mean_weight` is the average probability
contribution per conditional draw. Precision flags and zero-hit bounds are
conservative when unresolved strata remain, within the retained score support.
These calculations use the same finite Poisson score support as the existing
score sampler; a missed score
tail is never a proof of mathematical impossibility. Existing rare-event
search still handles any cells left undecided.

The proof checks each attainable points total. If wins follow points in the
standings, it also checks wins at that total. This can rule out intermediate
places even when the team's best and worst finishes lie on opposite sides of
them. Joint proofs use the remaining schedule to rule out additional ranks
before targeted sampling starts.

The general estimator starts with each team's own rank frequencies. A sampled
finish stays positive even when it occurs only once. For eligible final rounds
the calculator integrates supported scorelines and the competition's tiebreaks.
When the remaining games are disjoint it combines rival matches conditional on
the target team's score, sampling only the residual effect of tied comparisons.

Other teams' finishes at similar points guide the search for unobserved ranks.
The bounded importance sampler can share simulated seasons across a team's
rare positions, weighting each season by its full fixture likelihood. Borrowing
comes after team-specific estimators and requires a verified reachable finish,
zero direct hits and a donor estimate within both the direct zero-hit 95%
upper bound and any tighter bound. An oversized donor is discarded. A balanced
exchange limits changes to observed neighbors and preserves both marginals.
A verified reachable finish can retain a zero numerical estimate. No borrowing
takes place with two or fewer fixtures left.

When a team has a single nonzero estimate, the response publishes it as exactly
100% if it is reachable and within 0.05 percentage points of 100. Values above
100 must also be within four floating-point epsilons at that scale. Any positive
alternative, however small, prevents this normalization. Each alternative keeps
its own reachability evidence, so a zero estimate can still be reachable or
undecided.

Remaining candidates can enter the target-point sampler. It conditions on each feasible points
total for the target team, draws scores for the remaining fixtures, and ranks the
season with the competition's full tiebreak rules. It weights the observed rank
frequencies by the original probabilities of those points totals. Its uncertainty
and confirmation checks use the target team's observations. Cells without an
accepted estimate continue through the other recovery methods.

When goal-difference integration is supported, a final cohort pass reserves
sampling work for remaining zero cells. It checks an estimate against independent
full-score simulations before publication. Conflicting estimates can leave a
finish classified as reachable with an upper bound.

Goal-score tilting supports goal difference later in a points-first
ranking order, including after head-to-head; sampled finishes always use the
production sorter.

Matrix balancing retains the existing multiplicative normalization and its
`1e-12` row/column validity tolerance. If normalization exhausts its iteration
limit with residuals at most `1e-6`, a bounded additive repair can redistribute
mass through supported cells. The repair locks exact zeros and entries at or
below `1e-15`, retains bounded per-cell adjustments, and must pass the same
validity check. If repair declines, matrices with at most 64 teams can receive
up to 40,000 further normalization steps, still
requiring the same validity check. This extension preserves structural zeros;
normalization can scale positive entries, including tiny ones.

The paired saved-request benchmark covered 20 real snapshots and seven
synthetic controls with four workers, three seeds, and two measured repeats.
Aggregate wall time fell 3.7% and CPU time fell 7.3%, with 71 additional positive
request/seed/position estimates and no lost positives. The accuracy comparison
guard nevertheless flagged 11 disagreements against qualified baseline
estimates on the latest group-16498 snapshot, including an approximately
8,600-fold probability change. These disagreements remain unresolved; restored
coverage and valid row/column totals do not establish probability accuracy.

## Build and run

Use a recent stable Rust toolchain. The locked ICU dependencies require Rust
**1.88 or newer**, and the service was verified with Rust/Cargo **1.93.1**.
The application uses edition 2021, but some dependencies use edition 2024.
An older Cargo can fail with `feature edition2024 is required` before compiling.

With [rustup](https://rust-lang.org/tools/install), update the stable toolchain
and make its Cargo available in the current shell:

```sh
rustup update stable
source "$HOME/.cargo/env"
cargo +stable build --release --locked --manifest-path odds-rust/Cargo.toml
```

`+stable` explicitly selects the updated toolchain if a directory override or
older default selects another version. If rustup is not installed, install it
using the linked Rust instructions first. Nightly is not required.

From the repository root:

```sh
cargo build --release --locked --manifest-path odds-rust/Cargo.toml
odds-rust/target/release/golaberto-odds estimate \
  experiments/rare_positions/reference/2026-09-30-hundredfold/inputs/group-16653-71d4fea8.json \
  /tmp/rust-odds.json 808 4
```

Arguments are request path, output path, seed, and worker count (1–4).
The default seed is 808 for reproducible CLI experiments. Requests with zones
include the 20,000-season game-importance scout; requests without zones return
the same zero importance directly. Eligible final rounds use scoreline
integration first; otherwise affordable stratification plans use the path
estimator. Larger searches start with each team’s own rank frequencies across
100,000 simulated seasons. Matching final points guides targeted recovery;
bounded borrowing comes afterward for zero-hit ranks with a verified reachable
finish and a donor estimate within the direct zero-hit upper bound.
Timings go to stderr; the response goes to the output file.

```sh
odds-rust/target/release/golaberto-odds bench REQUEST.json 10
RUST_ODDS_PROFILE=1 odds-rust/target/release/golaberto-odds estimate \
  REQUEST.json /tmp/odds.json 808 4
```

`bench` repeats complete requests and reports a median.

### Flamengo's 13th-place estimate

For the saved group 16498 request below, the native service and the new
Golaberto calculator both estimate a probability of `4.096e-40` at seed
13001. The [accuracy regression](tests/expected_cohorts.rs) compares that
finish with an earlier simulation estimate of `1.311e-33` and allows a
factor of 50 in either direction. The current estimate falls below that range.
Both confirmation runs for the selected sampling strategy agree on the
smaller value. The exact probability remains unknown.

```sh
odds-rust/target/release/golaberto-odds estimate \
  odds-rust/tests/fixtures/group-16498-expected-cohorts.json /tmp/flamengo-odds.json 13001 4
jq '.rare_position_estimates["17"]["12"].probability' /tmp/flamengo-odds.json
```

### Workspace crates

The odds Rust workspace separates compilation into three layers.
`golaberto-odds-core` contains the shared model, sampling, proof, and scoring
algorithms. `golaberto-odds-proposals` contains joint-cap proposal builders and
shortlist guidance. The root `golaberto-odds` crate contains search orchestration,
the API, and the service, and reexports the established `golaberto_odds` module
paths. Proposals depend on core; the root crate depends on both. Service changes
can reuse compiled numerical and proposal code.

The existing build command and binary path are unchanged. Workspace default
members include both extracted crates and player ratings, so the existing
`cargo test --manifest-path odds-rust/Cargo.toml` command also runs their tests.

Local release measurements used cached external dependencies, one Cargo job,
and the unchanged Thin LTO, single codegen unit, and debug level 1 settings:

| Rebuild | Before split | After split |
| --- | ---: | ---: |
| All application crates | 111.2 s | 108.0 s |
| HTTP-only change | 111.0 s | 83.3 s |
| Peak compiler RSS, all application crates | 2.04 GiB | 1.13 GiB |

These are individual measurements on the development machine. The main gains
are lower compiler memory use and reuse of extracted crates when editing the
service; a rebuild of all application crates took nearly the same time.

All workspace targets checked successfully and the release workspace tests
passed. The default-release binaries produced byte-identical outputs across
all 27 saved requests at seeds 808 and 810 with four workers: 216 runs including
warmups and 216 parity checks passed. Aggregate measured wall time was unchanged
(46.69 seconds before and 46.69 seconds after).

### Troubleshooting release-build SIGKILL

If `rustc` is terminated with `SIGKILL` during a release build, the operating
system or an external process may have killed it, often because memory ran low.
The compiler may report no Rust error; check the kernel journal or `dmesg` for
an out-of-memory kill. Retry from the repository root with lower build-time
memory use:

```sh
CARGO_BUILD_JOBS=1 \
CARGO_PROFILE_RELEASE_LTO=false \
CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 \
CARGO_PROFILE_RELEASE_DEBUG=0 \
cargo +stable build --release --locked --manifest-path odds-rust/Cargo.toml
```

These environment overrides affect only this build and keep the normal release
optimization level and output path. Disabling LTO and using more codegen units
can change runtime performance; the overrides do not change estimator logic.

## Odds memory

Matrix balancing reuses a sparse workspace for matrices with at least 32 teams
and at most 25% nonzero entries. Active values use contiguous storage, copied
back before validation. It skips structural zeros while retaining the
original row and column addition order, divisions, convergence tolerance,
validation cadence, and iteration limit. Other matrices use the dense path.

If final search reconciliation cannot converge with ordinary balancing, it
tries a bounded additive correction of the original candidate matrix. A
residual flow prefers adjustments to larger probabilities, locks zero cells
and probabilities at or below `1e-15`, and limits other cells to half through
twice their candidate value. These limits are numerical guards, not confidence
bounds. The correction must satisfy the existing `1e-12` row and column
conservation checks; unsupported or infeasible corrections fail without
publishing a partial matrix. The fallback admits at most 64 teams and eight
million residual-edge visits.

If reconciliation still fails, the numerical baseline is restored while
explicit reachability witnesses and impossibility certificates for previously
undecided zero cells are retained. Older established facts take precedence.
A retained witness preserves the baseline zero-hit probability upper bound;
an impossibility certificate sets that bound to zero. The same preservation
applies to outer rank-rescue rollbacks.

Completed conditioning DP layers use compact immutable storage with their
original iteration order. One-team layers have direct point-total lookups;
larger layers use a compact index. Obsolete events are released before deeper
search allocates its replacements. Sampling budgets and estimates are unchanged.

The HTTP service uses one calculation worker with four estimator cores, four
body readers and a bounded request queue. Response I/O stays on the readers,
so slow uploads or downloads do not occupy the calculator.

For an allocation trace of a full four-worker calculation:

```sh
RUST_ODDS_PROFILE=1 cargo run --release --locked \
  --manifest-path odds-rust/Cargo.toml --example profile_memory -- REQUEST.json \
  > /tmp/odds-heap.csv 2> /tmp/odds-heap-stages.log
```

The optional diagnostic counts requested live/peak Rust heap bytes and emits a
CSV trace. It adds allocation-counter overhead; benchmark the ordinary service
binary for latency and process RSS. Measurements and reproduction are documented
in `experiments/rare_positions/2026-09-30-rust-odds-memory.md`.

## Saturated position cells

An empirical probability of one is not a certainty proof. After ordinary rare
position search, points-first requests with nonnegative scoring and no bonus
points can certify a saturated cell when the target's possible points interval
is strictly separated from every rival's interval and fixes its rank. The
estimate's design then becomes `certain_by_points`. Overlapping intervals and
point ties remain unproved; failing this proof does not by itself mean that an
otherwise precise estimate fails its relative precision goal.

For an unproved saturated first-place cell, a bounded native full-season pass
estimates its complement. For every rival, it conditions on a necessary joint
points event for that rival winning, completes all fixture scores, and uses the
production standings sorter. Only seasons whose actual winner is that rival
contribute. These winner events are disjoint even when their necessary
conditioning events overlap. The pass estimates the focal team's other ranks
from those same seasons, subtracts their total from first place, and supplies
the rivals' title estimates. It does not assign the entire complement to second
place or derive it from the existing matched-point marginals.

The pass uses masses from the native Poisson sampler's finite CDF, including its
terminal value of one, rather than normalized retained-score tables. It admits
at most 64 teams, 20,000 conditional draws per request, 500,000 native score
entries, 20,000 states per DP layer, one million stored-node reservations per
event, and 24 million reserved DP transitions overall. Means above 32,
self-fixtures and unsupported scoring are skipped. Preparation is conservatively
reserved before event construction and charged even if the attempt fails; this
is an additional bounded stage, not a claim that total production work is
unchanged.

Fixed conditional Bernoulli samples receive KL/Chernoff bounds with a union
allocation giving 99% simultaneous coverage across the new pass's cells and
components. Publishing a complete complement requires a positive lower bound
and an upper-to-lower ratio at most two. Small positive rank bins can still fail
that relative precision goal and are marked accordingly. Final reconciliation
and any later rank rescue must preserve the native confidence intervals and
existing positive cells; otherwise numeric changes roll back. Existing
production estimates outside this pass do not acquire a new confidence
guarantee. The `rust_odds_native_full_world_complement` log records admission,
refusal reason, reserved work, complementary bounds and reconciliation outcome.

## Timing logs

Request and stage logs are enabled by default and written as JSON lines to
stderr. Each record includes a Unix timestamp in milliseconds, a request ID,
and cumulative request wall time. Estimator records also include the group
and seed, making a slow run reproducible.

The stages include setup, the initial scout, pool guide, full-world MC,
point PMFs, point proofs, initial conditioning, guided and
extra search, witnesses, point tilts, neighborhood walk, peer/domain rescues,
deferred joint-cap publication, and reconciliation. `rust_odds_joint_caps`
records include the seed, setup/sampling times, acceptance and confirmation
diagnostics, and joint/confirmation/ordinary draw counts. `rust_odds_start`
reports whether joint-cap conditioning and its broader fallback are enabled. Stage records report `elapsed_ms`; enclosing `pool` and
`search` totals include their sub-stages, so do not add parent and child times.
The completion record reports positive/zero cells, certified impossible zeros,
reachable zeros without estimates, unresolved zeros, and modeled pool/search
work. Work units are not a count of ordinary MC seasons and exclude the
initial scout and constraint proof nodes.

HTTP additionally reports request reading/JSON decoding, response encoding,
writing, status, byte counts, and `http_total_ms`. This total begins when the
HTTP server dispatches the parsed request and includes body reading, calculation
queue time, and response writing. It excludes earlier TCP/header parsing time. Estimator
`total_ms` covers calculation and response construction, excluding JSON and
network I/O. All durations are wall time, not summed CPU time across workers.

```sh
odds-rust/target/release/golaberto-odds serve 127.0.0.1:6577 \
  2> /tmp/rust-odds.log
```

Use `RUST_ODDS_LOG=0` to disable these request/stage logs for benchmarks.
The CLI's compact timing summary remains available. `RUST_ODDS_PROFILE=1`
also enables logs, including when the quiet toggle is set.

For paired CPU and latency measurements, save the baseline release executable
before rebuilding and run the comparison harness from the repository root:

```sh
python3 script/benchmark_rust_odds.py \
  --baseline /tmp/odds-baseline --candidate odds-rust/target/release/golaberto-odds \
  --request experiments/rare_positions/reference/2026-10-04-two-results/inputs/group-16498-two-results.json \
  --seeds 808,1669,2293 --workers 4 --repeats 3 --out /tmp/odds-comparison
```

The harness runs requests serially, alternates executable order, excludes warmups
from timing summaries, and defaults to complete response byte equality across
executables and repeats. For algorithm changes, use `--comparison coverage` to
check response shape, preserve every baseline positive cell, reject positive
estimates contradicting baseline impossibility proofs, and report
probability changes. It also rejects large disagreements with baseline estimates
that report high precision, accounting for both reported standard errors. Coverage alone
does not establish statistical accuracy.
Each executable must still produce identical responses across repeats and worker
counts. Add `--include-one-worker` to check worker-count parity and repeat
`--request` for other snapshots. Use `--candidate-env NAME=VALUE` for a candidate
experiment flag. It clears inherited odds experiment flags and enables stage logs.
Raw exports, logs, input/executable hashes, process
CPU time and wall time are saved under the new output directory. CLI wall time
includes process startup; measure HTTP latency separately on a warm server.
Summary medians pool all requested snapshots, seeds and worker counts; use the
individual run records when comparing a specific request on four workers.
Avoid running builds, tests or other benchmarks alongside timed requests.

## HTTP service and Go replacement

### Late family fallback

The family fallback runs after the existing native searches, including complete
branch sampling. It can use at most four learned families per proposal, with a
20% native component preserving support. Training records a prefix of at most
3,000 native MAIN draws, at most 256 positive observations and 128 distinct
family keys. Recording preserves the native random stream and results. When
this prefix supplies no useful family, a separately funded replay can train
the fallback. Fresh validation and independent MAIN/CHECK streams are required
before publication; training hits alone do not become estimates.

Observer work uses audited unused work from the existing rare-tail stage.
Late fitting and sampling use the remaining original confirmation reservation,
without an additional work allowance. Admission and draw counts depend on
deterministic operation costs. A later native estimate or impossibility proof
skips the fallback before fitting, replay or sampling. Every rank uses the same
policy, and the JSON response contract is unchanged.

Startup and `rust_odds_start` logs include the effective `family_fallback`
settings. Detailed confirmation/fallback records report training, admissions,
modeled work, fitting, sample diagnostics and elapsed time. This improves
coverage of tiny events, with the same order-of-magnitude publication gates;
it does not certify their precision. The adopted build measured about 9.4%
more wall time and approximately unchanged CPU time on group 16498 in a short
paired check. Earlier frozen builds measured 8.5–9.8% more CPU and 13–16% more
wall time; these local checks do not establish the same overhead on production.
The user authorized adoption after reviewing that cost. The
[production adoption report](../experiments/rare_positions/2026-10-04-rust-family-production.md)
records the final paired validation and local timing.

`RUST_ODDS_FAMILY_FALLBACK=0` explicitly disables this work, even if the legacy
`RUST_ODDS_EXPERIMENT_FAMILY_FALLBACK=1` is present. The legacy master flag is
accepted only when the production flag is unset. Legacy prototype tuning flags
are ignored by the fixed production policy. The fallback requires
the deterministic operation work model; legacy draw or wall budgets skip it.

### Failed-confirmation and pilot allocation experiments

These controls are default-off. R65's narrow candidate was:

```bash
RUST_ODDS_EXPERIMENT_BRANCH_PILOT_PRIOR=1 \
RUST_ODDS_EXPERIMENT_BRANCH_SKIP_EMPTY_PILOT_FINAL=1 \
./target/release/golaberto-odds
```

The pilot prior gives uncertain strata a positive allocation score using their
existing bounds, while every stratum keeps its draw floor. The second flag
retains the skip for a completely empty tree pilot. Final MAIN/CHECK streams,
weighting and acceptance gates are preserved. This finds Palmeiras/16th on the
updated group-16498 fixture at seed 808, keeps original-fixture coverage, and
passes reference/holdout coverage checks. Latest local paired means show 3.9%
less wall time and 3.9% more CPU, using four workers; these small timing samples
do not establish a reliable speed improvement.

`RUST_ODDS_EXPERIMENT_FAMILY_FAILED_CONFIRMATION=1` also admits failed native
CHECK pairs whose MAIN passes publication checks. Their family training uses
MAIN observations and fresh validation/final streams. Eligibility alone does
not supply work. Optional transfer percentage (0–50), legacy grant percentage
(0–100), and advance reservation controls explicitly reallocate the existing
bank. Advance promises use at most half the free bank and are released on skip
or abort. The wider profiles can recover another cell, but measured latency
increases or coverage regressions prevent their recommendation under the current
budget. The 25% defensive uniform-allocation experiment also regresses coverage.

See [the experiment report](../experiments/rare_positions/2026-10-04-rust-confirmation-pilots.md)
for exact flags, reproducible paired commands, operation accounting, timing,
and remaining reachable zeros. Later R67–R71 experiments expose substantial
underestimates and invalid draw-budget audits, including default controls.
The narrow candidate remains experimental pending a safe draw-cost bound and
fresh validation. Production defaults remain unchanged.

The structural discovery controls
`RUST_ODDS_EXPERIMENT_TREE_DISCOVERY=interval|rank|strict` and partial-family
control `RUST_ODDS_EXPERIMENT_FAMILY_STRUCTURE=ties|skeleton|relax` are also
default-off. Their measured variants lose previously positive estimates.
`RUST_ODDS_EXPERIMENT_TIGHT_GUIDE_BOUND=1` affects only the bounded experimental
retuner: it predicts the logical forward/reverse guide charge and charges
the precheck to the same grant. It enables construction but does not resolve
the coverage or draw-budget failures. It does not enable discovery by itself.
See the [merged experiment decisions](../experiments/rare_positions/2026-10-05-rust-experiment-merge.md)
and [R71 report](../experiments/rare_positions/2026-10-05-rust-tight-guide-bound.md)
before reproducing these controls. No experimental policy is adopted by this
results integration.

### Lean target-overflow tree fallback

The final tree fallback is enabled by default in the coverage profile. It
admits remaining non-impossible zeros with 1–256 target paths by modeled work,
with a secondary 128-cell safety cap. It processes 65–256-path candidates before
1–64-path candidates.
It retains the complete outcome partition, failed-refinement parents and actual
score tiebreakers. It starts with five pilot draws per leaf, refines three message
proposals, and sizes independent MAIN/CHECK batches to the residual confirmation
bank, with a nominal maximum of 6,000 draws and a minimum of two per leaf.
Successful earlier estimates and the existing publication gates are preserved.

The default uses no reclaimed early draw credit and does not increase the
original confirmation capacity. Startup and request logs expose the effective
`target_overflow_tree` settings; the stage summary reports setup, draw work,
acceptance, budget settlement and timing.

Tree construction requires a residual grant covering conservative bootstrap,
complete-root enumeration, and node/guide quotas. Smaller grants skip construction
before doing setup. Rank hints require a conservative quote from the remaining
grant before each invocation. An unaffordable hint freezes its leaf while retaining
that outcome region in the complete cover. Unused setup and hint allowances return
to the bank. Final sampled pairs use conservative branch-specific draw costs for
all modeled team counts; pilot averages only inform allocation priorities.

`RUST_ODDS_TARGET_OVERFLOW_TREE=0` opts out and takes precedence over the legacy
`RUST_ODDS_EXPERIMENT_TARGET_OVERFLOW_TREE` toggle. Existing experimental tuning
knobs remain available for diagnostics; remove them to use the measured defaults.
The rejected early-rank experiment remains disabled by default.

In group 16498/seed 808, this recovered Palmeiras/14th at `7.54e-25` probability
with an independent check of `6.15e-25`, using 46.3% less modeled work than the
earlier complete tree. Six snapshots and four holdout seeds preserved existing
positive estimates; only the default seed gained this cell. Median tree-stage
wall time decreased from 98 to 72 ms in the original experiment. Full-request
measurements remain noisy: the original comparison added 7.1% mean wall/0.4%
CPU; the adoption comparison under local memory pressure added 12.7%/3.1%.
The user authorized default enablement. No extra bank capacity is assumed.
See the [allocation and adoption report](../experiments/rare_positions/2026-10-04-rust-tree-allocation.md).

### Joint rival conditioning

Joint conditioning and its broader fallback are **enabled by default** in the
normal binary. Build and restart the Rust service; no enabling flag is needed.
`RUST_ODDS_JOINT_CAP_CONDITIONING=0` disables both, while
`RUST_ODDS_JOINT_CAP_BROAD=0` retains only the previous exact extreme fast path.

For zeros already selected for an extra batch, the exact fast path first checks
whether extreme target results and a particular ahead set are necessary. When
that gate is not proved, the broader sampler covers **all attainable target
points/wins totals allowed by safe rank bounds**. It favors promising totals
and joint rival caps/floors through a defensive proposal mixture: 10% target-only
conditioning and 90% tilted joint conditioning. Rival caps/floors guide sampling;
they are not treated as requirements of the requested rank.

Shared fixtures are modeled once. Internal outcomes are enumerated within a
20,000-state setup limit, and external streams use exact backward DP masses.
Weights use the density of the **whole mixture**, including its overlap and
soft target tilt, followed by corrected residual-fixture proposal weights. A
small base-distribution component in the residual proposal preserves outcome
support even when a guide rounds to zero.
Scores and actual phase tiebreakers are checked with the production sorter.
The same model handles every rank and both directions without team constants.

Broader attempts replace work in an existing 50,000-draw batch: 1,500 main
plus an independent 1,500-draw confirmation. The two streams forecast how
many ordinary hits the replaced 50,000-draw batch might produce. If the larger
forecast is at least 0.01, retain 43,000 ordinary draws for witness reuse;
otherwise retain 35,000 (46,000 or 38,000 total). This forecast guides allocation
and is logged as `ordinary_hit_forecast`; it is not a probability bound. The exact fast path retains its previous 5,000
main plus 2,000 confirmation draws, with 10,000 ordinary draws when accepted
and 43,000 when rejected. Unsupported models retain 50,000 ordinary draws.
The four ordinary candidates and four workers are retained. Accepted estimates
are published after existing search and witness reuse, before reconciliation.

The model supports ordinary 3/1/0 scoring with points first, and packs wins only
when wins immediately follow points. Unsupported, oversized or numerically
empty models skip this proposal without changing reachability. The logged
`target_mass` is a necessary target-event probability; `joint_normalizer` is
an expectation of the proposal's terminal weight and **is not an upper bound**.
Witnesses alone do not supply probability estimates. Finite samples and the
confirmation diagnostics do not certify tiny-event accuracy.

### Propagated constraints and work transfer

Propagated joint conditioning is enabled by default. It can consider a zero
below the previous `1e-11` allocation cutoff when its complete target outcome
union fits a bounded model. Propagation supplies necessary rival points/wins
bounds and allowed fixture outcomes; forced fixtures are compacted out of the
sampling loop. Ties remain allowed until the production sorter checks scores.
Target cases and shared rival fixtures have exact probability normalizers;
soft case tilts and residual proposals use corrected importance weights.

The setup retains every supported target case or skips the model: at most 64
target patterns, 16 feasible propagated cases, six jointly conditioned rivals,
and 60,000 internal enumeration nodes including retries. Forward/reverse guides
have a four-million-value allocation limit. Every feasible case must force
at least four non-target fixtures. Unsupported or exhausted models retain the
existing search path and cannot establish impossibility.

One extra propagated candidate can be funded from the existing four candidates.
Broad attempts with an ordinary-hit forecast below 0.01 retain 25,000 ordinary
draws instead of 35,000, saving 10,000 per such candidate. Once at least 8,000
draws are saved, allocate 5,000 main and 3,000 independent confirmation draws to
the propagated candidate. Preserve the other candidates' joint attempts and
43,000 ordinary draws for promising candidates. This reduces total draws; setup
and sample costs are measured separately. Long batches run first within each
phase, using at most four workers.

Acceptance gates are unchanged. If confirmation fails, keep any verified
reachability witness and tighten the upper bound to the necessary conditioning
event mass, while retaining a zero estimate. Do not apply binomial zero-hit
bounds to importance samples. This mass is an upper bound, not an estimate.

`RUST_ODDS_JOINT_PROPAGATION=0` or `RUST_ODDS_JOINT_ALLOCATION=legacy` restores
the previous allocation. `rust_odds_start` reports both settings; planning,
allocation and sampler logs include actual setup time, forced fixtures, case
counts, saved draws and independent-check diagnostics. The
[propagated conditioning report](../experiments/rare_positions/2026-10-01-rust-propagated-joint.md)
records the paired results and rejected allocation variants.

The [broad conditioning report](../experiments/rare_positions/2026-09-30-rust-broad-joint.md)
records paired coverage, regressions fixed during tuning, request/stage timings,
CPU usage, correctness tests and reproduction commands. The
[earlier exact-cap report](../experiments/rare_positions/2026-09-30-rust-joint-caps.md)
records the previous Chapecoense/3rd integration.

```sh
RARE_POSITION_RANDOM_SEED=808 \
  odds-rust/target/release/golaberto-odds serve 127.0.0.1:6577
curl -H 'Content-Type: application/json' --data-binary @REQUEST.json \
  http://127.0.0.1:6577/odds
```

`POST /odds` preserves `team_odds`, `game_importance`, and
`rare_position_estimates`. `team_odds[*].Pos` contains percentages; estimate
probabilities contain fractions and rank keys remain zero-based. Rails null
score/bias fields are accepted. `GET /health` is available. HTTP requests run
serially with up to four estimator workers. HTTP defaults to fixed seed `808`,
matching the CLI. `RARE_POSITION_RANDOM_SEED` overrides it; unset, empty, or
invalid values use `808`. The effective seed is logged. Deterministic work budgets are enabled by default, so measured wall time
does not control search admission. The default profile is verified reproducible for the same input, seed, settings,
and binary, including one versus four workers; this does not eliminate sampling
error.

Running the executable without arguments also starts the service at
`127.0.0.1:6577`. The Rails odds, SPI, evaluation, historical-rating and
player-rating call sites all use this unified service on port 6577.
For a deployment trial, use an explicit unused port before restarting the
service on its application address.

| Endpoint | Request | Response and side effects |
|---|---|---|
| `POST /odds` | Existing group JSON | Existing odds, importance and rare-position metadata |
| `POST /spi` | `games`, `ratings` | Team ID map with `Id`, `Offense`, `Defense`, `Team`; inactive teams are `null` |
| `POST /eval` | `games`, `ratings`, `phases_to_eval` | `rps`, `team_rps`; no database writes |
| `POST /historic_ratings` | `games`, `ratings` | Upserts `historical_ratings`, then returns `ratings`, `offense`, `defense` as empty objects and `dates` as an empty array, matching Go |
| `POST /player_ratings` | No body required | Reads the same four-year category-1 data as stats; atomically updates existing player and appearance ratings, then returns `{"status":"ok"}` |
| `GET /health` | None | `{"status":"ok"}` without a database connection |

Rating requests accept the Rails lowercase field names, Go field names, and
null rating numbers. Games must be chronological and every participating team
must appear in `ratings`. Empty SPI requests return null ratings; evaluation
with no selected games returns HTTP 400. Invalid input returns JSON HTTP 400;
database failures return HTTP 500 and are logged without exposing connection
configuration to the caller. Unknown paths return 404; non-POST methods on
application endpoints return 405.

Content-Length and chunked request bodies are supported, including rating
histories larger than the old adapter's 16 MiB limit. The new body limit is
128 MiB. Four HTTP workers and a bounded queue accept requests; calculation
requests run one at a time with up to four estimator CPU workers. Health checks
are served independently. A full queue returns 503. HTTP totals include queue
time; CLI calculation timing does not.

`/historic_ratings` and `/player_ratings` require MySQL. Set `DATABASE_URL` to a `mysql://` or
Rails-compatible `mysql2://` URL pointing to the same database as Rails.
If unset, the legacy development default
is `mysql://root@127.0.0.1:3306/GolAberto_development`. Production must set this
explicitly. Database credentials belong in the process environment, not the
repository. Historical updates use parameterized batches and a transaction;
the table must use a transactional engine such as InnoDB. Numeric persistence
retains Go's six fractional digits. Player updates retain the existing stats
`f32` formulas, weights, interval boundaries and normalization. The `players`
and `player_games` tables must also use InnoDB for their joint transaction.

`TeamController#historic_ratings` recognizes the service-persisted empty series
and redirects without attempting a second, empty SQL insert. It still accepts
nonempty series from older implementations and checks HTTP failures before
decoding the response.

For read-only comparisons and offline computation:

```sh
odds-rust/target/release/golaberto-odds spi RATINGS_REQUEST.json /tmp/spi.json
odds-rust/target/release/golaberto-odds eval RATINGS_REQUEST.json /tmp/eval.json
odds-rust/target/release/golaberto-odds historic RATINGS_REQUEST.json /tmp/history.json
```

The `historic` CLI exports computed rows and does **not** write MySQL.
The implementation preserves the legacy fitting formulas, convergence policy,
evaluation advantage convention, day-of-month refit policy, four-year history
window and historical sampling schedule.

## Configuration and scope

The Rust executable enables matched-point pooling and rare-position search
by default. Their existing disable toggles are honored, including
`RARE_POSITION_CONDITIONED_ZERO=0`,
`RARE_POSITION_CONDITIONED_ZERO_LOOKAHEAD=0`,
`RARE_POSITION_CONDITIONED_POINT_TILT=0`,
`RARE_POSITION_PROPAGATED_DOMAINS=0`, and the peer/neighborhood/proof toggles.
`RARE_POSITION_WIN_AWARE_RANK` and
`RARE_POSITION_REDUCED_SIMULATION` retain their current meanings.

Historical CEM/diversified-only pipelines and optional million-draw deep
experiments are outside this port. Worker and iteration controls come from
the Rust interface, rather than Go's benchmark-only environment variables.
The four-core benchmark uses the same ten fixed pool batches as parallel Go.
Rust also retains these batch streams with one worker. Non-points standings or
unsupported point PMFs use plain Monte Carlo for the general estimator.

### Reachability defaults and experiments

The native Rust experiments and paired results are documented in
[`2026-09-30-rust-reachability.md`](../experiments/rare_positions/2026-09-30-rust-reachability.md).
The measured deferred configuration and verified goal completion are enabled by
default. No extra flags are required. Sampling acceptance gates are unchanged.

| Configuration flag | Values / effect |
|---|---|
| `RUST_ODDS_REACHABILITY_TRACE=1` | Actual proof nodes, candidate counts, sorter calls and stage cost on stderr |
| `RUST_ODDS_WITNESS_MODE` (default `deferred`) | `deferred`: screen maximum-points patterns, replace rejected queries with minimum-points construction, and publish new witnesses after probability sampling; `adaptive`: publish those witnesses immediately; `skip`: only skip screened maximum patterns; `reuse`: reuse all constructive ranks; `dual`: choose direction by rank cardinality; `joint`: bounded shared-fixture solver |
| `RUST_ODDS_NEIGHBOR_ORDER` | `breadth`: all single changes before pairs; `spread`: also distribute pairs across fixture indices |
| `RUST_ODDS_AGGREGATE_CUTS` (default `early`) | `early`: shared-fixture subset capacity cuts in early proofs; `1`: also use them in construction |
| `RUST_ODDS_DISCRETE_CUTS` (default enabled; `0` disables) | In early floor proofs for standard 3/1/0 scoring without bonus points, check every team coalition for incompatible integer win/draw requirements using one graph cut |
| `RUST_ODDS_RANK_PROOF` (default enabled; `0` disables) | After a conflicting but unresolved point-cohort proof, use the remaining shared 500-node cell / 10,000-node direction quota for packed points/wins fixture branching, explained backjumping, and conflicting-cohort reuse |
| `RUST_ODDS_PACKED_WITNESS` (default enabled; `0` disables) | After sampling and matrix reconciliation, search remaining undecided zeros for verified season witnesses or completed rank refutations; limited to 1,000 fixture-search nodes per cell and 6,000 per request |
| `RUST_ODDS_PACKED_WITNESS_REUSE` (default enabled; `0` disables) | After the packed search, reuse up to 64 distinct verified W/D/L seasons to complete unresolved ranks; at most 8 goal-completion calls per cell and 128 per request |
| `RUST_ODDS_PROOF_RECYCLE_CREDIT` (default `legacy`) | For strengthened early proofs, check recycling eligibility using the original relaxation, within the remaining cell/direction node budget |
| `RUST_ODDS_GOAL_COMPLETION` (default enabled; `0` disables) | With `deferred` mode, complete failed canonical seasons using independent outside-cohort winning margins and equal-goal additions; verify with the production sorter and publish compact certificates after sampling |
| `RUST_ODDS_REACHABILITY_ALLOCATION` | `replace_neighborhood`, `replace_walk`, `split_walk`, `adaptive_tail`: experimental replacements described in the report |
| `RUST_ODDS_JOINT_ROOT_SWEEP=1` | Visit each unresolved joint query's root before spending the remaining joint node budget |

Alternative witness modes, neighborhood ordering and work reallocations remain
experimental; the report distinguishes useful cuts from rejected reallocations. A
verified witness changes reachability metadata, never assigns a probability.
The packed witness fallback tries up to one feasible outcome assignment per
extreme-target direction within the shared cell limit. It supports standard
3/1/0 scoring without bonus points, points first with optional wins second,
followed by goal difference or goals scored. Later ranking keys may include
`gd,gf,g_away,w,gp,name`, with `bias` allowed only as the final key. Future
Poisson means must be finite and strictly positive. Every published certificate
reconstructs a legal season and passes the production sorter. With positive
Poisson means, every finite nonnegative integer score has positive mathematical
probability, including scores beyond the native sampler's finite CDF support.
Reachability uses this full Poisson model; probability estimation retains its
existing finite sampling support. The same search also preserves completed
refutations of the necessary points/wins relaxation and publishes those cells as
`impossible_by_joint_rank`, with a zero `zero_hit_upper_95` bound. A search stopped
by a node, depth, or traversal-work limit remains undecided, as does a failed score
completion. Only unresolved zero cells can change. Probability estimates, other
uncertainty fields, and sampling work are preserved; nodes, certificates, and
published refutations appear in `search.packed_witness`.
Packed witness capture has no limit on the number of completed rival cohorts.
It charges one traversal-work unit per recursive cohort entry and per cached-core
comparison. A learned conflict prunes an entire subtree once the partially
selected rival set contains that conflict. The cell allowance is
`100_000 * (team_count + 1)` units, shared across both directions; the request
allowance is six times that amount. Fixture-search limits remain 1,000 nodes per
cell and 6,000 per request, with depth at most 512. Logs expose used work, denied
searches, visited branches, pruned subtrees, and both work allowances. A proof
completed exactly at its work allowance is valid; a denied charge leaves the
search unknown. Earlier exhaustive proof stages retain their full-count
preflight. The legacy cohort-limited capture API retains its original quota and
traversal behavior.
The [November 5 cohort-quota fix](../experiments/rare_positions/2026-11-05-group-17046-cohort-fix.md)
resolves the four previously undecided cells in the new Europa League fixture
without raising node, depth or cohort limits or changing probability estimates.
The reuse pass keeps the W/D/L assignments from verified packed certificates.
It screens requested ranks against each season's immutable points tier, including
wins only when wins is the second ranking key. Eligible seasons are ordered by
their verified finish's distance from the requested rank, with deterministic
round-robin attempts across unresolved cells. Each completion must reconstruct
legal scores and pass the production sorter before any reachability label changes.
Failed or capped completion remains undecided. Reuse never publishes a refutation
or changes probability estimates, uncertainty fields, or fixture-search quotas.
Its seed, screening, attempt, certificate, label, and cap counters are logged
separately from fixture-search nodes in `search.packed_witness`.
The November 4 group 17045 regression compares reuse disabled and enabled:
at seed 808, direct packed construction now leaves 1,286 reachable and ten
impossible cells, including the 23 cells that previously needed reuse.
Probability estimates and all other numerical metadata stay identical between
those two paths.
For the October 10 group 16498 snapshot, it proves Palmeiras (team 16) can finish
13th in 38 nodes, while leaving its unresolved probability estimate at zero.
Reachability tracing also splits neighborhood and constructive stage timing;
normal logs retain the combined `search.witnesses` stage. The comparison harness
supports `--no-trace` for production timing and `--http` to separate complete
HTTP request latency from server startup.

The default measured combination is `RUST_ODDS_WITNESS_MODE=deferred`,
`RUST_ODDS_AGGREGATE_CUTS=early`, and
`RUST_ODDS_PROOF_RECYCLE_CREDIT=legacy`. The earlier stages retain their original
node, candidate, sampling and worker ceilings. Minimum construction uses attainable
final bounds in the negated point model. Additional complete seasons are reused
after sampling so they cannot alter proposal priorities. Immediate publication
and joint replacement lost estimates in experiments; see the report for paired
coverage gains, latency increases in the dense control, and remaining undecideds.

The default discrete win/draw proof and paired request measurements are documented in
[`2026-09-30-rust-discrete-cut.md`](../experiments/rare_positions/2026-09-30-rust-discrete-cut.md).
It adds a necessary coalition point-floor inequality to the existing early
joint proof stage and retains its 500-node cell / 10,000-node direction limits.
Passing this relaxation does not establish reachability. The new cut proves
Palmeiras/17th impossible in the frozen group 16498 request, independently of
score margins and later tiebreakers. Legacy recycling eligibility is retained,
so stronger proofs do not add probability draws. Full-request latency variation
and the small measured proof-stage overhead are reported explicitly. The user
authorized enabling it after reviewing the CPU and stage costs. No additional
flag is required; set `RUST_ODDS_DISCRETE_CUTS=0` to disable it.

The default generic explained rank proof is documented in
[`2026-09-30-rust-proof-search.md`](../experiments/rare_positions/2026-09-30-rust-proof-search.md).
It resolves Flamengo/14th in frozen group 16498 within the existing proof
ceilings. It supports both rank-bound directions and uses wins only immediately
after points in the phase ordering. No score caps or numerical outcome-mass
filters are used. Relaxation feasibility and budget exhaustion remain undecided.
No additional flag is required; set `RUST_ODDS_RANK_PROOF=0` to disable it.
Probabilities and sampler acceptance gates are unchanged. Full-request latency
and CPU increases observed in the paired controls are reported explicitly.

The goal-difference / goals-scored completion experiment is documented in
[`2026-09-30-rust-goal-completion.md`](../experiments/rare_positions/2026-09-30-rust-goal-completion.md).
It keeps the existing fixture-search ceilings, tries at most two completions per
cell and sixteen algebraic layouts per completion, and never turns a failed
score completion into an impossibility proof. Stored certificates contain outcome
assignments, fixture adjustments and verified ranks; full score arrays are only
temporary verification data. The comparison harness accepts
`--baseline-variant deferred` to compare against the previous best Rust algorithm.
The final full-request comparison measured +0.24% wall time and +1.25% CPU time;
strict latency non-increase is not established. The user authorized enabling this
measured tradeoff. Set `RUST_ODDS_GOAL_COMPLETION=0` to disable score completion.
To restore the original pre-research pipeline, also set
`RUST_ODDS_WITNESS_MODE=legacy`, `RUST_ODDS_AGGREGATE_CUTS=0` and
`RUST_ODDS_PROOF_RECYCLE_CREDIT=0`.
The proposal's adjacent CDF lookup also shares its row lookup while preserving
the original weight arithmetic and fixed-seed probability values.

Go's random-comparison tiebreaker requires its original sorter: Rust includes
a translated PDQsort rather than passing that comparator to Rust's standard
sort. The Go RNG, sorter, and associated constants retain their BSD attribution
in `third_party/GO_LICENSE`. Floating-point library and map accumulation order
can still change rare proposal trajectories; identical seeds do not guarantee
identical full matrices across languages.

## Verification and comparison

```sh
cargo test --release --locked --manifest-path odds-rust/Cargo.toml
cargo check --locked --manifest-path odds-rust/Cargo.toml
cargo fmt --manifest-path odds-rust/Cargo.toml -- --check

# Explicit DB check: all writes use a connection-local temporary table.
MYSQL_TEST_URL=mysql://root@127.0.0.1:3306/GolAberto_development \
  cargo test --release --locked --manifest-path odds-rust/Cargo.toml \
  --test database -- --ignored
```

Rust tests consume saved Go scout and rating outputs without building Go.
The five synthetic 20-team scenarios in
`tests/fixtures/rare_position_benchmarks` also run fixed-seed sampling and ranking
regressions against their frozen 5M-season Go references. The tests check
fixture hashes, matrix conservation, and agreement between the 100,000-season
production estimates and reference cells with at least 25 hits.

```sh
cargo test --release --locked --manifest-path odds-rust/Cargo.toml \
  --test rare_position_benchmarks
```

The frozen simulations measure agreement where they observed enough hits.
Rare-event recovery and impossibility proofs have separate regression tests.

The uploaded National Friendlies request is retained byte-for-byte in
`tests/fixtures/group-16687-2026-10-12.json`. `tests/request_performance.rs`
checks its hash and dimensions in the normal test suite. Its release-only
benchmark is ignored by default and can be run manually. It runs the production
CLI with seed 808 and four workers, validates the complete response and the
100,000-sample estimates, warms up once, and prints seven calculation times
and their median. There is no performance threshold or baseline comparison.

```sh
cargo test --release --locked --manifest-path odds-rust/Cargo.toml \
  --test request_performance -- --ignored --nocapture --test-threads=1
```

Use consistent hardware and avoid concurrent builds or other heavy workloads
when comparing measurements. `ODDS_PERFORMANCE_BINARY` optionally selects a
different binary, including historical binaries. Each child process has a
90-second timeout. The reported times cover calculation, excluding JSON
encoding and network transfer; response validation uses a separate warm-up
estimate. Inherited estimator experiment flags are cleared for the child
processes.

To reproduce a historical cross-language comparison, first build the Go test
binary from an earlier checkout containing the retired service, then pass that
frozen binary to the retained comparison tool:

```sh
python3 experiments/rare_positions/compare_rust.py \
  --go /tmp/golaberto-go-baseline.test \
  --rust odds-rust/target/release/golaberto-odds \
  --reference experiments/rare_positions/reference/2026-09-30-hundredfold/reference.json \
  --output /tmp/rust-paired --seeds 801,804,808,817,911
```

The comparison runs Go and Rust sequentially, alternates their order, clears
inherited rare-estimator flags, and scores both against the same partial golden
set. Raw matrices and logs remain in the requested output directory.

The `oracle` CLI mode exports intermediate RNG, MC, point-PMF, pool, and
conditional-kernel results. The historical `TestRustEstimatorOracle` Go test
produced the saved comparison data. See the experiment
report under `experiments/rare_positions/2026-09-30-rust.md` for measured results
and the limits of the quality comparison.

The retained Go differential and paired service comparison tools require a
frozen historical Go test binary. See
`experiments/rare_positions/2026-09-30-rust-service.md` for historical results
and commands. The oracle's historical writes use a temporary table; neither
comparison modifies application rating data.

The service branch was merged with the enabled reachability improvements;
[merge verification](../experiments/rare_positions/2026-09-30-rust-service-merge.md)
records response equivalence, memory reductions and measured latency increases
against that current Rust baseline.

## Unified player ratings

The player-rating formula library lives in `odds-rust/player-ratings`, inside
the service tree. The unified binary uses its existing native MySQL driver
and does not need Diesel or a system MySQL client library. Its `DATABASE_URL`
must point to the same database as Rails and permit player/appearance updates.

```sh
DATABASE_URL='mysql://USER:PASSWORD@127.0.0.1:3306/DATABASE' \
  odds-rust/target/release/golaberto-odds serve 127.0.0.1:6577
curl -X POST http://127.0.0.1:6577/player_ratings
```

Calling the endpoint updates player data; it is not a preview. Calculation and
persistence finish before `{"status":"ok"}` is returned. A failed input or write
returns HTTP 500, and the Rails caller raises on failed HTTP responses.
The player and appearance updates are batched into one transaction. Names,
appearance identities and other columns remain intact; deleted records are not
recreated. One timestamp controls the complete job's time-decay weights.

The existing calculation queue serializes player updates with odds and team
ratings. This preserves four estimator cores without running a competing player
calculation. Odds requests queue behind a player job; `/health` remains separate.
Player stage logs report `players.load`, `players.calculate`, `players.persist`.
The Rails caller retains its 300-second read timeout.

Player refreshes read independent inputs concurrently using at most four DB
connections, decode native dates, and read each player position once. Every
request still recalculates the complete ratings with one fresh UTC timestamp;
all player totals are written so their date weights stay current. Appearance
updates are omitted only when the newly computed offensive and defensive float
bits both match the stored values. Edited match, player, or team-history data
therefore changes the next calculation and is persisted.

Writes use a connection-local MEMORY staging table holding at most 5,000 rows,
then primary-key joins, replacing the large CASE expressions. The service DB
account needs `CREATE TEMPORARY TABLES`; no persistent schema migration is needed.
Both target tables still commit together. Staging cleanup uses DELETE and DROP
TEMPORARY TABLE, which preserve the target transaction; TRUNCATE would commit
it ([MySQL transaction rules](https://dev.mysql.com/doc/refman/8.4/en/implicit-commit.html)).

The [player performance measurements](../experiments/player_ratings/2026-10-02-performance.json)
show **92.8% lower median HTTP latency for a routine refresh**: 33.25 seconds to
2.39 seconds, recalculating 41,111 players and 821,930 appearances. Three timed
requests per implementation alternated order after warmups on the same
disposable copy of application data, with normal InnoDB destination tables.
The application database was only read. A separate fixed-clock replay where
almost all stored appearances needed changes improved by 78.4%; the 90% result
is for routine refreshes, not every possible full rewrite. All 823,217 raw
appearance outputs and 41,124 player outputs matched the frozen baseline bits.

Reproduce the isolated HTTP comparison with an original service binary and the
new release build (requires local mysql CLI access as root):

```sh
python3 script/performance/benchmark_player_ratings.py \
  --baseline /tmp/golaberto-player-before \
  --candidate odds-rust/target/release/golaberto-odds \
  --iterations 3 --output /tmp/player-http.json
```

The benchmark creates a uniquely named disposable schema, copies eligible
source data, warms the ratings, alternates HTTP requests, and drops its schema.
Use `--source-database NAME` to choose the read-only source. The fixed-clock
stage replay below writes only connection-local temporary destinations and
checks every stored float. `stored` copies the source's current ratings;
`empty` forces every appearance to update; `unchanged` models already-rated
history. Keep derived data exports and detailed logs outside the repository.

```sh
cargo run --release --locked --manifest-path odds-rust/Cargo.toml \
  --example player_ratings_benchmark -- /tmp/player-stages.json \
  1790812800 3 stored
```

For a read-only check on application data:

```sh
DATABASE_URL='mysql://USER:PASSWORD@127.0.0.1:3306/DATABASE' \
  cargo run --release --locked --manifest-path odds-rust/Cargo.toml \
  --example player_ratings_dry_run -- /tmp/player-ratings.json
```

This example writes an output file with IDs and raw float bits; it performs no
DB updates. An optional fixed timestamp and input-export filename allow offline
formula comparisons. Keep database-derived exports outside the repository.

Tests of the formula library run separately:

```sh
cargo test --release --locked --manifest-path odds-rust/player-ratings/Cargo.toml
MYSQL_TEST_URL=mysql://root@127.0.0.1:3306/GolAberto_development \
  cargo test --release --locked --manifest-path odds-rust/Cargo.toml \
  --test player_ratings -- --ignored
```

The optional DB test shadows every queried table with connection-local temporary
tables. [Player integration verification](../experiments/rare_positions/2026-09-30-unified-player-ratings.md)
documents the real-data comparison and disposable-schema HTTP check.

### Experimental conditional fixture probes

`RUST_ODDS_DOMAIN_PROBES` (default `0`) enables a bounded number of hypothetical
outcome checks per propagated-domain sampler call. `RUST_ODDS_DOMAIN_PROBE_NODES`
(default `16`) limits exemption-search nodes per proof direction; use `0` for
local propagation only. `RUST_ODDS_DOMAIN_PROBE_REALLOCATE=1` changes domain-rescue
pilot/final/check draws from 1,000/15,000/5,000 to 750/14,000/5,000.

These options remain experimental and disabled by default. Six-seed comparisons
found no additional estimates attributable to the probes. See the
[paired experiment report](../experiments/rare_positions/2026-09-30-rust-domain-probes.md)
for measurements, correctness assumptions, and the draw-only ablation.

The [larger-budget follow-up](../experiments/rare_positions/2026-09-30-rust-domain-probes-larger.md)
also tested 24, 96, and 384 hypotheses per call. More outcomes were pruned, but
no additional estimates were found; these budgets are not recommended defaults.

### Experimental coalition branching and directed goal paths

`RUST_ODDS_COALITION_BRANCHING=1` restricts early proof exemption branching to
members of a violated discrete coalition. `RUST_ODDS_GOAL_PATHS=1` allows
symbolic GD completion along decisive winner-to-loser paths, with full sorter
verification. Both default to disabled. They added no reference coverage in
90 paired comparisons; the combined persistent benchmark increased current
16653 latency by 3.18%. See the [experiment report](../experiments/rare_positions/2026-09-30-rust-path-coalitions.md).

The `residual_components` example audits small residual point-cap components
offline; it does not change production reachability labels.


### Default rare-position coverage

The default profile below funds targeted recovery for cells still zero after
proofs and earlier estimation, with at most four workers. Pool matches can
also guide target-point sampling for finishes without an accepted estimate.

```sh
./odds-rust/target/release/golaberto-odds serve
```

Use the server arguments documented above for your port/database. An unset
`RUST_ODDS_RARE_TAIL` selects `coverage`; explicitly setting it to `0` keeps the
previous pipeline. Explicit `coverage` remains supported. The profile combines full
support sampled target paths, four-rival exact joint blocks, Poisson-binomial
rank guidance, conditional goal tilts, adaptive witness proposals and omission
of strictly irrelevant fixtures. Frozen suffix probability guides are shared
across cells only when fixture order, gains and probabilities match exactly.
Final main/check batches are fresh and fixed;
proposals are frozen after training. Remaining zeros are not assigned witnesses
or probability bounds as estimates.

Before the main training cap and the expected-cohort candidate cap, zero-cell
candidates are interleaved across teams. Each team receives one turn before
another receives a second, retaining its existing position priority. Team order
depends deterministically on team IDs, request seed, and stage. Work limits and
publication gates stay unchanged; weak positive refinements retain their
existing priority after zero candidates.

It targets order-of-magnitude coverage: final estimates may have relative
standard error up to 60%, with a separate check up to 75% and agreement within
a factor of 5. `meets_precision_goal` still reports the existing stricter criterion.
Set `RUST_ODDS_RARE_TAIL_QUALITY=current` to retain the previous final acceptance
checks; coverage will be lower. Explicit experimental flags override profile
defaults. Case enumeration, learned fixture bias, inside-draw propagation and
point-tilt reallocation remain disabled in this profile.

The tail allocation experiment remains opt-in after production regression
reports. Default coverage uses the previous complete-union cap of 256,
existing witness/alternate retries, and ordinary final-batch allocation.

To explicitly enable the original allocation experiment, first disable the
sequential extension with `RUST_ODDS_RARE_TAIL_EXTENSION=0`, then set
`RUST_ODDS_RARE_TAIL_UNION_PATTERNS=64`, `RUST_ODDS_RARE_TAIL_RETRY=roots`, and
`RUST_ODDS_RARE_TAIL_BATCH_ALLOCATION=reserve`. It learns target-path allocation
from pilot second moments and enlarges weak-pilot main/check batches from spare
capacity. Its published estimates retain the existing quality and confirmation
gates, but altered candidate selection can displace earlier successful cells.
Restore defaults individually with `256`, `0`, and `0`, respectively.

The [tail allocation experiment](../experiments/rare_positions/2026-10-01-rust-tail-retry.md)
records the initial gains/losses. The
[regression follow-up](../experiments/rare_positions/2026-10-01-rust-tail-regressions.md)
records the decision to restore the previous default configuration.

The portfolio uses deterministic operation and setup limits by default (see the
budget table below). Elapsed time is diagnostic only. Set
`RUST_ODDS_DETERMINISTIC_WORK=0` to restore the legacy controller: 45% of elapsed
native calculation time, a 65% training cutoff, and measured pilot costs. Neither
controller is a hard latency guarantee. See the [campaign report](../experiments/rare_positions/2026-10-01-rust-rare50.md)
and [progress ledger](../FUTURE_EXPERIMENTS.md) for paired latency, CPU, memory,
regressions, seeds and independent-reference comparisons.

### Retries after ordinary estimates

The default coverage profile uses `RUST_ODDS_RARE_TAIL_EXTENSION=after`:
ordinary coverage pilots, funding and final batches run first. Only remaining
zeros can receive a fresh fixed main batch and independent confirmation, reusing
an already trained proposal. Accepted ordinary estimates and their metadata are
preserved before matrix reconciliation. The retry retains the same quality gates
and four workers, and receives only the unused part of the existing allowance.
It can increase actual request latency; unused allowance is not free wall time.

`overlap` is a separate experiment using smaller batches on idle workers within
the predicted ordinary final span. With legacy wall budgets it skips retries whose ordinary result is
still in flight. Deterministic budgets always insert a barrier before retry
admission, including with `overlap`, to avoid dependence on worker scheduling. Sequential `after` is enabled by default; `overlap` remains
experimental. Both select the restored ordinary settings (`256` patterns, existing witness/alternate retries, ordinary
allocation), even if the three R26 experimental settings above are also set.
Other explicit profile settings still apply. Use the normal coverage profile.

```sh
odds-rust/target/release/golaberto-odds serve
```

Set `RUST_ODDS_RARE_TAIL_EXTENSION=0` to disable retries while retaining ordinary
coverage. Unsetting the flag uses the default sequential retry. No extra flags
are required after rebuilding and restarting the server.

The preserved-result guarantee is within a request: the ordinary allocator still
uses elapsed time, so separate runs can fund different ordinary cells even with
a fixed seed. The [retry allocation report](../experiments/rare_positions/2026-10-01-rust-tail-preservation.md)
records paired coverage, remaining losses and latency increases. New log events
`rust_odds_rare_tail_extension` and `rust_odds_rare_tail_extension_summary` record
source, batch sizes, evidence, acceptance and time; start/summary logs identify
the selected mode and effective ordinary settings.

### Additional confirmation for positive-hit pilots

The default coverage profile uses `RUST_ODDS_RARE_TAIL_CONFIRM_MORE=1.5` for
fresh confirmation of already-built proposals, including weak positive-hit
pilots. No additional flag is required after rebuilding and restarting.
Use `0.25` for a smaller allowance or `0` to disable this stage.
With deterministic budgets the value scales `200000 × reference_draw_cost ×
value / 1.5` work units across main/check pairs. The reference cost depends on
remaining fixtures and team count; actual proposal draw costs come from pilots.
With legacy wall budgets it is
a fraction of measured pre-tail time. Neither specifies a request latency
increase.
Only remaining zeros are eligible. Batch sizes derive from pilot hits/ESS and
are fixed before fresh main/check sampling; training observations never enter
the estimate. Existing quality gates and the four-worker limit are retained.
Zero-hit pilots are excluded. Each independent batch has 2,000–30,000 samples.

The larger setting gained 34 nonzero cell-runs across 23 paired saved requests,
with no losses, at 27% more CPU and 32% more aggregate wall time. The affected
groups averaged approximately 0.33–0.39 seconds extra. Local timings do not
establish a production deadline. See the
[confirmation experiment](../experiments/rare_positions/2026-10-01-rust-more-pilot-confirmation.md)
for per-group costs, seeds, and limitations. Logs
`rust_odds_rare_tail_confirm_more` and `rust_odds_rare_tail_confirm_more_summary`
record evidence, acceptance, work and additional time.

### Expected-points rival cohorts

The coverage profile enables expected-points cohorts when deterministic
operation budgets are active. After the existing estimators finish, a separate
pass considers remaining zero cells under work admission and a 128-cell safety
limit. A separate analytic pass can also refine weak positive estimates. Set `RUST_ODDS_EXPECTED_COHORTS=0` to disable this stage, or `1` to
enable it explicitly in another supported tail profile.

For each cached target outcome path, the proposal fixes both endpoints of the
target's games and computes rivals' expected final points from the remaining
fixtures. The strongest rivals form the initial cohort above the target;
nearby boundary swaps provide alternatives. Shared games remain joint random
variables. Inclusive bounds preserve points ties for the full ranking rules,
and the native component retains support outside the proposed cohorts.
Overlapping cohorts contribute their full mixture density to each weight.

Independent pilots compare four- and six-rival conditioning by ESS per modeled
operation, with at most 1,024 draws per arm. Native pilots must finish all 1,024
requested draws to compete for selection; a truncated prefix can give a
misleading ESS. Analytic pilots retain their separately planned bounded prefix.
The additional forecast allowance
is `200000 × reference_draw_cost × 0.45`. Setup, cloning, failed attempts,
and pilots must fit a conservative construction allowance before execution.
Unused work becomes available to subsequent candidates. Each proposal then
needs enough work for a conservative 1,000-draw main/check pair before final
admission. A candidate's training ceiling is two thirds of the current residual
bank, raised when its conservative minimum requires more. Sampled final pairs receive
a ceiling of two fifths of stage capacity, raised for their conservative
minimum, and bounded by residual work. A pilot forecast with 25% margin chooses
the fixed requested length within that execution cap; a conservative check
before every draw enforces the cap. Main and check have
independent fixed streams and equal requested lengths. A partial stream is
discarded, and actual work settles before the next candidate. Analytic streams
retain complete-call conservative preparation and query allowances. One later
candidate's setup/pilot allowance is protected while the current pair runs;
no equal per-cell work quota determines admission.

Published estimates require fresh main/check samples and the existing quality
gates. Analytic zero recovery is additionally rejected when its two-standard-error
upper bounds both fall below a qualified completed native stream’s lower bound.
Native evidence requires at least 30 hits and ESS 3, with finite positive
probability and finite nonnegative standard error. These approximate intervals
serve as a consistency check, not an impossibility certificate. Finite budgets
and failed precision checks can still leave reachable zeros. Logs prefixed
`rust_odds_expected_cohorts_` record admission, pilot evidence, selected widths,
final confirmation, and total work.

The [12-fixture ablation](../experiments/rare_positions/2026-10-07-isolated-recovery-changes/README.md)
measured 9.5% more CPU for cohorts alone and 1.1% for smaller-tree eligibility
alone. Together they recovered 24 additional fixture/seed/team/position
estimates with 9.6% more CPU and no lost positive estimates. These measurements
establish coverage and cost, rather than exact accuracy in the extreme tail.

### Joint rival discovery

The default coverage profile also enables bounded joint rival discovery. When
the expected-points cohort pilots admit no proposal, the stage searches rival
memberships jointly under the remaining training allowance. The late analytic
goal-difference refinement pass also admits discovery when every existing proposal
has weak pilot evidence. The native pass finishes first, preserving its successful
estimates. A healthy pilot has a finite positive probability, ESS of at least 25,
relative standard error at most 0.25, and maximum event weight
share at most 0.1. These thresholds control training admission; publication still
requires the existing independent main/check gates. Existing proposals remain
eligible and compete with discovered proposals by pilot ESS per modeled operation.
`rust_odds_feasible_cohort_trigger` records the trigger and existing pilot evidence.

Point-bound propagation rejects incompatible memberships before building sampling tables.
Selected rivals may tie the target on points; complete ranking rules, including
goal difference and goals scored, determine the sampled final position. Shared
games remain joint variables, overlapping families receive the full mixture
density correction, and the native proposal preserves support outside the
discovered families.

Discovery examines at most 32 cached target roots, 256 membership nodes per
root, and four successful memberships per root. Construction and failed
attempts are charged within the existing stage budget. Fresh independent
main/check streams use the existing publication gates. Exhausting a discovery
budget does not prove a position impossible. Set
`RUST_ODDS_FEASIBLE_COHORTS=0` to disable discovery, or `1` to enable it explicitly
within an enabled expected-cohort stage in another supported profile.

With exact-cap recovery disabled, seeds 800–809 on the October 18 group-16498
snapshot retained all positive estimates and impossibility classifications
within the existing cohort budget.
Chapecoense ninth-place estimates reported meeting the precision goal in two
seeds versus one previously; four seeds, including 808, still returned reachable zeros.
Eight other reference fixtures at seed 808 retained identical responses.

The snapshot-specific [restricted-rank diagnostic](examples/restricted_rank_analysis.rs)
fixes Chapecoense's eight wins, removes 13 irrelevant fixtures, integrates 33
single-rival fixtures, and exactly sums the remaining 24 shared fixtures under
the stored WDL law. Its strict points/wins event guarantees ninth place with
probability approximately `5.167576459e-24`; allowing points/wins ties gives a
necessary-event upper bound of `6.258414029e-21`. Both counts finish below the
20-million-node quota. Score tiebreaks remain unresolved between these bounds.
The lower bound exceeds the previous sampled estimates, showing that their
empirical precision flags did not detect the missing mass in this case.

The diagnostic's optional `--gd-samples N --seed S` mode samples WDL worlds
directly from that exact necessary event. For each points/wins-tied cohort, it
samples each shared match score once, then convolves the independent private
GD contributions. Strict and weak GD comparisons bracket the unresolved GF
boundary. The strict points/wins event is added as an exact constant. The
reported GD bounds are Monte Carlo estimates, accompanied by simultaneous
99% empirical Bernstein confidence bounds; an independent full-score sample
uses the production standings sorter as a check. This mode is an offline,
snapshot-specific diagnostic and does not change production estimation.

Production's coverage profile also enables a separate exact-cap recovery stage
for compatible points/wins phases. It proves that the target must win every
remaining match, exhaustively prunes the possible exceptional rivals, and
proceeds only when one complete cap case remains. Shared-fixture enumeration
and unary suffix distributions give its exact conditioning mass. Full score
sampling then uses the production standings sorter, including GF and later
tiebreaks. Where a strict points/wins subset guarantees the requested rank,
its exact probability is used as a constant contribution to reduce variance.

The stage has a separate allowance of 100,000 reference draws in the existing
operation model. It attempts at most eight constructors and publishes at most
one cell per request, using two independent fixed batches of 32,768–65,536
draws each. Constructor limits are four million shared DFS nodes, 600,000
leaves, 32 shared edges, 16 capped teams, and 32 MiB of plan memory. Incomplete
proofs or counts decline the proposal. Publication and matrix reconciliation
preserve positive cells and certified probability bounds. An existing positive
estimate below the exact strict lower bound can be corrected even when its
empirical precision flag was healthy. Set `RUST_ODDS_EXACT_CAP_RECOVERY=0` to
disable the stage; explicit `1` enables it in other modeled-work profiles.

On the October 18 snapshot at seed 808, production recovered Chapecoense ninth
at `7.93696e-24` with 6.48% relative SE, independently checked at `8.03245e-24`.
Both batches used 65,536 draws. The stage used 431,773,188 of 563,300,000
operation units and an 18.3 MB plan; its first four-worker run took 224 ms
locally. Seeds 800–809 all recovered the cell and met the precision goal,
with estimates from `7.45948e-24` to `9.17840e-24`. The explicit opt-out
reproduced the frozen pre-stage response byte for byte. Eight other reference
requests also retained byte-for-byte identical responses. The locked release
suite across all targets passed with 519 tests passing and five ignored.

To reproduce the offline GD analysis:

```bash
cargo run --release --locked --manifest-path odds-rust/Cargo.toml \
  --example restricted_rank_analysis -- \
  odds-rust/tests/fixtures/group-16498-2026-10-18.json \
  --gd-samples 1000000 --seed 808
```

This fixed run took 19.4 seconds locally and estimated strict/weak GD masses
of `6.8905e-24` and `8.1658e-24`, including the exact strict points/wins subset.
The simultaneous 99% interval was `[6.6715e-24, 8.4404e-24]`. The independent
full-score reference had 1,327 ninth-place hits in one million conditioned
worlds, estimating `8.3049e-24` with a 99% Wilson interval of
`[7.7384e-24, 8.9128e-24]`. These estimates are consistent; the remaining
strict/weak GD gap requires GF and subsequent tiebreaks.

On the latest95 fixture, five seeds with three timing repetitions each
recovered Palmeiras 16th in four of five seeds versus zero for committed
production. Mean complete-calculation CPU rose from 4.029s to 4.303s (+6.8%);
elapsed time rose from 1.913s to 2.035s (+6.4%). Accepted estimates ranged from
1.27e-42 to 1.78e-42. The remaining seed failed the existing precision gates.
Eleven secondary fixtures had no positive-cell gains or losses. A separate
GD/GF-ranked shortlist reduced recovery to one of five seeds and was discarded.
These measurements describe this fixture and host, rather than guaranteed
coverage or exact tail probabilities. After cleanup, all 32 default-on and
explicit-off calculations matched the corresponding frozen discovery and
baseline exports, including metadata. Full locked release tests and the normal
production release build passed.

### Shared blocker conditioning in the coverage profile

The default coverage profile enables the strongest tested
multi-cell sampler automatically: cardinality guidance, two blockers constrained
against each recipient's actual final points/wins, concurrent independent
main/check batches, and a separate operation allowance scaled by 50% of the
ordinary tail reference allowance (default: 22,500 reference draws, including
setup and pilots; these are work units, not a fixed actual draw count).
Four-worker usage and acceptance gates are unchanged. The legacy wall controller
uses a relative tail allowance of 45% after native CPU optimization: faster
earlier stages otherwise shrink search funding.
This reallocates part of their measured savings; total request CPU and latency
must be compared with the previous 35% profile. No extra shared-sampler flags
are needed.

Set `RUST_ODDS_SHARED_CONSTRAINTS=0` to disable shared sampling while retaining
the individual coverage portfolio. Explicit settings override profile defaults:
`RUST_ODDS_SHARED_CONSTRAINTS=blocker|mixture|guided`,
`RUST_ODDS_SHARED_CONSTRAINTS_BLOCKERS`,
`RUST_ODDS_SHARED_CONSTRAINTS_RELATIVE`,
`RUST_ODDS_SHARED_CONSTRAINTS_CONFIRMATION`, and
`RUST_ODDS_SHARED_CONSTRAINTS_FRACTION`. The native pipeline still applies when
`RUST_ODDS_RARE_TAIL=0` is set.

Across 39 paired requests the selected configuration gained seven cell-runs and
lost one; eight warm comparisons had no net coverage gain. Warm median latency
was 830.18 → 825.83ms; the largest cold-pair increase was 6.70%. This is a measured
coverage tradeoff, not a guarantee that every previous estimate survives
allocation changes. Flags, weighting, timing, regressions and reproduction
commands are in
[the shared-constraint report](../experiments/rare_positions/2026-10-01-rust-shared-constraints.md).

### Portable CPU optimizations

Native release builds retain the same simulation counts, random streams and
probability gates. Fixture bounds are loaded once, constant CDF tails retain
their original floating-point residues, and deterministic rank terms skip
redundant arithmetic. Score lookup and leading integer standings comparisons
preserve the original samples and sorting rules. Prepared rank guidance rows,
bounded rank DP, small dense point-state accumulation and borrowed root keys
remove repeated work. The paired local measurements show 20.22% less CPU in cold
requests and 22.01% less in warm servers, with no coverage losses in those cohorts.
Poisson mean rounding/table sharing was tested and remains experimental.

The paired CPU experiment uses four workers and process user+system time.
Portable local gains are expected to apply to the Xeon; exact percentages may
vary. Production access is not required for this work. See the
[CPU report](../experiments/rare_positions/2026-10-01-rust-cpu.md) for source
patches, all seven snapshots, coverage regressions and reproducible local
commands. Optional profile-guided builds must generate their profiles on the
intended architecture; a normal `cargo build --release --locked` needs no PGO
tools or runtime optimization flags.

The `/odds` response always includes `rare_position_estimates[team_id][zero_based_rank].reachability` as `impossible`, `reachable`, or `undecided`. A reachable cell can still have zero probability when no acceptable estimate was found. Detailed proof labels remain internal and in diagnostic logs.

### Complete-branch refinement

The default coverage profile includes a generic complete-branch stage after
existing coverage estimates are frozen. It can fill remaining zero cells with
few attainable target paths and few complete exception cases. All branches
retain positive sampling allocation; cheap original-model bounds order the
work, independent pilots choose guidance/allocation, and fresh main/check
batches use the existing rough-estimate acceptance gates. There is no omitted
probability or team/position hardcoding. The stage uses the same four workers.

Set `RUST_ODDS_RARE_TAIL_BRANCHES=0` to disable this stage explicitly. Other
profiles can enable it with `RUST_ODDS_RARE_TAIL_BRANCHES=1`.
Its default operation quota uses 90,000 reference draws: a 600,000-draw reference multiplied by
`RUST_ODDS_RARE_TAIL_BRANCH_BUDGET_FRACTION` (default 0.15, range 0–0.5). Zero
disables its work. Both pilots and full final pairs are reserved before sampling.
With legacy wall budgets, this parameter remains a fraction of preceding
calculation wall time and admitted fixed batches finish even if the forecast
overruns the allowance.
Construction remains bounded by64 target paths,256 attempted exception cases,
100k joint setup nodes and the existing four-million guide-value cap. At most
eight cells are attempted, with remaining zero cells first. Incomplete
enumeration skips the proposal and does not prove impossibility.

The late stage also revisits poorly supported positive conditional estimates
under the default modeled work budget. Eligibility includes a missed precision
goal, ESS below 25, relative standard error above 0.25, or a largest-weight
share above 0.1. It considers at most two distinct teams, ordered by estimated
probability. Set `RUST_ODDS_RARE_TAIL_POSITIVE_BRANCHES=0` to disable this
refinement independently.

A positive replacement needs independent main/check batches that improve both
ESS and relative standard error without increasing the largest-weight share.
Every complete branch receives final draws in both batches. A branch needs
the existing coarse quality checks in each batch and agreement within a factor
of five, or its model upper bound counts toward an unsupported-mass total.
That total must be at most 1% of the smaller main/check estimate. The bounds
use ordinary floating-point arithmetic and conservative model headroom; they
are not interval-certified probability proofs. Failed checks preserve the old
estimate, even when the new aggregate estimate appears precise.

Positive refinement uses 100 draws per pilot guide and charges a conservative
construction allowance before attempting setup, including failed construction.
Pilot quality sets each branch's minimum final allocation, forecasting 100 hits,
ESS 50, relative standard error 0.1, and largest-weight share 0.1. Half of surplus
draws are spread uniformly across branches and half follow variance. These
forecasts do not establish final quality; the independent checks still decide
publication. Positive work has a separate
30,000-reference-draw allowance at the default branch fraction, including setup,
pilots and paired finals; the original zero-cell allowance remains 90,000.
Both scale with the branch fraction, and all candidates share the eight-cell
attempt cap. Its training choices are frozen before final sampling; rejected
final batches do not receive top-ups.

On the October 19 group-16498 snapshot at seed 810, Cruzeiro finishing 17th
changed from `6.84514e-27` to `6.13283e-23`, with ESS increasing from 19.3 to
682.4 and all 25 branches supported in both final batches. This agrees with
the scale found by larger independent sampling runs.

Validation covered all 27 saved requests (20 real snapshots and seven synthetic
cases), seeds 808 and 810, and four workers. All 216 runs passed coverage and
determinism comparisons; three positive cells were refined, with no lost
positives or changed reachability classifications. Disabling positive recovery
reproduced all 54 baseline exports exactly. Using the ordinary release profile,
measured aggregate wall time increased from 46.742 to 48.781 seconds (+4.4%) and
CPU time from 93.617 to 99.216 seconds (+6.0%); warmups were excluded. The largest
individual wall-time increase was 0.450 seconds. The full workspace suite passed
529 tests with five ignored, and the production release build passed.

`RUST_ODDS_RARE_TAIL_BRANCH_BOUND_FLOOR=1` experimentally reduces negligible
zero-cell branches to two final draws and reallocates the freed draws while retaining
full support. It is not required for the measured main configuration. Logs
`rust_odds_rare_tail_branches`, `_skip` and `_summary` record stage timings,
evidence, setup failures, budget and preservation of earlier estimates.
See [the production-path experiment](../experiments/rare_positions/2026-10-01-rust-production-branches.md)
for paired full-request coverage, latency, CPU and limitations.

### Deterministic work budgets

Enabled by default. `RUST_ODDS_DETERMINISTIC_WORK=0` restores elapsed-time
admission for comparison. The fixed seed default is independent of this flag.
`RUST_ODDS_WORK_MODEL=draws` is an experimental draw-count diagnostic; use the
archived prototype binary to reproduce its measured trial.

The production coverage allocator records:

```
recorded work = setup units + 8 × fixture operations
               + guidance units + ranking allowance
reference_draw_cost = 64 × remaining fixtures + 32 × teams + 1
pilot cost per draw = ceil((8 × fixture operations + guidance units
                           + ranking allowance) / pilot draws)
setup units = 16 × enumerated nodes + 2 × guide values
```

Fixture counters follow active guided, joint, and omitted fixture sampling.
Guidance counts domain checks, optimized cardinality DP support, and additional
mixture-density replays, including early exits. Ranking has an allowance for
conditional score sampling, campaign updates, sorting, and the actual phase's
number of sort keys. These are portable scheduling proxies, not measured CPU
cycles. No duration enters admission in the default mode.

| Stage | Default reference allocation | Scaling |
| --- | ---: | --- |
| Shared setup, pilots and finals | 22,500 | `100000 × tail_fraction × shared_fraction` |
| Individual training prefix, at most 32 teams | 28 cells | Established Union/adaptive path: `floor(64 × tail_fraction)`, maximum 128 |
| Native training, 33–64 teams | Work admission; 128-cell safety cap | At most two thirds of individual work capacity; setup and pilot refunds are reused |
| Individual setup, pilots, finals and retries | 90,000 | `200000 × tail_fraction` |
| Additional confirmations, reusing trained proposals | 200,000 | `200000 × confirm_more / 1.5` |
| Complete branches, including setup and pilots | 90,000 | `600000 × branch_fraction` |
| Positive complete-branch refinement, including setup and pilots | 30,000 | `200000 × branch_fraction` |

Reference allocations multiply by `reference_draw_cost` to obtain work units.
Fractions retain defaults 0.45, 0.5, 1.5, and 0.15. Individual setup and pilots
are charged once; confirmation reuses them without charging setup again.
Constructor cell/node/guide limits additionally bound setup attempts, including
unsuccessful construction. The model estimates proposal costs; it does not
establish an exact instruction count or hard wall deadline.

Ordinary main/check pairs reserve the sum of the conservative work bounds for
their two independent sampler calls. Ordinary finals finish before unused work
is refunded and retries are admitted, irrespective of worker count. Additional
confirmation uses repeated deterministic rounds: reserve affordable complete
pairs, then use spare units for pending mains; after the barrier, return unused
main/check grants and consider the remaining candidates again. An unaffordable
candidate does not stop the scan. A main without an independent check never
publishes. Each confirmation job keeps its pilot-selected proposal, length,
and RNG streams. Failed-job observations may train the separately budgeted
family fallback, whose estimates require fresh main/check samples.
The total modeled quota stays fixed. Pilot averages still inform priorities;
proposal-specific upper bounds determine execution reservations.

Confirmation priority uses forecast ESS per work unit, smoothed by pilot hit
reliability `hits / (hits + 30)`. The 30-hit acceptance requirement itself is
unchanged. Running expensive admitted jobs first reduces scheduling tails;
results are returned in stable admission order.

Complete branches retain the original 30,000-draw allocation and streams first.
On failure, spare modeled work may fund a fresh, independent retry of up to
90,000 draws for a cheap proposal. Every supported branch retains a positive
allocation. Positive estimates are preserved unless the separate positive
refinement passes its improvement and branch-coverage checks. The residual-loop
experiment was discarded from active code; its results and source patch are
retained in the experiment archives.

Summary logs include `budget_mode`, `work_limit`, `reserved_work`, setup/pilot
work, and proposal draw costs. Historical `work` retains its nominal season
work meaning. Timing logs remain diagnostic. See the
[paired experiment](../experiments/rare_positions/2026-10-01-rust-deterministic-work.md)
for coverage, latency, reproducibility checks, and practical limits.

### Certified totals and complete parent fallback

The coverage profile now certifies target-total limits before constructing the
complete branch proposal. This runs after ordinary portfolio results are frozen
and before additional confirmations. Earlier pilots retain their original
proposals. Both joint target tables consult the same per-request certificate.
Only a fully refuted points/applicable-wins relaxation removes a total; feasibility
or quota exhaustion supplies no restriction. There is no team or rank whitelist.

The certification screen runs only when the existing terminal admits more than
64 target paths. Its upper/lower queries share at most 16,000 fixture nodes per
cell, and at most eight unresolved cells enter the branch stage. Points/wins are
packed only when wins is the second phase sort key. Actual goals and remaining
sort keys are still checked by the production sorter during probability sampling.

All primary strata must finish before optional secondary refinement. Refinement
has 2,000 extra nodes per parent and 10,000 per cell. Any failed or unfinished
split discards the optional children and retains the entire complete primary
proposal. Incomplete primary enumeration still skips the cell. Every supported
stratum keeps a positive final allocation and its original prior factors.

Newly certified proposals use independent pilots and 25,000-draw main/check
allocations. Their reserved setup/pilot/final work is deducted from the existing
additional confirmation quota; handled cells are not sampled again at the late
branch stage. Earlier positive estimates and acceptance gates remain unchanged.
Certificates charge setup once. Transferred work is also capped by the configured
confirmation allowance, including reduced diagnostic overrides. Full-request
timing is still diagnostic.

Defaults require no extra flags. Diagnostic overrides:

| Flag | Effect |
| --- | --- |
| `RUST_ODDS_CERTIFIED_TARGET_LIMITS=0` | Disable the new total certification |
| `RUST_ODDS_COMPLETE_PARENT_FALLBACK=0` | Abort when secondary refinement fails |
| `RUST_ODDS_CERTIFIED_BRANCH_TRANSFER=0` | Restore late branch placement; this can cost more time |
| `RUST_ODDS_CERTIFIED_BRANCH_DRAWS` | Newly certified batch allocation, 10,000–30,000; default 25,000 |

Logs expose certified packed limits, proof nodes, charged work, primary fallback,
secondary setup nodes and confirmation work transferred to branches. See
[the paired experiment](../experiments/rare_positions/2026-10-02-rust-certified-target-limits.md)
for coverage, timing by seed, assumptions and remaining zeros. Local timings do
not establish identical speed on the production Xeon.

### Complete-tree fallback and constraint messages

The coverage profile enables `RUST_ODDS_RARE_TAIL_TREE=1` by default. After
ordinary results are frozen, a certified cell whose complete exception-mask
enumeration exhausts its budget can use a bounded partition tree instead.
It keeps every supported target path and retains the entire parent whenever a
split cannot finish. No team or rank is singled out.

Production settings are 64 leaves, 100,000 joint construction nodes and
4,000,000 cumulative guide values, including failed refinements. Each leaf gets
25 pilot draws. The variance-leading positive pilot leaf receives three passes
of fixture/team interval messages, mixed with 10% original outcome probabilities.
The joint normalizer is rebuilt under the proposal, and every sampled joint or
guided fixture receives the original/proposal probability correction. Messages
guide sampling; they do not prove reachability or impossibility.

Fresh independent main/check allocations use up to 3,000 draws each, with a
positive floor for every leaf. Pilots are excluded from reported estimates and
the existing acceptance gates still apply. Setup, pilots and final draws debit
the existing confirmation allowance. Unused native checks are refunded and
confirmations fund a stable priority prefix. An accepted additional cell can
return at most 16,000,000 operation units to confirmations, further capped by
the tree's reservation and a conservative proportion of initial-MC zero cells.
A request with no accepted additional cell earns zero credit. Admission remains
deterministic.

Across seven reference snapshots and ten seeds, the experiment gained one
distinct cell (Flamengo/13th, 10/10 runs), with no lost estimates or changed
proof classifications. Repeated warm group16498 requests measured **CPU +2.48%** and
**median HTTP latency +4.58%** on the local machine, using four workers. The
user approved this tradeoff; it exceeds the 1.18% recovered rare-cell gain.
Production adoption checks reproduce all 70 prototype exports byte-for-byte.
Two subsequent warm checks against prior production observed higher costs:
**CPU +5.17–6.81%**, **median HTTP +6.66–8.05%**. A direct prototype comparison
measured CPU −3.39% and median HTTP +0.97%. These are local observations with
timing variability, not a guarantee for the production Xeon.

No additional flags are needed. Set `RUST_ODDS_RARE_TAIL_TREE=0` to disable the
fallback, refunds, priority-prefix allocation and conditional credit together.
The exact memoized setup calculation remains enabled. Rebuild and restart the
Rust server to use the changed defaults.

`rust_odds_start` reports the tree switch and settings. Branch logs include tree
construction, message work, independent batch diagnostics and accepted results;
`rust_odds_rare_tail_tree_credit` records bounded additional work credit.
See [the experiment and adoption results](../experiments/rare_positions/2026-10-02-rust-flamengo-messages.md).
