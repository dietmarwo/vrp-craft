# Fixed-route passenger assignment

`vrp_craft.fixed_route.assign(instance, trips, *, time_limit=None)` minimizes total passenger waiting and riding cost for a given set of shuttle trips. It uses Python's standard library.

| Input field | Meaning |
| --- | --- |
| `fleet_size`, `capacity` | Number of vehicles and seats per vehicle. Capacity is positive. |
| `last_departure` | Inclusive upper bound on departure time. |
| `wait_weight`, `ride_weight` | Nonnegative integer costs per passenger per unit of time. |
| `arrivals` | Batches with an integer `time` and a `counts` array. Counts are nonnegative integers indexed by destination. Batches can be unsorted and share a time. |
| `routes` | Routes with destination IDs in `stops`, parallel integer `ride_times` measured from departure and a positive integer `duration` measured until the vehicle is available again. |
| `trips` | An iterable of slots with integer `vehicle`, `departure` and `route` fields. |

Times use a common unit and are nonnegative integers. Vehicle, route and destination IDs start at zero. All arrival count arrays use the same destination index. Every fixed slot must fit the fleet and horizon. A vehicle may depart again as soon as its preceding trip ends. Overlapping slots on the same vehicle raise `ValueError` even when the assignment could leave one of them empty.

Each passenger boards at or after their arrival time for a route serving their destination. The total board count on any trip is at most `capacity`. The cost of each passenger is `wait_weight * (departure - time) + ride_weight * ride_time`, summed over all passengers using exact integers.

The result has `trips` and `objective_value` keys. Each returned trip preserves its vehicle, route and departure, and adds a `board` array in the route's stop order. The result orders trips by departure and then vehicle, and omits unused slots. Existing input `board` arrays are ignored. The inputs are left intact.

```python
from vrp_craft.fixed_route import assign

instance = {
    "fleet_size": 1,
    "capacity": 2,
    "last_departure": 10,
    "wait_weight": 2,
    "ride_weight": 1,
    "arrivals": [{"time": 1, "counts": [1, 1]}],
    "routes": [{"stops": [0, 1], "ride_times": [3, 4], "duration": 6}],
}
plan = assign(instance, [{"vehicle": 0, "departure": 2, "route": 0}])
assert plan == {
    "trips": [{"vehicle": 0, "departure": 2, "route": 0, "board": [1, 1]}],
    "objective_value": 11,
}
```

To optimize boarding for an existing feasible dispatch plan, pass its trips and keep the incumbent if the time budget expires.

```python
improvement = assign(instance, incumbent["trips"], time_limit=0.25)
if improvement is not None:
    incumbent = improvement
```

Malformed input, such as a missing key or a value of the wrong type, raises `ValueError`. `time_limit` is a finite nonnegative wall-clock budget in seconds. The default `None` leaves the run unbounded. The function returns `None` when the fixed slots cannot serve all passengers or the time budget expires.

The flow network places each passenger batch at its destination's release event. Forward arcs connect consecutive events at the same destination and charge time spent waiting. Boarding arcs charge the route-specific ride cost, and a shared arc from each trip enforces its seat capacity. Integer min-cost flow assigns complete passenger counts and can revise earlier boarding decisions through residual arcs.
