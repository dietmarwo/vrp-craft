import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.Random;
import java.util.stream.IntStream;

final class SelectorReplay {
    static final String HEADER =
            "case\tselector\tquota\twork_limit\trandom\tdistances\tknn\troutes\tdemands\tineligible";

    private static final class WorkLimit extends RuntimeException {}

    private static final class ReplayRandom extends Random {
        private final Runnable step;
        private final String[] script;
        private final List<String> draws = new ArrayList<>();
        private int cursor;

        ReplayRandom(String specification, Runnable step) {
            super(specification.startsWith("seed:") ? Long.parseLong(specification.substring(5)) : 0);
            if (!specification.startsWith("seed:") && !specification.startsWith("draws:")) {
                throw new IllegalArgumentException("Expected seed: or draws: for random");
            }
            script = specification.startsWith("draws:") ? specification.substring(6).split(",") : null;
            this.step = step;
        }

        private String token(String kind) {
            if (cursor >= script.length || !script[cursor].startsWith(kind + ":")) {
                throw new IllegalStateException("Expected scripted " + kind + " at draw " + cursor);
            }
            return script[cursor++].substring(2);
        }

        @Override public int nextInt(int origin, int bound) {
            step.run();
            if (origin >= bound) {
                draws.add("\"i:" + origin + ":" + bound + ":error\"");
                return super.nextInt(origin, bound);
            }
            int value = script == null ? super.nextInt(origin, bound) : Integer.parseInt(token("i"));
            if (value < origin || value >= bound) {
                throw new IllegalStateException("Scripted integer is outside its bounds");
            }
            draws.add("\"i:" + origin + ":" + bound + ":" + value + "\"");
            return value;
        }

        @Override public float nextFloat() {
            step.run();
            float value = script == null ? super.nextFloat() : Float.parseFloat(token("f"));
            if (!(0 <= value && value < 1)) {
                throw new IllegalStateException("Scripted float is outside [0,1)");
            }
            draws.add("\"f:" + Float.toHexString(value) + "\"");
            return value;
        }

        @Override public double nextDouble() {
            step.run();
            double value = script == null ? super.nextDouble() : Double.parseDouble(token("d"));
            if (!(0 <= value && value < 1)) {
                throw new IllegalStateException("Scripted double is outside [0,1)");
            }
            draws.add("\"d:" + Double.toHexString(value) + "\"");
            return value;
        }
    }

    private static int[] ids(String field) {
        return field.equals("-") ? new int[0]
                : Arrays.stream(field.split(",")).mapToInt(Integer::parseInt).toArray();
    }

    private static float[] values(String field) {
        String[] parts = field.split(",");
        float[] result = new float[parts.length];
        for (int i = 0; i < parts.length; i++) {
            result[i] = Float.parseFloat(parts[i]);
        }
        return result;
    }

    private static AppendixSelectors.Node[] nodes(float[] demands, String routes) {
        AppendixSelectors.Node[] nodes = new AppendixSelectors.Node[demands.length];
        boolean[] linked = new boolean[demands.length];
        for (int i = 0; i < nodes.length; i++) {
            nodes[i] = new AppendixSelectors.Node(i, demands[i]);
        }
        for (String route : routes.split(";")) {
            var sentinel = new AppendixSelectors.Node(0, demands[0]);
            var tail = sentinel;
            for (int id : ids(route)) {
                if (id <= 0 || id >= nodes.length || linked[id]) {
                    throw new IllegalArgumentException("Invalid route customer " + id);
                }
                tail.next = nodes[id];
                nodes[id].prev = tail;
                tail = nodes[id];
                linked[id] = true;
            }
            tail.next = sentinel;
            sentinel.prev = tail;
        }
        for (int id = 1; id < nodes.length; id++) {
            if (!linked[id]) {
                throw new IllegalArgumentException("Missing route customer " + id);
            }
        }
        return nodes;
    }

    private static int[][] knn(String field, float[][] distances) {
        if (field.equals("auto")) {
            int[][] rows = new int[distances.length][];
            for (int id = 0; id < rows.length; id++) {
                final int anchor = id;
                rows[id] = IntStream.range(0, rows.length)
                        .filter(neighbor -> neighbor != anchor)
                        .boxed()
                        .sorted((a, b) -> {
                            float left = distances[anchor][a];
                            float right = distances[anchor][b];
                            return left < right ? -1 : left > right ? 1 : 0;
                        })
                        .mapToInt(Integer::intValue)
                        .limit(100)
                        .toArray();
            }
            return rows;
        }
        return Arrays.stream(field.split(";")).map(SelectorReplay::ids).toArray(int[][]::new);
    }

