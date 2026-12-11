# Importing operator dispatch days

Use one JSON index and local CVRPLIB instances. This profile covers a homogeneous fleet, a single depot and one round trip per vehicle. Serve each mandatory stop once and charge both depot legs. Retain the operator's customer IDs between days. Rounded EUC_2D or a qualified symmetric nonnegative integer explicit matrix can represent travel cost. Time windows, heterogeneous vehicles, multiple trips and directed road times require further solver qualification.

The operator supplies the actual deadline, the minimum worth achieving in the chosen cost unit, acceptable on-time feasibility loss, and the number of independent held-out weeks or depots needed. Record those business decisions before evaluation. For observations from a single depot, define suitable independent time blocks using training data. The four-series synthetic interval is specific to its generator.

The following index excerpt illustrates an ordinary selection day. Paths are relative to the index. Include analogous rows for the other chronological partitions. The previous day's plan is optional and its claimed cost belongs to yesterday. The runner evaluates it under today's costs. Archive the original plan separately so that you can establish its availability and provenance.

```json
{
  "schema": 1,
  "timezone": "Europe/Berlin",
  "cost_unit": "metres",
  "days": [{
    "case_id": "west-2025-03-10",
    "series": "west-week-11",
    "family": "west",
    "base_day": "west-2025-03-10",
    "partition": "selection",
    "date": "2025-03-10",
    "stratum": "recurring",
    "fleet_policy": "at-most",
    "fleet": 6,
    "instance": "days/west-2025-03-10.vrp",
    "dispatch_cutoff": "2025-03-10T07:30:00+01:00",
    "input_as_of": "2025-03-10T07:28:00+01:00",
    "previous": "plans/west-2025-03-09.routes",
    "previous_date": "2025-03-09",
    "previous_case_id": "west-2025-03-09",
    "previous_available_at": "2025-03-09T17:00:00+01:00"
  }]
}
```

```sh
python3 benchmarks/operational/import_days.py days/index.json --partition train --output /tmp/operator-train
python3 benchmarks/operational/import_days.py days/index.json --partition selection --output /tmp/operator-selection
python3 benchmarks/operational/import_days.py days/index.json --partition held-out --freeze /path/to/your/freeze.json --output /tmp/operator-holdout
```

The importer verifies chronology, base-day partition isolation, service-day cutoff timestamps, the fleet contract and relative source paths. It writes one immutable instance and optional previous-day plan per case, together with content hashes. Obtain these files from historical dispatch records with the same information cutoff for every solver. Review the retained data for day-to-day dependencies when forming analysis blocks.

For each supplied previous plan, include its source-day row under `previous_case_id` in the index. If its day predates the index, add `previous_instance`, `previous_fleet` and `previous_fleet_policy` to the current row. The importer independently checks the plan and its saved objective against that previous instance, then archives the prior data, availability timestamp and route hash for the runner.
