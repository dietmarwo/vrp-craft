"""Run with python -m unittest benchmarks.darp.test_tools."""

import copy
import json
import unittest

from .generator import FAMILIES, generate
from .oracle import solve_exact
from .validator import validate


def _node(node_id, x, earliest, latest, load, service=0):
    return {
        "node_id": node_id,
        "x": x,
        "y": 0,
        "earliest_time": earliest,
        "latest_time": latest,
        "service_duration": service,
        "load": load,
    }


def _delayed_pickup_instance():
    return {
        "num_users": 1,
        "num_nodes": 4,
        "num_vehicles": 1,
        "vehicle_capacity": 2,
        "maximum_ride_time": 2,
        "maximum_route_duration": 6,
        "nodes": [
            _node(0, 0, 0, 20, 0),
            _node(1, 1, 0, 20, 2, 2),
            _node(2, 2, 10, 10, -2),
            _node(3, 0, 0, 30, 0),
        ],
    }


class GeneratorTests(unittest.TestCase):
    def test_all_families_supply_json_serializable_feasible_answers(self):
        for family in FAMILIES:
            for requests in (0, 1, 3, 16, 96):
                for seed in (0, 2025):
                    with self.subTest(family=family, requests=requests, seed=seed):
                        sample = generate(requests, seed, family)
                        instance, warm_answer = json.loads(json.dumps(sample))
                        self.assertAlmostEqual(
                            validate(instance, warm_answer),
                            warm_answer["objective_value"],
                        )

    def test_seed_reproduces_distinct_instances(self):
        first = generate(12, 5, "clustered")
        self.assertEqual(first, generate(12, 5, "clustered"))
        self.assertNotEqual(first, generate(12, 6, "clustered"))

    def test_overlap_family_supplies_simultaneous_rides(self):
        _, warm_answer = generate(3, 1, "overlap")
        route = warm_answer["routes"]["0"]
        self.assertEqual(set(route[1:4]), {1, 2, 3})
        self.assertEqual(set(route[4:7]), {4, 5, 6})


class ValidatorTests(unittest.TestCase):
    def test_rejects_modified_reports_and_infeasible_routes(self):
        instance, warm_answer = generate(3, 8, "overlap")
        first_pickup = warm_answer["routes"]["0"][1]
        for field, key, value, match in (
            ("routes", "0", [0, first_pickup, first_pickup, 7], "repeated service node"),
            ("service_times", "1", float("nan"), "finite number"),
            ("service_times", "1", 10000, "outside its time window"),
            ("ride_times", "1", -1, "does not match its schedule"),
        ):
            with self.subTest(field=field, key=key, value=value):
                modified = copy.deepcopy(warm_answer)
                modified[field][key] = value
                with self.assertRaisesRegex(ValueError, match):
                    validate(instance, modified)

        with self.assertRaisesRegex(ValueError, "unknown vehicle"):
            validate(instance, dict(warm_answer, routes={"5": [0, 7]}))
        with self.assertRaisesRegex(ValueError, "does not match travel distance"):
            validate(instance, dict(warm_answer, objective_value=0))
        with self.assertRaisesRegex(ValueError, "exceeds its capacity"):
            validate(dict(instance, vehicle_capacity=2), warm_answer)
        with self.assertRaisesRegex(ValueError, "outside its ride time limit"):
            validate(dict(instance, maximum_ride_time=0), warm_answer)
        with self.assertRaisesRegex(ValueError, "maximum route duration"):
            validate(dict(instance, maximum_route_duration=0), warm_answer)

    def test_checks_completeness_and_same_vehicle_precedence(self):
        instance = _delayed_pickup_instance()
        instance["num_vehicles"] = 2
        instance["maximum_route_duration"] = 30
        empty_answer = {
            "routes": {"0": [0, 3], "1": [0, 3]},
            "service_times": {
                "depot_start_0": 0,
                "depot_end_0": 0,
                "depot_start_1": 0,
                "depot_end_1": 0,
            },
            "ride_times": {},
            "objective_value": 0,
        }
        with self.assertRaisesRegex(ValueError, "route for every vehicle"):
            validate(instance, dict(empty_answer, routes={"0": [0, 3]}))
        with self.assertRaisesRegex(ValueError, "serve every request"):
            validate(instance, empty_answer)
        split_answer = {
            "routes": {"0": [0, 2, 3], "1": [0, 1, 3]},
            "service_times": {"depot_start_0": 0, "2": 10, "depot_end_0": 12},
            "ride_times": {},
            "objective_value": 0,
        }
        with self.assertRaisesRegex(ValueError, "must be picked up first on vehicle"):
            validate(instance, split_answer)

    def test_checks_travel_after_service(self):
        instance = _delayed_pickup_instance()
        answer = {
            "routes": {"0": [0, 1, 2, 3]},
            "service_times": {"depot_start_0": 6, "1": 8, "2": 10, "depot_end_0": 12},
            "ride_times": {"1": 0},
            "objective_value": 4,
        }
        with self.assertRaisesRegex(ValueError, "cannot reach 2 by its service time"):
            validate(instance, answer)