    static String replay(String line) {
        String[] parts = line.split("\t", -1);
        if (parts.length != 10 || !parts[0].matches("[a-z0-9_-]+")) {
            throw new IllegalArgumentException("Invalid fixture row: " + line);
        }
        int quota = Integer.parseInt(parts[2]);
        int limit = Integer.parseInt(parts[3]);
        float[][] distances = Arrays.stream(parts[5].split(";"))
                .map(SelectorReplay::values).toArray(float[][]::new);
        int[][] knn = knn(parts[6], distances);
        var nodes = nodes(values(parts[8]), parts[7]);
        if (distances.length != nodes.length || knn.length != nodes.length
                || Arrays.stream(distances).anyMatch(row -> row.length != nodes.length)) {
            throw new IllegalArgumentException("Fixture dimensions do not match node count");
        }
        for (int id : ids(parts[9])) {
            nodes[id].nodeBelong = false;
        }
        boolean[] before = mask(nodes);
        List<Integer> maskWrites = new ArrayList<>();
        for (var node : nodes) {
            node.maskWrite = maskWrites::add;
        }
        int[] work = {0};
        Runnable step = () -> {
            if (work[0] >= limit) {
                throw new WorkLimit();
            }
            work[0]++;
        };
        var rand = new ReplayRandom(parts[4], step);
        int[] order = null;
        String status = "sequence";
        List<String> anomalies = new ArrayList<>();
        String exception = null;
        try {
            order = switch (parts[1]) {
                case "seed" -> AppendixSelectors.seed(knn, quota, nodes, rand, step);
                case "pfd" -> AppendixSelectors.pfd(knn, quota, nodes, rand, step);
                case "ddd" -> AppendixSelectors.ddd(distances, quota, nodes, rand, step);
                case "en" -> AppendixSelectors.en(distances, quota, nodes, rand, step);
                default -> throw new IllegalStateException("Unknown selector " + parts[1]);
            };
            boolean[] seen = new boolean[nodes.length];
            for (int id : order) {
                if (id < 0 || id >= nodes.length) {
                    anomalies.add("\"out_of_range:" + id + "\"");
                    continue;
                }
                if (id == 0) {
                    anomalies.add("\"depot\"");
                }
                if (!before[id]) {
                    anomalies.add("\"ineligible:" + id + "\"");
                }
                if (seen[id]) {
                    anomalies.add("\"duplicate:" + id + "\"");
                }
                seen[id] = true;
            }
            if (!anomalies.isEmpty()) {
                status = "invalid_output";
            }
        } catch (WorkLimit exhausted) {
            status = "work_limit";
        } catch (IndexOutOfBoundsException | IllegalArgumentException | NegativeArraySizeException failure) {
            status = "exception";
            exception = failure.getClass().getSimpleName();
        }
        if (rand.script != null && !parts[4].equals("draws:") && rand.cursor != rand.script.length) {
            throw new IllegalStateException("Unused scripted draws in fixture " + parts[0]);
        }
        return "{\"case\":\"" + parts[0] + "\",\"selector\":\"" + parts[1] + "\",\"status\":\""
                + status + "\",\"order\":" + Arrays.toString(order)
                + ",\"mask_before\":" + Arrays.toString(before)
                + ",\"mask_after\":" + Arrays.toString(mask(nodes))
                + ",\"mask_writes\":" + maskWrites
                + ",\"draws\":[" + String.join(",", rand.draws) + "]"
                + ",\"work\":" + work[0]
                + ",\"anomalies\":[" + String.join(",", anomalies) + "]"
                + ",\"exception\":" + (exception == null ? "null" : "\"" + exception + "\"") + "}";
    }

    private static boolean[] mask(AppendixSelectors.Node[] nodes) {
        boolean[] result = new boolean[nodes.length];
        for (int id = 0; id < nodes.length; id++) {
            result[id] = nodes[id].nodeBelong;
        }
        return result;
    }

    public static void main(String[] args) throws Exception {
        if (args.length != 1) {
            throw new IllegalArgumentException("Usage: SelectorReplay <fixture.tsv>");
        }
        List<String> lines = Files.readAllLines(Path.of(args[0]));
        if (lines.isEmpty() || !lines.getFirst().equals(HEADER)) {
            throw new IllegalArgumentException("Invalid selector fixture header");
        }
        for (String line : lines.subList(1, lines.size())) {
            if (!line.isBlank() && !line.startsWith("#")) {
                System.out.println(replay(line));
            }
        }
    }
}
