"""Time windows, heterogeneous fleets, uncertain deliveries and required edges.

Vertices, vehicles, tasks, and modes use zero-based indices. Use integer costs,
times, and loads in consistent units. A plan has one route per vehicle, including
an empty route for each idle vehicle.
"""

from collections.abc import Sequence
from dataclasses import dataclass

from . import _native

__all__ = [
    "Audit",
    "Budgeted",
    "Edge",
    "Mode",
    "Network",
    "Outcome",
    "Problem",
    "RouteInfo",
    "Scenarios",
    "Stop",
    "Task",
    "Vehicle",
    "Visit",
    "check",
    "solve",
]


@dataclass(frozen=True)
class Mode:
    """Service from entry to exit at the given cost and duration."""

    entry: int
    exit: int
    cost: int
    duration: int


@dataclass(frozen=True)
class Task:
    """Mandatory service with a start window. An empty eligible set allows any vehicle."""

    modes: Sequence[Mode]
    demand: int
    open: int
    close: int
    eligible: Sequence[int] = ()


@dataclass(frozen=True)
class Vehicle:
    """One depot, capacity and shift, with fixed and variable cost for an active route."""

    depot: int
    capacity: int
    fixed: int
    rate: int
    start: int
    end: int


@dataclass(frozen=True)
class Budgeted:
    """Add up to gamma of a route's largest demand deviations to its nominal load."""

    gamma: int
    deviations: Sequence[int]


@dataclass(frozen=True)
class Scenarios:
    """Enforce nominal capacity and capacity under each row of full task loads."""

    loads: Sequence[Sequence[int]]


@dataclass(frozen=True)
class Problem:
    """Separate travel cost and time matrices. A -1 entry in both marks a missing leg."""

    cost: Sequence[Sequence[int]]
    time: Sequence[Sequence[int]]
    tasks: Sequence[Task]
    vehicles: Sequence[Vehicle]
    uncertainty: Budgeted | Scenarios | None = None


@dataclass(frozen=True)
class Visit:
    """A task served in one of its modes."""

    task: int
    mode: int = 0


@dataclass(frozen=True)
class Stop:
    """Times for one service stop, in the same order as the visits."""

    arrival: int
    start: int
    departure: int


@dataclass(frozen=True)
class RouteInfo:
    """Cost, nominal and worst-case load, return time and service times for one route."""

    cost: int
    nominal: int
    load: int
    finish: int
    stops: list[Stop]


@dataclass(frozen=True)
class Audit:
    """Checked total cost and details for every vehicle's route."""

    cost: int
    routes: list[RouteInfo]


@dataclass(frozen=True)
class Outcome:
    """Search result with a checked incumbent when one is available."""

    plan: list[list[Visit]] | None
    cost: int | None
    work: int
    improvements: int
    status: str
    stop: str


@dataclass(frozen=True)
class Edge:
    """One input edge, with optional travel in both directions."""

    source: int
    target: int
    length: int
    both: bool = False


class Network:
    """Shortest deadhead paths with input edge identities preserved."""

    def __init__(self, vertices: int, edges: Sequence[Edge]) -> None:
        self._native = _native.RichNetwork(vertices, edges)

    @property
    def matrix(self) -> list[list[int]]:
        """Shortest travel lengths, with -1 for unreachable pairs."""
        return self._native.matrix

    def modes(self, edge: int, cost: int, duration: int) -> list[Mode]:
        """Service mode for each permitted traversal direction of the edge."""
        return [Mode(*mode) for mode in self._native.modes(edge, cost, duration)]

    def path(self, source: int, target: int) -> list[tuple[int, int, int]]:
        """Shortest deadhead path as (edge index, source, target) triples."""
        return self._native.path(source, target)

    def expand(
        self,
        problem: Problem,
        plan: Sequence[Sequence[Visit]],
        required: Sequence[int | None],
    ) -> list[list[tuple[int | None, int, int, int | None]]]:
        """Expand a checked plan into (edge, source, target, task) records per vehicle.

        Use this network's matrix for both cost and time, and supply an edge
        index or None for each task. A record's edge is None for point service,
        and its task is None for travel between services.
        """
        return self._native.expand(problem, plan, required)


def check(problem: Problem, plan: Sequence[Sequence[Visit]]) -> Audit:
    """Check a complete plan and return its audit. Invalid inputs raise ValueError."""
    cost, routes = _native.rich_check(problem, plan)
    return Audit(
        cost,
        [
            RouteInfo(route_cost, nominal, load, finish, [Stop(*stop) for stop in stops])
            for route_cost, nominal, load, finish, stops in routes
        ],
    )


def solve(
    problem: Problem,
    *,
    seed: int = 0,
    max_work: int = 100000,
    time_limit: float | None = None,
    exact: bool = False,
    warm: Sequence[Sequence[Visit]] | None = None,
    until_limit: bool = False,
) -> Outcome:
    """Search within a work budget and optional wall limit in seconds.

    Exact mode accepts up to 12 tasks and 64 vehicles. A warm plan must pass the
    checker and can be returned before any search work is performed. The
    heuristic normally stops after a fixed restart schedule; ``until_limit=True``
    keeps restarting until ``max_work`` or ``time_limit`` is reached.
    """
    plan, cost, work, improvements, status, stop = _native.rich_solve(
        problem, seed, max_work, time_limit, exact, warm, until_limit
    )
    if plan is not None:
        plan = [[Visit(*visit) for visit in route] for route in plan]
    return Outcome(plan, cost, work, improvements, status, stop)
