import java.util.Scanner;
import Data.Instance;
import Improvement.FeasibilityPhase;
import Improvement.IntraLocalSearch;
import Improvement.LocalSearch;
import SearchMethod.Config;
import SearchMethod.InputParameters;
import Solution.Solution;
import Solution.Route;
import Solution.Node;

public class PhaseReplay {
    public static void main(String[] args) {
        InputParameters input = new InputParameters();
        input.readingInput(new String[] { "-file", args[0], "-varphi", args[1], "-rounded", args[2] });
        Config config = input.getConfig();
        Instance instance = new Instance(input);
        Scanner in = new Scanner(System.in);
        while (in.hasNextLine()) {
            String[] fields = in.nextLine().split(" ");
            String[] routes = fields[2].split(";", -1);
            Solution solution = new Solution(instance, config);
            solution.numRoutes = routes.length;
            for (int i = 0; i < routes.length; i++) {
                Route route = solution.routes[i];
                if (!routes[i].isEmpty()) {
                    for (String id : routes[i].split(",")) {
                        solution.f += route.addNodeEndRoute(
                            solution.getSolution()[Integer.parseInt(id) - 1]);
                    }
                }
                route.modified = true;
                route.first.modified = fields[1].charAt(instance.getSize() + i) == '1';
            }
            for (Node node : solution.getSolution()) {
                node.modified = fields[1].charAt(node.name) == '1';
            }
            IntraLocalSearch intra = new IntraLocalSearch(instance, config);
            if (fields[0].equals("R")) {
                new FeasibilityPhase(instance, config, intra).makeFeasible(solution);
            } else {
                new LocalSearch(instance, config, intra).localSearch(solution, true);
            }
            StringBuilder result = new StringBuilder("result\t");
            result.append(solution.f).append('\t');
            for (int i = 0; i < solution.numRoutes; i++) {
                if (i > 0) result.append(';');
                Node depot = solution.routes[i].first;
                for (Node node = depot.next; node != depot; node = node.next) {
                    if (node != depot.next) result.append(',');
                    result.append(node.name);
                }
            }
            System.out.println(result);
        }
    }
}
