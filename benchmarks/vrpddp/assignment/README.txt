Service assignment and exchange experiments
===========================================

These opt-in research programs copy the VRPDDP modules to a temporary directory.
The installed solver, Cargo feature set, Python strategies and submission wrapper
are unchanged. The controller instrumentation expects the checked source layout
and fails if its splice points move. Use Python 3 and Rust 1.97 or compatible.

From the repository root, run

    python3 benchmarks/vrpddp/assignment/build.py /tmp/assignment-test --test
    /tmp/assignment-test --test-threads=1
    python3 benchmarks/vrpddp/assignment/build.py /tmp/assignment
    echo '1 10 3 4 0 1 1 0 1 2 1 2 1 2 1 2' | /tmp/assignment terminal decode 0 0 530 0 0 1

The driver reads whitespace-delimited integers from a trusted benchmark generator.
Supply n, capacity, n deliveries, n pickups, the (n+1) squared physical distance
matrix in row-major order, then two verified covers, reference and safety. Each
cover starts with a route count, then the length and expanded service IDs of each
route, without depot markers. Deliveries use 1..n and pickups n+1..2n. A zero
quantity still requires its own visit. Carry the depot diagonal in the matrix.

Arguments in order

    MODE ARM MILLISECONDS ITERATIONS SEED CHECKPOINT SUB_MS PROPOSALS

Zero milliseconds means fixed work. OUTPUT is a single JSON object on stdout.
Controller events on stderr include complete checkpoint snapshots. Conduct
independent validation on the raw service sequences before any conversion that
might normalize illegal adjacencies. Measurement covers the native operation,
with input conversion and diagnostic reporting outside the internal clock.
Use process wall time when accounting for full operational cost.

* start compares randomstart, tour, split, regret, paired, spatial and distance.
  PROPOSALS limits the number of starts scored (1..4). Random construction
  includes its first native feasibility and improvement pass. The other arms
  use one separate-mode descent each. The last three build assignment beams,
  trying larger allowed counts first. A failed construction returns the safety
  cover and sets fallback. Measure that failure in the comparison.
* terminal compares decode, descent, random, single, cycle, region10, region20,
  region35 and regionk. PROPOSALS caps attempts, including failed proposals.
  Add -uphill or -restart to the search arms to experiment with acceptance.
  The exact dynamic program optimizes a fixed pair of lists only. It does not
  certify the best order of a whole route. The cache stores verified witnesses.
* resume runs one separate worker with the original seed and ITERATIONS cap.
  CHECKPOINT is a completed iteration index (zero disables intervention).
  noop observes the incumbent, reset loads it into the current state and
  perturb runs a native restricted pass with the initial penalty. A search
  arm tries changed assignments for SUB_MS or the proposal limit. This rescue
  probe may load a costlier state into current while retaining the verified
  best. The internal -import suffix is reserved for this callback. Never
  publish its proposed current state as an incumbent. To try a constructor
  at initialization or at a checkpoint, prefix its name with init_ or inject_.

The initial safety cover remains separate from the controller trajectory. A
search cutoff is cooperative. Neither the experiment shell nor cache accounting
serves as a process-level memory or wall time guarantee. A full timed solver
requires an external process supervisor and independent validation.

Fragment-guided reassignment
----------------------------

Status: kept for reproduction only. Neither this reassignment (P6) nor the
complete exchanges below (P7) changes the released solver. P7 missed its
quality gate on 18 December 2026 (0.003% mean saving at two seconds against
a required 0.10%), so the incumbent controller C0 stays the default.

Run the same standalone executable with

    /tmp/assignment reassign r 500 0 530 0 0 0 < input.txt

The input above must include two additional complete covers after the
reference and safety covers. These are earlier and later incumbent snapshots
in the same depot-free format. The four arms share the same set of overlapping
route windows, distance matrix, suffix swaps, template and beam limits.

    f  free insertion of singleton services
    r  insertion of ordered blocks ranked by support across the two snapshots
    g  use geometry within the same block length slots
    u  shuffle candidates within those length slots using the given seed

The last argument limits distinct ordered candidates submitted to the scorer.
Zero permits all proposals up to the internal safeguards. Zero milliseconds
selects fixed work. Prefer explicit finite allowances for large instances.
A separate standalone selector searches compatible route sets using service
bit masks. Only verified, strictly cheaper complete covers replace the input.
The default solver, its options and the existing controller are untouched.

Each detail.columns item has a zero-based window, service IDs, exact cost and
a Boolean indicating insertion of a recurring block. The parallel witnesses
array records one such block for each marked candidate. Reported selection
indices refer first to the original routes in order, then to detail.columns.
Only a completed selector proves the optimum on this retained pool. There is
no optimality guarantee for the generation process. The reported native time
excludes reading the four input covers and writing diagnostic JSON. Use
process wall time to measure the cost of repeating the experiment.

