package Validation;

import Data.Instance;
import SearchMethod.AILSII;
import SearchMethod.InputParameters;
import Solution.Node;
import Solution.Route;
import Solution.Solution;
import java.util.StringJoiner;

/** A runner shared by pristine and seeded builds. */
public final class Baseline {
    private Baseline() {}

    public static InputParameters parameters(String[] args) {
        InputParameters input = new InputParameters();
        input.readingInput(args);
        for (int i = 0; i + 1 < args.length; i += 2) {
            if (args[i].equals("-knnLimit")) {
                int limit = Integer.parseInt(args[i + 1]);
                if (limit < input.getConfig().getVarphi()) {
                    throw new IllegalArgumentException("knnLimit must be at least varphi");
                }
                input.getConfig().setKnnLimit(limit);
            }
        }
        return input;
    }

    public static String route(Route route) {
        StringJoiner names = new StringJoiner(",");
        Node depot = route.first;
        Node node = depot;
        int visited = 0;
        do {
            if (++visited > route.numElements) {
                throw new IllegalStateException("broken route cycle");
            }
            names.add(Integer.toString(node.name));
            node = node.next;
        } while (node != depot);
        if (visited != route.numElements) {
            throw new IllegalStateException("wrong route size");
        }
        return names.add("0").toString();
    }

    public static String routes(Solution solution) {
        StringJoiner paths = new StringJoiner(";");
        for (int i = 0; i < solution.numRoutes; i++) {
            paths.add(route(solution.routes[i]));
        }
        return paths.toString();
    }

    public static void main(String[] args) {
        InputParameters input = parameters(args);
        AILSII solver = new AILSII(new Instance(input), input);
        solver.setPrint(false);
        solver.search();
        Solution best = solver.getBestSolution();
        if (best.checking("baseline result", true, true)) {
            throw new IllegalStateException("invalid final solution");
        }
        System.out.printf("result\t%d\t%s\t%s%n",
                solver.getIterator(), cost(best.f), routes(best));
    }

    public static String cost(double value) {
        if (value >= Long.MIN_VALUE && value < 0x1.0p63 && value == (long) value) {
            return Long.toString((long) value);
        }
        return Double.toString(value);
    }
}
