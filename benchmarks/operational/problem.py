"""Shared CVRPLIB loading, stable ID route files, and an independent route check."""

from dataclasses import dataclass
from math import hypot
from pathlib import Path


@dataclass(frozen=True)
class Problem:
    ids: tuple
    matrix: tuple
    demands: tuple
    capacity: int
    vehicles: int
    exact: bool

    @property
    def depot(self):
        return self.ids[0]

    def check(self, routes):
        if any(not route for route in routes):
            raise ValueError("empty exported vehicle route")
        if len(routes) > self.vehicles or (self.exact and len(routes) != self.vehicles):
            raise ValueError("fleet count differs from dispatch policy")
        seen = set()
        for route in routes:
            if any(not isinstance(node, int) or not 1 <= node < len(self.ids) for node in route):
                raise ValueError("unknown customer or depot in a route")
            for node in route:
                if node in seen:
                    raise ValueError("customer served more than once")
                seen.add(node)
            if sum(self.demands[node] for node in route) > self.capacity:
                raise ValueError("vehicle capacity exceeded")
        if len(seen) != len(self.ids) - 1:
            raise ValueError("missing customers")
        return self.cost(routes)

    def cost(self, routes):
        return sum(self.matrix[a][b] for route in routes
                   for a, b in zip([0, *route], [*route, 0]))

    def internal(self, routes, *, project=False):
        indices = {node: i for i, node in enumerate(self.ids)}
        if project:
            return [r for route in routes if (r := [indices[node] for node in route
                                                    if node in indices and node != self.depot])]
        if unknown := {node for route in routes for node in route if node not in indices}:
            raise ValueError(f"unknown external customer IDs {sorted(unknown)}")
        return [[indices[node] for node in route] for route in routes]

    def route_text(self, routes, cost):
        rows = ["AILS-ROUTES 1 external-ids"]
        rows.extend(" ".join(["route", str(i), *(str(self.ids[node]) for node in route)])
                    for i, route in enumerate(routes, 1))
        rows.append(f"cost {cost}")
        return "\n".join(rows) + "\n"


def route_file(path):
    lines = Path(path).read_text().splitlines()
    if len(lines) < 2 or lines[0] != "AILS-ROUTES 1 external-ids" or not lines[-1].startswith("cost "):
        raise ValueError(f"invalid route file {path}")
    parsed = [row.split() for row in lines[1:-1]]
    if any(len(row) < 3 or row[0] != "route" or int(row[1]) < 0 for row in parsed):
        raise ValueError(f"invalid route row in {path}")
    if len({int(row[1]) for row in parsed}) != len(parsed):
        raise ValueError(f"duplicate vehicle ID in {path}")
    return [[int(node) for node in row[2:]] for row in parsed], int(lines[-1].split()[1])


def load(path, vehicles, exact):
    fields, sections = {}, {}
    section = None
    for raw in Path(path).read_text().splitlines():
        line = raw.strip()
        if not line or line == "EOF":
            continue
        if line.endswith("_SECTION"):
            section = sections.setdefault(line, [])
        elif section is not None:
            section.append(line.split())
        else:
            key, _, value = line.partition(":")
            fields[key.strip()] = value.strip()
    demands = {int(node): int(demand) for node, demand in sections["DEMAND_SECTION"]}
    depot, end = [int(token) for row in sections["DEPOT_SECTION"] for token in row]
    if end != -1 or demands[depot] != 0 or len(demands) != int(fields["DIMENSION"]):
        raise ValueError(f"invalid depot or demand section in {path}")
    ids = (depot, *sorted(set(demands) - {depot}))
    if fields["EDGE_WEIGHT_TYPE"] == "EUC_2D":
        coordinates = {int(node): (float(x), float(y)) for node, x, y in sections["NODE_COORD_SECTION"]}
        matrix = tuple(tuple(int(hypot(coordinates[a][0] - coordinates[b][0],
                                       coordinates[a][1] - coordinates[b][1]) + 0.5)
                             for b in ids) for a in ids)
    elif fields["EDGE_WEIGHT_TYPE"] == "EXPLICIT":
        matrix = explicit_matrix(fields, sections, ids)
    else:
        raise ValueError(f"unsupported routing cost in {path}")
    capacity = int(fields["CAPACITY"])
    if vehicles < 1 or capacity < 1 or any(demand < 0 for demand in demands.values()):
        raise ValueError(f"invalid fleet or demand in {path}")
    return Problem(ids, matrix, tuple(demands[node] for node in ids), capacity, vehicles, exact)


def explicit_matrix(fields, sections, ids):
    values = iter(int(token) for row in sections["EDGE_WEIGHT_SECTION"] for token in row)
    order = sorted(ids)
    n = len(order)
    kind = fields["EDGE_WEIGHT_FORMAT"]
    if kind == "FULL_MATRIX":
        matrix = [[next(values) for _ in order] for _ in order]
    elif kind == "LOWER_ROW":
        matrix = [[0] * n for _ in order]
        for i in range(n):
            for j in range(i):
                matrix[i][j] = matrix[j][i] = next(values)
    else:
        raise ValueError(f"unsupported explicit edge format {kind}")
    if next(values, None) is not None:
        raise ValueError("extra explicit costs")
    nodes = [order.index(node) for node in ids]
    return tuple(tuple(matrix[a][b] for b in nodes) for a in nodes)
