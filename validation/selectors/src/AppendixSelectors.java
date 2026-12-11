import java.util.Arrays;
import java.util.Comparator;
import java.util.PriorityQueue;
import java.util.Random;
import java.util.function.IntConsumer;

/** Figures 8 and 10–14 from arXiv:2602.23092v2, with replay work limits. */
final class AppendixSelectors {
    static final class Node {
        final int name;
        final float demand;
        Node next;
        Node prev;
        boolean nodeBelong = true;
        IntConsumer maskWrite = id -> {};

        Node(int name, float demand) {
            this.name = name;
            this.demand = demand;
        }

        void markSelected() {
            nodeBelong = false;
            maskWrite.accept(name);
        }
    }

    static int[] seed(int[][] nodesKnn, int numberSelect, Node[] solution,
                      Random rand, Runnable step) {
        int[] selectedNodes = new int[numberSelect];
        int instanceSize = nodesKnn.length;
        int countCandidates = 0;
        double a = rand.nextDouble();

        if (a > 0.5) {
            while (countCandidates < numberSelect) {
                step.run();
                double sizeString = Math.min(Math.max(1, instanceSize - 1),
                                             numberSelect - countCandidates);
                Node node = solution[rand.nextInt(1, instanceSize)];
                while (!node.nodeBelong) {
                    node = solution[rand.nextInt(1, instanceSize)];
                }
                Node initialNode = node;
                int contSizeString = 0;
                do {
                    contSizeString++;
                    node = node.next;
                    if (node.name == 0) {
                        node = node.next;
                    }
                    selectedNodes[countCandidates++] = node.name;
                    node.markSelected();
                } while (initialNode.name != node.name && contSizeString < sizeString);
            }
        } else {
            int randomNode = rand.nextInt(1, instanceSize);
            System.arraycopy(nodesKnn[randomNode], 0, selectedNodes, 0, numberSelect);
        }
        return selectedNodes;
    }

    static int[] pfd(int[][] nodesKnn, int numberSelect, Node[] nodes,
                     Random rand, Runnable step) {
        int[] selectedNodes = new int[numberSelect];
        int instanceSize = nodesKnn.length;
        int countCandidates = 0;
        float[] frequency = new float[instanceSize];
        Arrays.fill(frequency, 0.5f);

        while (countCandidates < numberSelect) {
            step.run();
            float luck = rand.nextFloat();
            if (luck > 0.8) {
                Node node = nodes[rand.nextInt(1, instanceSize)];
                while (!node.nodeBelong) {
                    node = nodes[rand.nextInt(1, instanceSize)];
                }
                Node initialNode = node;
                int sequenceLength = Math.min(instanceSize, numberSelect - countCandidates);
                int contSizeString = 0;
                do {
                    contSizeString++;
                    node = node.next;
                    if (node.name == 0) {
                        node = node.next;
                    }
                    if (countCandidates < numberSelect) {
                        selectedNodes[countCandidates++] = node.name;
                        node.markSelected();
                    }
                } while (initialNode.name != node.name && contSizeString < sequenceLength);
            } else {
                int randomNode = rand.nextInt(1, instanceSize);
                for (int i = 0; i < numberSelect && countCandidates < numberSelect; i++) {
                    int candidateNode = nodesKnn[randomNode][i];
                    if (nodes[candidateNode].nodeBelong) {
                        if (rand.nextFloat() < 1 / (frequency[candidateNode] + Math.exp(-i))) {
                            selectedNodes[countCandidates++] = candidateNode;
                            nodes[candidateNode].markSelected();
                            frequency[candidateNode] *= 0.95;
                        }
                    }
                }
            }
        }
        return selectedNodes;
    }

    private record WeightedNode(int nodeIndex, double priority) {}

    static int[] ddd(float[][] disMatrix, int numberSelect, Node[] nodes,
                     Random rand, Runnable step) {
        int[] selectedNodes = new int[numberSelect];
        int instanceSize = nodes.length;
        boolean[] selected = new boolean[instanceSize];
        selected[0] = true;
        int count = 0;
        float spiralRadius = 0.0f;
        float incrementRadius = 1.0f;
        PriorityQueue<WeightedNode> priorityQueue =
                new PriorityQueue<>(Comparator.comparingDouble(wn -> -wn.priority));

        Node startNode = nodes[rand.nextInt(1, instanceSize)];
        while (!startNode.nodeBelong) {
            startNode = nodes[rand.nextInt(1, instanceSize)];
        }
        while (count < numberSelect) {
            step.run();
            spiralRadius += incrementRadius;
            for (Node node : nodes) {
                if (node.nodeBelong && node.name != 0 && !selected[node.name]) {
                    float distance = disMatrix[startNode.name][node.name];
                    if (distance <= spiralRadius) {
                        float demand = node.demand;
                        float decayFactor = (float) Math.pow(0.9, spiralRadius);
                        float weightedPriority = (demand * decayFactor) / (distance + 1)
                                + rand.nextFloat();
                        priorityQueue.add(new WeightedNode(node.name, weightedPriority));
                    }
                }
            }
            while (!priorityQueue.isEmpty() && count < numberSelect) {
                WeightedNode wn = priorityQueue.poll();
                if (!selected[wn.nodeIndex]) {
                    selectedNodes[count++] = wn.nodeIndex;
                    selected[wn.nodeIndex] = true;
                    nodes[wn.nodeIndex].markSelected();
                }
            }
        }
        return selectedNodes;
    }

    static int[] en(float[][] disMatrix, int numberSelect, Node[] nodes,
                    Random rand, Runnable step) {
        int[] selectedNodes = new int[numberSelect];
        int instanceSize = nodes.length;
        boolean[] selected = new boolean[instanceSize];
        selected[0] = true;
        int count = 0;
        float circleRadius = 0.0f;
        float increaseFactor = 2.0f;

        Node startNode = nodes[rand.nextInt(1, instanceSize)];
        while (!startNode.nodeBelong) {
            startNode = nodes[rand.nextInt(1, instanceSize)];
        }
        while (count < numberSelect) {
            step.run();
            circleRadius += increaseFactor;
            for (Node node : nodes) {
                if (node.nodeBelong && node.name != 0 && !selected[node.name]) {
                    float distance = disMatrix[startNode.name][node.name];
                    if (distance <= circleRadius && count < numberSelect) {
                        selectedNodes[count++] = node.name;
                        selected[node.name] = true;
                        nodes[node.name].markSelected();
                    }
                }
            }
        }
        return selectedNodes;
    }
}
