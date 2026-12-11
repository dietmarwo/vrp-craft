package AHD;

import Data.Instance;
import Solution.Node;
import Solution.Solution;
import Validation.Replay;
import java.util.Locale;
import java.util.Random;
import java.util.StringJoiner;

/** Adapts the paper's node view without letting eligibility writes change the live solution. */
public final class SolverSelectors {
    public enum Name {
        BASELINE, SEED, PFD, DDD, EN;

        public static Name parse(String name) {
            return valueOf(name.toUpperCase(Locale.ROOT));
        }

        String label() {
            return name().toLowerCase(Locale.ROOT);
        }
    }

    private static final class WorkLimit extends RuntimeException {}
    private final Name name;
    private final float[][] distances;
    private final int[][] neighbors;
    private final SelectorRandom rng;
    private long fallbackCount;
    private long elapsedNanos;

    public SolverSelectors(Instance instance, Name name) {
        this.name = name;
        neighbors = instance.getKnn();
        distances = instance.distancesForSelector();
        rng = new SelectorRandom(Replay.seed(4));
    }

    public int[] select(Solution solution, int quota) {
        if (quota < 0 || quota > solution.getSize()) {
            throw new IllegalArgumentException("Invalid selector quota " + quota);
        }
        long start = System.nanoTime();
        int[] raw = quota == 0 ? new int[0] : run(solution, quota);
        boolean valid = valid(raw, solution.getSolution(), quota);
        int[] chosen = raw;
        if (!valid) {
            fallbackCount++;
            chosen = new int[quota];
            int count = 0;
            for (Node node : solution.getSolution()) {
                if (node.nodeBelong && count < quota) {
                    chosen[count++] = node.name;
                }
            }
            if (count != quota) {
                throw new IllegalStateException("Insufficient eligible customers in live solution");
            }
        }
        elapsedNanos += System.nanoTime() - start;
        if (Replay.tracing()) {
            System.out.printf("selector\t%d\t%s\t%d\t%s\t%s\t%s%n",
                    Replay.iteration, name.label(), quota, valid ? "ok" : "completed",
                    ids(raw), ids(chosen));
        }
        return chosen;
    }

    private int[] run(Solution solution, int quota) {
        AppendixSelectors.Node[] nodes = snapshot(solution);
        rng.resetWork(Math.max(1024, 64L * nodes.length + 4L * quota));
        Runnable step = rng::spend;
        try {
            return switch (name) {
                case SEED -> AppendixSelectors.seed(neighbors, quota, nodes, rng, step);
                case PFD -> AppendixSelectors.pfd(neighbors, quota, nodes, rng, step);
                case DDD -> AppendixSelectors.ddd(distances, quota, nodes, rng, step);
                case EN -> AppendixSelectors.en(distances, quota, nodes, rng, step);
                default -> throw new IllegalStateException("Baseline does not use a selector");
            };
        } catch (IndexOutOfBoundsException | WorkLimit anomaly) {
            return null;
        }
    }

    private static AppendixSelectors.Node[] snapshot(Solution solution) {
        Node[] live = solution.getSolution();
        AppendixSelectors.Node[] nodes = new AppendixSelectors.Node[live.length + 1];
        nodes[0] = new AppendixSelectors.Node(0, solution.getDepot().demand);
        for (Node node : live) {
            AppendixSelectors.Node copy = new AppendixSelectors.Node(node.name, node.demand);
            copy.nodeBelong = node.nodeBelong;
            nodes[node.name] = copy;
        }
        for (int i = 0; i < solution.numRoutes; i++) {
            Node depot = solution.routes[i].first;
            AppendixSelectors.Node previous = new AppendixSelectors.Node(0, depot.demand);
            AppendixSelectors.Node first = previous;
            for (Node node = depot.next; node != depot; node = node.next) {
                previous.next = nodes[node.name];
                nodes[node.name].prev = previous;
                previous = nodes[node.name];
            }
            previous.next = first;
            first.prev = previous;
        }
        return nodes;
    }

    private static boolean valid(int[] selected, Node[] live, int quota) {
        if (selected == null || selected.length != quota) {
            return false;
        }
        boolean[] seen = new boolean[live.length + 1];
        for (int id : selected) {
            if (id < 1 || id > live.length || seen[id] || !live[id - 1].nodeBelong) {
                return false;
            }
            seen[id] = true;
        }
        return true;
    }

    private static String ids(int[] selected) {
        StringJoiner joined = new StringJoiner(",");
        if (selected != null) {
            for (int id : selected) {
                joined.add(Integer.toString(id));
            }
        }
        return joined.toString();
    }

    public long fallbackCount() {
        return fallbackCount;
    }

    public long elapsedNanos() {
        return elapsedNanos;
    }

    private static final class SelectorRandom extends Random {
        private long remaining;

        void resetWork(long work) {
            remaining = work;
        }

        void spend() {
            if (remaining == 0) {
                throw new WorkLimit();
            }
            remaining--;
        }

        SelectorRandom(long seed) {
            super(seed);
        }

        @Override public int nextInt(int origin, int bound) {
            spend();
            int value = super.nextInt(origin, bound);
            if (Replay.tracing()) {
                System.out.printf("selector_rng\t%d\tindex\t%d\t%d\t%d%n",
                        Replay.iteration, origin, bound, value);
            }
            return value;
        }

        @Override public float nextFloat() {
            spend();
            float value = super.nextFloat();
            if (Replay.tracing()) {
                System.out.printf("selector_rng\t%d\tfloat\t-\t-\t%08x%n",
                        Replay.iteration, Float.floatToRawIntBits(value));
            }
            return value;
        }

        @Override public double nextDouble() {
            spend();
            double value = super.nextDouble();
            if (Replay.tracing()) {
                System.out.printf("selector_rng\t%d\tdouble\t-\t-\t%016x%n",
                        Replay.iteration, Double.doubleToRawLongBits(value));
            }
            return value;
        }
    }
}
