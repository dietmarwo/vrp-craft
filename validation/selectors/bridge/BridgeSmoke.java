import Data.Instance;
import SearchMethod.InputParameters;
import Solution.Node;
import Solution.Route;
import Solution.Solution;
import java.io.OutputStream;
import java.io.PrintStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.StringJoiner;

/** Export the real upstream route and instance feature views to the appendix replay adapter. */
final class BridgeSmoke {
    public static void main(String[] args) throws Exception {
        InputParameters input = new InputParameters();
        PrintStream stdout = System.out;
        try (PrintStream muted = new PrintStream(OutputStream.nullOutputStream())) {
            System.setOut(muted);
            input.readingInput(new String[]{"-file", args[0]});
        } finally {
            System.setOut(stdout);
        }
        Instance instance = new Instance(input);
        Solution solution = new Solution(instance, input.getConfig());
        List<String> routes = Files.readAllLines(Path.of(args[1]));
        solution.numRoutes = routes.size();
        for (int i = 0; i < routes.size(); i++) {
            for (String id : routes.get(i).split(",")) {
                Node node = solution.getSolution()[Integer.parseInt(id) - 1];
                if (node.nodeBelong) {
                    throw new IllegalStateException("Duplicate customer " + id);
                }
                solution.f += solution.getRoutes()[i].addNodeEndRoute(node);
            }
        }
        if (solution.checking("appendix bridge input", true, true)) {
            throw new IllegalStateException("Upstream solution failed its consistency check");
        }

        String snapshot = snapshot(instance, solution);
        List<String> cases = new ArrayList<>();
        cases.add("java_bridge_seed\tseed\t3\t200\tdraws:d:0.75,i:3\t" + snapshot);
        for (String selector : List.of("pfd", "ddd", "en")) {
            cases.add("java_bridge_" + selector + "\t" + selector + "\t3\t200\tseed:1234\t" + snapshot);
        }
        if (args.length == 3 && args[2].equals("--fixtures")) {
            System.out.println(SelectorReplay.HEADER);
            cases.forEach(System.out::println);
        } else {
            for (String fixture : cases) {
                System.out.println(SelectorReplay.replay(fixture));
            }
        }
        if (!snapshot.equals(snapshot(instance, solution))) {
            throw new IllegalStateException("Selector replay changed the upstream solution");
        }
    }

    private static String snapshot(Instance instance, Solution solution) {
        if (instance.getDepot() != 0) {
            throw new IllegalArgumentException("Expected depot 0");
        }
        StringJoiner distances = new StringJoiner(";");
        StringJoiner knn = new StringJoiner(";");
        StringJoiner routes = new StringJoiner(";");
        StringJoiner demands = new StringJoiner(",");
        List<String> ineligible = new ArrayList<>();
        for (int id = 0; id < instance.getSize(); id++) {
            Node node = id == 0 ? solution.getDepot() : solution.getSolution()[id - 1];
            if (node.name != id) {
                throw new IllegalStateException("Broken solution ID map at " + id);
            }
            demands.add(Integer.toString(node.demand));
            // Global depot eligibility in the paper view starts true.
            if (id > 0 && !node.nodeBelong) {
                ineligible.add(Integer.toString(id));
            }
            StringJoiner row = new StringJoiner(",");
            for (int other = 0; other < instance.getSize(); other++) {
                row.add(Float.toString((float) instance.dist(id, other)));
            }
            distances.add(row.toString());
            StringJoiner neighbors = new StringJoiner(",").setEmptyValue("-");
            for (int neighbor : instance.getKnn()[id]) {
                neighbors.add(Integer.toString(neighbor));
            }
            knn.add(neighbors.toString());
        }
        for (int i = 0; i < solution.numRoutes; i++) {
            Route route = solution.getRoutes()[i];
            StringJoiner ids = new StringJoiner(",").setEmptyValue("-");
            for (Node node = route.first.next; node != route.first; node = node.next) {
                ids.add(Integer.toString(node.name));
            }
            routes.add(ids.toString());
        }
        return String.join("\t", distances.toString(), knn.toString(), routes.toString(),
                demands.toString(), ineligible.isEmpty() ? "-" : String.join(",", ineligible));
    }
}
