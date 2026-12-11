# Repair and local-search differential replay

From the project root, run `validation/improvement/check.py` for 40 states,
or `validation/improvement/check.py --full` for 2,400. The script requires
Python 3.10 or later, a JDK, and the Rust toolchain. It compiles the vendored
pristine Java sources and the Rust library in a temporary directory.
`JAVA`, `JAVAC`, `CARGO`, and `RUSTC` can override executable paths.

The full run uses 10 seeded, 15-node Euclidean instances in each distance
mode. Each instance has 60 repair and 60 local-search starting states.
Repair starts from random packings using the capacity lower bound, which
allows overloads. Local search starts from feasible packings with a
randomized node and depot dirty mask. The Java neighborhood size varies
across instances.

The check requires identical route order and orientation, exact rounded
objectives, and absolute objective agreement to 1e-9 in unrounded mode.
It independently checks each resulting Rust route set for customer
coverage, capacity, fleet size, and objective. The full run matched
all 1,200 rounded and 1,200 unrounded states with exact objective equality.

The Rust tests in `src/improvement/tests.rs` include a unit-distance repair
fixture requiring two new routes and a local search fixture that eliminates
one route. Both expected route orders and objectives were checked against
the pristine Java phases. The Rust tests also exercise a capped repair
failure, dirty-node filtering and a cost improvement equal to epsilon.
