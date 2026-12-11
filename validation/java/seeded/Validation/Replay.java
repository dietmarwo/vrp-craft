package Validation;

import Evaluators.MovementType;
import Improvement.CandidateNode;
import Solution.Node;
import Solution.Route;
import Solution.Solution;
import java.util.Random;
import java.util.StringJoiner;

/** Process-local instrumentation for one search per JVM. */
public final class Replay {
    private static final long SEED = Long.parseLong(System.getProperty("replay.seed", "0"));
    private static final boolean MOVES = Boolean.getBoolean("replay.moves");
    public static int iteration;
    public static String phase;

    private Replay() {}

    public static Random random(long offset) {
        return new Random(SEED + offset);
    }

    public static int draw(Random owner, String site, int bound) {
        int value = owner.nextInt(bound);
        System.out.printf("rng\t%d\t%s\t%d\t%d%n", iteration, site, bound, value);
        return value;
    }

    public static void phase(String name) {
        phase = name;
    }

    public static void state(String name, Solution solution) {
        System.out.printf("state\t%d\t%s\t%s\t%s%n", iteration, name,
                Baseline.cost(solution.f), Baseline.routes(solution));
    }

    public static void sequence(String name, Node[] nodes, int count) {
        StringJoiner ids = new StringJoiner(",");
        for (int i = 0; i < count; i++) {
            ids.add(Integer.toString(nodes[i].name));
        }
        System.out.printf("%s\t%d\t%s%n", name, iteration, ids);
    }

    public static void adapt(double distance, double ideal, double omega,
                             double eta, double threshold, boolean accepted) {
        System.out.printf("adapt\t%d\t%s\t%s\t%s\t%s\t%s\t%d%n",
                iteration, Baseline.cost(distance), ideal, omega, eta,
                Baseline.cost(threshold), accepted ? 1 : 0);
    }

    public static void opened(int count) {
        if (MOVES) {
            System.out.printf("open\t%d\t%s\t%d%n", iteration, phase, count);
        }
    }

    public static void move(String scope, CandidateNode candidate, Runnable apply) {
        if (!MOVES) {
            apply.run();
            return;
        }
        Route a = candidate.a.route;
        Route b = candidate.b.route;
        String oldA = Baseline.route(a);
        String oldB = Baseline.route(b);
        int loadA = a.totalDemand;
        int loadB = b.totalDemand;
        String endpoints = node(candidate.a) + "," + node(candidate.b) + ","
                + (candidate.moveType == MovementType.SWAPStar
                ? node(candidate.prevA) + "," + node(candidate.prevB) : "-,-");
        apply.run();
        System.out.printf("move\t%d\t%s\t%s\t%s\t%d\t%d\t%s\t%s\t%s\t%d\t%s\t%s\t%s\t%s\t%d\t%d%n",
                iteration, phase, scope, candidate.moveType, a.nameRoute, b.nameRoute,
                endpoints, Baseline.cost(candidate.cost), Baseline.cost(candidate.evaluationCost),
                candidate.gain, oldA, oldB, Baseline.route(a), Baseline.route(b),
                a.totalDemand - loadA, b.totalDemand - loadB);
    }

    private static String node(Node node) {
        return node == null ? "-" : Integer.toString(node.name);
    }
}
