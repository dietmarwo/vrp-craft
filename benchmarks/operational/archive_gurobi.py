#!/usr/bin/env python3
"""Archive the formulation for each distinct instance and fleet policy in a manifest."""

import argparse
from hashlib import sha256
import json
from pathlib import Path

from adapters import CONFIGS, MIP_FORMULATION, _mip_model
from problem import load


def archive_models(manifest_path, output, config):
    import gurobipy as gp

    manifest_bytes = manifest_path.read_bytes()
    manifest = json.loads(manifest_bytes)
    output.mkdir(parents=True, exist_ok=False)
    models = {}
    with gp.Env(empty=True) as environment:
        environment.setParam("OutputFlag", 0)
        environment.start()
        for day in manifest["days"]:
            path = manifest_path.parent / day["instance"]
            digest = sha256(path.read_bytes()).hexdigest()
            if digest != day["instance_sha256"]:
                raise ValueError(f"mismatched instance hash on {path}")
            exact = day["fleet_policy"] == "exactly"
            key = (digest, day["fleet"], exact)
            if key not in models:
                problem = load(path, day["fleet"], exact)
                models[key] = export_model(gp, environment, problem, output, day["case_id"])
                models[key].update(instance_sha256=digest, fleet=problem.vehicles,
                                   fleet_policy=day["fleet_policy"], cases=[])
            models[key]["cases"].append(day["case_id"])
    index = {"formulation": MIP_FORMULATION, "gurobi_version": ".".join(map(str, gp.gurobi.version())),
             "manifest_sha256": sha256(manifest_bytes).hexdigest(), "config": config,
             "parameters": {"Threads": 1, "MIPGap": 0, "MIPGapAbs": 0, **CONFIGS["gurobi"][config]},
             "models": list(models.values())}
    (output / "models.json").write_text(json.dumps(index, indent=2, sort_keys=True) + "\n")
    return index


def export_model(gp, environment, problem, output, case_id):
    if len(problem.demands) == 1:
        return {"file": None, "immediate_result": "infeasible" if problem.exact else "empty_instance"}
    if problem.exact and len(problem.demands) - 1 < problem.vehicles:
        return {"file": None, "immediate_result": "fewer_customers_than_vehicles"}
    if any(demand > problem.capacity for demand in problem.demands):
        return {"file": None, "immediate_result": "customer_above_capacity"}
    destination = output / f"{case_id}.mps.gz"
    with gp.Model("cvrp", env=environment) as model:
        _mip_model(gp, model, problem.matrix, problem.demands, problem.capacity,
                   problem.vehicles, problem.exact)
        model.update()
        model.write(str(destination))
        return {"file": destination.name, "sha256": sha256(destination.read_bytes()).hexdigest(),
                "variables": model.NumVars, "constraints": model.NumConstrs}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("manifest", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--config", required=True, choices=CONFIGS["gurobi"])
    args = parser.parse_args()
    index = archive_models(args.manifest, args.output, args.config)
    print(f"Archived {sum(bool(row['file']) for row in index['models'])} Gurobi models")


if __name__ == "__main__":
    main()