class OracleTests(unittest.TestCase):
    def test_delays_pickup_and_depot_service_to_make_schedule_feasible(self):
        instance = _delayed_pickup_instance()
        answer = solve_exact(instance)
        self.assertEqual(validate(instance, answer), 4)
        self.assertAlmostEqual(answer["service_times"]["depot_start_0"], 6)
        self.assertAlmostEqual(answer["service_times"]["1"], 7)
        self.assertAlmostEqual(answer["ride_times"]["1"], 1)

    def test_detects_infeasible_timing_cycle(self):
        instance = _delayed_pickup_instance()
        self.assertIsNone(solve_exact(dict(instance, maximum_route_duration=5)))
        self.assertIsNone(solve_exact(dict(instance, maximum_ride_time=0)))

    def test_optimal_route_overlaps_rides_to_avoid_backtracking(self):
        instance = {
            "num_users": 2,
            "num_nodes": 6,
            "num_vehicles": 1,
            "vehicle_capacity": 2,
            "maximum_ride_time": 3,
            "maximum_route_duration": 20,
            "nodes": [
                _node(0, 0, 0, 20, 0),
                _node(1, 1, 0, 20, 1),
                _node(2, 2, 0, 20, 1),
                _node(3, 3, 0, 20, -1),
                _node(4, 4, 0, 20, -1),
                _node(5, 0, 0, 20, 0),
            ],
        }
        answer = solve_exact(instance)
        self.assertEqual(validate(instance, answer), 8)
        self.assertEqual(answer["routes"]["0"], [0, 1, 2, 3, 4, 5])
        serial_answer = solve_exact(dict(instance, vehicle_capacity=1))
        self.assertEqual(validate(dict(instance, vehicle_capacity=1), serial_answer), 10)

    def test_partitions_two_conflicting_requests_among_available_vehicles(self):
        instance = {
            "num_users": 2,
            "num_nodes": 6,
            "num_vehicles": 3,
            "vehicle_capacity": 1,
            "maximum_ride_time": 2,
            "maximum_route_duration": 6,
            "nodes": [
                _node(0, 0, 0, 10, 0),
                _node(1, -1, 1, 1, 1),
                _node(2, 1, 1, 1, 1),
                _node(3, -3, 3, 3, -1),
                _node(4, 3, 3, 3, -1),
                _node(5, 0, 0, 10, 0),
            ],
        }
        answer = solve_exact(instance)
        self.assertEqual(validate(instance, answer), 12)
        self.assertEqual(answer["routes"]["2"], [0, 5])
        self.assertIsNone(solve_exact(dict(instance, num_vehicles=1)))

    def test_tiny_generated_instances(self):
        for family in FAMILIES:
            for seed in (2, 4, 12):
                with self.subTest(family=family, seed=seed):
                    instance, warm_answer = generate(3, seed, family)
                    answer = solve_exact(instance)
                    self.assertLessEqual(
                        validate(instance, answer), validate(instance, warm_answer) + 1e-7
                    )

    def test_variable_size_groups(self):
        data, warm = generate(150, 88861, "overlap", variable_groups=True)
        self.assertGreater(validate(data, warm), 0)
        self.assertEqual((data, warm), generate(150, 88861, "overlap", variable_groups=True))
        self.assertNotEqual(data, generate(150, 88861, "overlap")[0])
        with self.assertRaises(ValueError):
            generate(15, 3, "tight", variable_groups=True)

    def test_oracle_is_limited_to_three_requests(self):
        instance, _ = generate(4, 0, "easy")
        with self.assertRaisesRegex(ValueError, "up to three requests"):
            solve_exact(instance)


if __name__ == "__main__":
    unittest.main()
