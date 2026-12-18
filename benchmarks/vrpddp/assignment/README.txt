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
