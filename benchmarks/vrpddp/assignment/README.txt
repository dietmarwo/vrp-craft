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
