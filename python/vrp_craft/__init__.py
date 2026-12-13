"""Fixed-fleet capacitated vehicle routing with independently checked plans.

vrp-craft is a Rust port of the AILS-II metaheuristic for the capacitated vehicle
routing problem. This package calls the Rust library in-process.

    import vrp_craft

    instance = vrp_craft.Instance.from_file("E-n22-k4.vrp")
    result = vrp_craft.solve(instance, exact_routes=4, selector="en", seed=41, iterations=30)
    print(result.status, result.cost, result.routes)

Main entry points:

- ``Instance``: a problem, from a CVRPLIB file, a cost matrix or coordinates.
- ``solve``: search for a plan with one or eight threads.
- ``check``: verify a plan independently of the solver.
- ``exact_optimum``: enumerate the optimum of an instance with up to eight customers.
- ``format_routes``, ``parse_routes``, ``read_routes``, ``write_routes``: the route
  file format of the ``ails-rust`` command-line tool.

The complete reference is docs/python-api.md in the repository:
https://github.com/dietmarwo/vrp-craft/blob/main/docs/python-api.md
"""

from ._native import (
    WORKER_COUNT,
    CheckResult,
    Incumbent,
    Instance,
    InstanceError,
    Projection,
    RouteError,
    SelectorContractError,
    SolverError,
    SolveResult,
    __version__,
    build_info,
    candidate_check,
    candidate_info,
    candidate_source,
    check,
    exact_optimum,
    format_routes,
    parse_routes,
    project_previous,
    read_routes,
    selectors,
    solve,
    worker_seeds,
    write_routes,
)

__all__ = [
    "WORKER_COUNT",
    "CheckResult",
    "Incumbent",
    "Instance",
    "InstanceError",
    "Projection",
    "RouteError",
    "SelectorContractError",
    "SolveResult",
    "SolverError",
    "__version__",
    "build_info",
    "candidate_check",
    "candidate_info",
    "candidate_source",
    "check",
    "exact_optimum",
    "format_routes",
    "parse_routes",
    "project_previous",
    "read_routes",
    "selectors",
    "solve",
    "worker_seeds",
    "write_routes",
]