The two main phases use cumulative cutoffs at 65% and 95% of the available
time, leaving the balance for checking. A bounded beam or deadline can leave
windows partially explored. stats contains the window index, number of scored
proposals and visit time in microseconds. The mining time overlaps visits.
The fixed-work path caps the selector at 100,000 nodes. The generator uses
a 12 MiB estimated seen-set limit, 16 windows and 128 retained routes per
window. Track actual process memory separately when testing larger inputs.

Before truncation, deduplicate windows across all anchors, including anchors
with distinct scores. Check streams in the result to distinguish suffix and
template proposals, ordinary singleton proposals, ordered block proposals,
and singleton replacements when a block stream is exhausted. The counts are
distinct ordered routes first submitted for assessment and sum to proposals.
A repeated order earns no additional credit. A block witness records the
exact directed IDs inserted on that first submission. R, G and U use the
same sequence-length slots. They vary which pieces fill the slots.

Complete exchange benchmark
---------------------------

Build with python3 benchmarks/vrpddp/assignment/build.py /tmp/assignment
or add --test to create the native test executable. The exchange and oracle
modes use the same instance, reference and safety cover as terminal mode.
For a two-second editable-receiver run, use

    /tmp/assignment exchange j 2000 0 530 0 0 0 < input.txt

j revisits the recipient while protecting the incoming ordered block. f
freezes the entire recipient (unlike reassign mode, where f means free
singleton insertion). l allows only singleton transfers and at most
one ejection in each edit, including the first displacement. The common
start stream uses canonical, globally distinct windows. Each proposal
carries its pending IDs, route orders and remaining edits. Complete covers
are evaluated immediately. The per-recipient beam limit applies to open
states. Retain at most one improving package per window. The selector
packs only disjoint windows from one immutable input and validates the
entire result again before publishing. Empty replacement routes are
removed at assembly.

The positional arguments after the arm are milliseconds, route evaluation
limit, seed placeholder, state limit, reserved, and completed-start limit.
Zero means unlimited for the four resource limits. Evaluation and state
counters cover repair and polishing, with setup reported separately. Work
limits and ordered start hashes support paired deterministic replay. A
time-limited start can contribute a completed package even if the start's
remaining branches are interrupted. Hash lists include only finished starts.
The fingerprint is for this build and toolchain, never a routing decision.

The oracle mode consumes three additional increasing route indices and
a length-prefixed vector of editable IDs after the covers. It preserves
the remaining backbones and returns the best bounded solution found.
Exact comparison requires an independent reference solver. Use frozen
mode with the work field set to a recorded package hash for a fixed
receiver replay. Mode p7control runs the pre-existing descent, single or
cycle search, with one percent reserved for validation and finalization.
Time and working memory should be monitored separately by the caller.
The exchange driver emits a Linux process high-water mark on stderr if
available. Neither these benchmark modes nor their diagnostics change
the production Python package.

Cold construction experiments
-----------------------------

Status: kept for reproduction only (P8). No arm changes the released solver.
The interleave-and-match start M missed its quality gate on 18 December 2026:
-0.063% mean saving against C0 at ten seconds, where at least +0.10% was
required, so C0 stays the default initialization.

The initial mode accepts a single checked safety cover after the matrix. There
is no reference solution input. Use expanded IDs without depot endpoints.

    echo '2 9 2 2 1 1 0 5 4 5 0 2 4 2 0 2 2 1 3 2 2 4' | /tmp/assignment initial m 0 500 530 250000 8000000 1

Arguments after initial are arm, milliseconds, iterations, seed, oriented-pair
cap, DP state cap and graph-trace flag. Zero iterations gives a constructor
measurement. Zero milliseconds selects fixed work. With a positive clock,
supply a large iteration limit for an uninterrupted time trial. Zero pair or
state caps really mean zero work of that type. A merge constructor that
stops at its deadline or a cap still offers its last committed cover, which
is the one-route-per-customer fallback if no round completed. A start counts
as missed only when nothing importable, timely and cheaper than the safety
cover is offered. Time spent decoding input and
serializing the result can be measured in the caller. Use one solver per CPU.

Arms c, v, r and t use ordinary initialization, the paired and split savings
policy, regret and tour respectively. Arm m prices feasible shuffles of path
pairs, then selects disjoint positive merges. Arm e restricts the price to
concatenation and arm g uses greedy disjoint selection. Up to 14 vertices in
a connected component can be matched exactly. Larger components use bounded
improvements to greedy. Each fully checked round commits as one transaction.
An explicit proposal that cannot improve the common safety cover leaves the
ordinary initialization and its RNG stream in place. Use the import flag and
fallback counters when comparing results.

The JSON object includes the checked final cover, the original proposal,
construction counters and optional graph witnesses. ILS checkpoints separate
the internal state from the exported feasible incumbent. Internal routes can
contain empty vehicle slots and same-site pickup/delivery pairs in the native
representation. The exported incumbent is always in external service order.
Check external witnesses without repair. The elapsed timer includes the
continuation and final validation. Linux VmHWM is a process-level upper bound.

