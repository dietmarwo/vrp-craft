package AHD;

import Data.Instance;
import SearchMethod.AILSII;
import SearchMethod.InputParameters;
import SearchMethod.StoppingCriterionType;
import Solution.Solution;
import Validation.Baseline;
import Validation.Replay;
import java.util.ArrayList;
import java.util.Arrays;

public final class Main {
    private Main() {}

    public static void main(String[] args) {
        if (args.length % 2 != 0) {
            throw new IllegalArgumentException("Expected option/value pairs");
        }
        SolverSelectors.Name selector = SolverSelectors.Name.BASELINE;
        int warmupIterations = 0;
        boolean includeSetup = false;
        for (int i = 0; i < args.length; i += 2) {
            switch (args[i]) {
                case "-selector" -> selector = SolverSelectors.Name.parse(args[i + 1]);
                case "-warmupIterations" -> warmupIterations = Integer.parseInt(args[i + 1]);
                case "-includeSetup" -> includeSetup = switch (args[i + 1]) {
                    case "true" -> true;
                    case "false" -> false;
                    default -> throw new IllegalArgumentException("-includeSetup expects true or false");
                };
                default -> {}
            }
        }
        if (warmupIterations < 0) {
            throw new IllegalArgumentException("Warmup iteration count must be nonnegative");
        }

        long setupStart = System.nanoTime();
        InputParameters input = Baseline.parameters(args);
        if (!Double.isFinite(input.getTimeLimit()) || input.getTimeLimit() < 0
                || (input.getConfig().getStoppingCriterionType() == StoppingCriterionType.Iteration
                    && input.getTimeLimit() != Math.floor(input.getTimeLimit()))) {
            throw new IllegalArgumentException("Invalid search budget");
        }
        Instance instance = new Instance(input);
        input.getConfig().setVarphi(Math.min(input.getConfig().getVarphi(), instance.getSize() - 1));
        long inputNanos = System.nanoTime() - setupStart;
        if (warmupIterations > 0) {
            ArrayList<String> options = new ArrayList<>(Arrays.asList(args));
            options.addAll(Arrays.asList("-best", "-1", "-stoppingCriterion", "Iteration",
                    "-limit", Integer.toString(warmupIterations)));
            InputParameters warmup = Baseline.parameters(options.toArray(String[]::new));
            warmup.getConfig().setVarphi(input.getConfig().getVarphi());
            Replay.begin(false);
            solver(instance, warmup, selector).search();
        }

        setupStart = System.nanoTime();
        AILSII measured = solver(instance, input, selector);
        long setupNanos = inputNanos + System.nanoTime() - setupStart;
        boolean trace = Boolean.getBoolean("replay.trace");
        if (includeSetup && trace && input.getConfig().getStoppingCriterionType() == StoppingCriterionType.Time) {
            throw new IllegalArgumentException("Timed end-to-end trials require tracing disabled");
        }
        if (includeSetup) measured.includeSetup(setupNanos, input.getConfig());
        Replay.begin(trace);
        long searchStart = System.nanoTime();
        boolean feasible = measured.search();
        long searchNanos = System.nanoTime() - searchStart;
        if (!feasible) {
            System.out.printf("status\tno_feasible_found\tdeadline%n");
            metrics(measured, setupNanos, searchNanos);
            System.exit(3);
        }
        Solution best = measured.getBestSolution();
        if (best.checking("reconstructed reference result", true, true)) {
            throw new IllegalStateException("Invalid final solution");
        }
        System.out.printf("result\t%d\t%s\t%s%n",
                measured.getIterator(), Baseline.cost(best.f), Baseline.routes(best));
        metrics(measured, setupNanos, searchNanos);
    }

    private static void metrics(AILSII measured, long setupNanos, long searchNanos) {
        System.out.printf("metrics\t%d\t%d\t%d\t%d\t%d\t%d\t%d%n", setupNanos,
                measured.getFirstFeasibleNanos(), searchNanos, measured.getSelectorNanos(),
                Replay.moves, Replay.repairs, measured.getSelectorFallbacks());
    }

    private static AILSII solver(Instance instance, InputParameters input,
                                 SolverSelectors.Name selector) {
        AILSII solver = new AILSII(instance, input);
        solver.setPrint(false);
        solver.setSelector(selector);
        return solver;
    }
}
