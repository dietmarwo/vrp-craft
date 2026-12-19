"""Check fixed shuttle assignment against direct enumeration on tiny cases."""

from collections import Counter, defaultdict
from itertools import product
from random import Random
import unittest

from vrp_craft.fixed_route import assign


def make_instance(arrivals, routes, *, capacity=1, fleet_size=1, wait=1, ride=1):
    return {
        "fleet_size": fleet_size,
        "capacity": capacity,
        "last_departure": 10,
        "wait_weight": wait,
        "ride_weight": ride,
        "arrivals": [{"time": time, "counts": counts} for time, counts in arrivals],
        "routes": [
            {"stops": stops, "ride_times": ride_times, "duration": duration}
            for stops, ride_times, duration in routes
        ],
    }


def slot(departure, route=0, vehicle=0):
    return {"departure": departure, "vehicle": vehicle, "route": route}


def enumerate_assignments(instance, slots, board=None):
    """Expand small batches to individual passengers and enumerate all choices."""
    choices = []
    for batch in instance["arrivals"]:
        for destination, count in enumerate(batch["counts"]):
            eligible = []
            for index, trip in enumerate(slots):
                route = instance["routes"][trip["route"]]
                delay = trip["departure"] - batch["time"]
                if delay >= 0:
                    for position, stop in enumerate(route["stops"]):
                        if stop == destination:
                            eligible.append((
                                index,
                                position,
                                instance["wait_weight"] * delay
                                + instance["ride_weight"] * route["ride_times"][position],
                            ))
            choices.extend([eligible] * count)

    best = None
    for allocation in product(*choices):
        loads = Counter(index for index, _, _ in allocation)
        if any(load > instance["capacity"] for load in loads.values()):
            continue
        if board is not None:
            actual = Counter((index, position) for index, position, _ in allocation)
            if actual != board:
                continue
        value = sum(cost for _, _, cost in allocation)
        best = value if best is None else min(best, value)
    return best


class FixedRouteTests(unittest.TestCase):
    def assert_matches_oracle(self, instance, slots):
        expected = enumerate_assignments(instance, slots)
        result = assign(instance, slots)
        if expected is None:
            self.assertIsNone(result)
            return
        self.assertIsNotNone(result)
        self.assertEqual(result["objective_value"], expected)
        slots_by_key = {
            (trip["departure"], trip["vehicle"], trip["route"]): index
            for index, trip in enumerate(slots)
        }
        board = Counter()
        for trip in result["trips"]:
            index = slots_by_key[trip["departure"], trip["vehicle"], trip["route"]]
            self.assertEqual(len(trip["board"]), len(instance["routes"][trip["route"]]["stops"]))
            self.assertTrue(1 <= sum(trip["board"]) <= instance["capacity"])
            for position, count in enumerate(trip["board"]):
                self.assertIs(type(count), int)
                self.assertGreaterEqual(count, 0)
                board[index, position] += count
        self.assertEqual(enumerate_assignments(instance, slots, board), expected)

    def test_reassigns_existing_greedy_boarding(self):
        instance = make_instance(
            [(0, [1, 1])],
            [([0, 1], [1, 2], 3), ([0, 1], [1, 10], 10)],
        )
        early, late = slot(0), slot(3, 1)
        early["board"] = [1, 0]
        late["board"] = [0, 1]
        result = assign(instance, [late, early])
        self.assertEqual(result, {
            "trips": [dict(early, board=[0, 1]), dict(late, board=[1, 0])],
            "objective_value": 6,
        })
        self.assertEqual(early["board"], [1, 0])
        self.assertEqual(late["board"], [0, 1])

    def test_shared_capacity_can_require_reversing_an_earlier_flow(self):
        instance = make_instance(
            [(0, [1, 1])],
            [([0, 1], [0, 1], 2), ([0], [1], 2)],
        )
        self.assertEqual(assign(instance, [slot(0), slot(2, 1)]), {
            "trips": [dict(slot(0), board=[0, 1]), dict(slot(2, 1), board=[1])],
            "objective_value": 4,
        })

    def test_release_times_duplicate_batches_and_unused_slots(self):
        instance = make_instance(
            [(4, [1]), (4, [2]), (2, [0])],
            [([0], [5], 1)], capacity=3, wait=9, ride=4,
        )
        self.assertEqual(assign(instance, [slot(0), slot(4), slot(9)]), {
            "trips": [dict(slot(4), board=[3])],
            "objective_value": 60,
        })
        self.assertIsNone(assign(instance, [slot(0), slot(3)]))

    def test_validates_fleet_before_dropping_unused_trips(self):
        instance = make_instance([(0, [1])], [([0], [1], 3)], fleet_size=2)
        with self.assertRaisesRegex(ValueError, "overlapping"):
            assign(instance, [slot(0), slot(2)])
        self.assertEqual(assign(instance, [slot(0), slot(0, vehicle=1)])["objective_value"], 1)
        self.assertEqual(assign(instance, [slot(0), slot(3)])["objective_value"], 1)
        with self.assertRaisesRegex(ValueError, "outside"):
            assign(instance, [slot(0, vehicle=2)])

    def test_empty_infeasible_and_expired_calls(self):
        empty = make_instance([], [([0], [1], 3)])
        nonempty = make_instance([(11, [1])], [([0], [1], 3)])
        self.assertEqual(assign(empty, [slot(0)]), {"trips": [], "objective_value": 0})
        self.assertIsNone(assign(nonempty, [slot(10)]))
        self.assertIsNone(assign(empty, [], time_limit=0))
        with self.assertRaisesRegex(ValueError, "time_limit"):
            assign(empty, [], time_limit=float("nan"))

    def test_malformed_input_raises_value_error(self):
        instance = make_instance([(0, [1])], [([0], [1], 3)])
        broken = dict(instance)
        del broken["capacity"]
        for args in (
            (broken, [slot(0)]),
            (dict(instance, arrivals=5), [slot(0)]),
            (dict(instance, routes=[{"stops": [0], "duration": 3}]), [slot(0)]),
            (instance, None),
            (instance, [{"vehicle": 0, "route": 0}]),
        ):
            with self.subTest(args=args), self.assertRaises(ValueError):
                assign(*args)

    def test_large_exact_counts_and_costs(self):
        count = 10**20
        weight = 10**30
        instance = make_instance(
            [(0, [count])], [([0], [1], 3)], capacity=count, wait=weight, ride=weight,
        )
        self.assertEqual(assign(instance, [slot(3)]), {
            "trips": [dict(slot(3), board=[count])],
            "objective_value": 4 * count * weight,
        })

    def test_exhaustive_tiny_cross_check(self):
        random = Random(37)
        for case in range(200):
            batches = defaultdict(lambda: [0, 0])
            for _ in range(random.randrange(5)):
                batches[random.randrange(4)][random.randrange(2)] += 1
            routes = [
                (stops, [random.randrange(6) for _ in stops], 1)
                for stops in ([0], [1], [0, 1], [1, 0], [1, 1, 0])
            ]
            instance = make_instance(
                list(batches.items()),
                routes,
                capacity=random.randint(1, 3),
                fleet_size=2,
                wait=random.randrange(4),
                ride=random.randrange(4),
            )
            slots = [
                slot(departure, random.randrange(len(routes)), vehicle)
                for departure, vehicle in random.sample(list(product(range(4), range(2))),
                                                        random.randrange(5))
            ]
            with self.subTest(case=case):
                self.assert_matches_oracle(instance, slots)


if __name__ == "__main__":
    unittest.main()