For isolated graph tests use the matching mode with the other seven arguments
present. Standard input contains n, a 0/1 improvement flag, the edge count,
then one record per edge with two zero-based endpoints, positive weight,
route length and route IDs. The token synthetic generates the seeded graph
fixtures. These are trusted offline test interfaces. Endpoints must satisfy
a < b, and each pair of endpoints should appear at most once.

    echo synthetic | /tmp/assignment matching m 0 0 0 0 0 0
    echo '3 1 2 0 1 5 0 1 2 4 0' | /tmp/assignment matching m 0 0 0 0 0 0

Single-worker evolution experiments
-----------------------------------

Status: kept for reproduction only (P9 and P10). No arm changes the released
solver. Neither candidate met its ten-second gate on 18 December 2026: p9
-0.2228% and hgs +0.0885% mean saving against c, where at least +0.10% was
required, and each lost more than 1% on three inputs. hgs beat its mutation
control by 0.49 percentage points, but that control lost 0.41% to c. The
incumbent controller C0 (arm c) stays the default.

Build on Linux with python build.py /tmp/route-exp from this directory.
Use python build.py /tmp/route-tests --test to build the unit tests.
The disposable build widens internal visibility only in its temporary copy.
From a shell call

    /tmp/route-exp evolve ARM MS WORK SEED 0 0 NUM_PARENTS

Provide whitespace-separated n, capacity, n delivery quantities, n pickup
quantities, the row-major (n+1) by (n+1) distance matrix, then one checked
safety cover. Each cover is its number of routes followed by the length and
expanded IDs of each route, without depot endpoints. Use IDs i for delivery
and n+i for pickup. At most n routes may be imported. Inputs are trusted
benchmark data. Invalid inputs can abort the process.

For example, the following prints a JSON object with the final checked
solution, elapsed microseconds, process high-water memory in KiB and stats.

    echo '2 9 2 2 1 1 0 5 4 5 0 2 4 2 0 2 2 1 3 2 2 4' | /tmp/route-exp evolve hgs 0 100 123 0 0 0

The live arms use zero extra parents. c uses uninterrupted separate-service
ILS. p9 devotes four tenths of the deadline to four starts, then runs three
warm continuations. Each continuation may improve its start by partitioning
the collected service IDs into whole parent routes. The integer master is
bounded by 50,000 search nodes and 25 ms inside the phase. restart uses the
best parent with the same phase schedule. hgs and mut run a steady-state
population search with and without selective route exchange, respectively.
Only feasible solutions can replace the global incumbent.

MS zero selects fixed work. WORK is the iteration count per ILS phase, or
the number of generations. For timed races supply a sufficiently large WORK
to leave MS binding. A one percent reserve is deducted from positive MS.
The clock excludes input decoding and external serialization. Measure wall
time separately and supervise the process.

Two offline arms accept additional validated covers after the safety cover.
combine takes 2 to 16 parents and uses WORK as the node limit. Its incumbent
and proof refer only to the supplied columns. polish takes one parent and
performs a warm separate-service ILS continuation. Do not feed archived
covers to the live arms. No default solver, Python option or release changes.

Stalled single-worker ILS experiment
------------------------------------

Status: kept for reproduction only (P11). No arm changes the released solver.
Crossover offered to a stalled search missed its quality gate on 18 December
2026: arm x saved 0.66% against c at two seconds and cost 0.19% more at ten,
where a saving of at least 0.10% was required. On 199-customer inputs it cost
0.32% more. The incumbent controller C0 (arm c) stays the default.

    /tmp/assignment stalled x 2000 10000000000 530 0 0 0 < input.txt
    /tmp/assignment stalled shadow 0 3000 530 0 0 0 < input.txt

Use the same integer instance prefix as above and exactly one safety cover.
The final three slots are reserved. Zero milliseconds selects fixed work.
The c arm runs the original separate-activity kernel. Every other arm samples
the incumbent and feasible current state every 128 iterations until 16 offers.
Retain the 12 most recent distinct successor patterns. After 384 iterations
without a new best and at least 768 iterations between offers, pick the most
different donor within 5% of best, preferring the newest tie. Education uses
fresh private randomness and up to four attempts. A timed call reserves 1%
for completion and caps proposal generation and staging at 16 ms per offer.

x uses crossover and mut uses spatial removal. Each may replace the current
state within 1% of best. The incumbent stays protected. shadow and probe
respectively exercise crossover and mutation with no adoption. These two
controls should match c at fixed work. The benchmark copies and instruments
the controller in a temporary directory. Production builds never import it.

JSON output includes cost, routes, native us through final verification and
Linux VmHWM in KiB. Each stats.checks row is [iteration, best, donor cost,
child cost or -1, adopted flag]. stats.events rows give [iteration, cost].
stats.distinct counts verified proposals different from both parents, with
repetitions between attempts allowed. The benchmark excludes process setup,
input decoding and output serialization from native time.
