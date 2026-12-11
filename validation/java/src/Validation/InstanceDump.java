package Validation;

import Data.Instance;
import java.util.Locale;
import java.util.StringJoiner;

/** Prints the stored f32 matrix and ordered KNN rows using internal IDs. */
public final class InstanceDump {
    private InstanceDump() {}

    public static void main(String[] args) {
        Instance instance = new Instance(Baseline.parameters(args));
        for (int row = 0; row < instance.getSize(); row++) {
            StringJoiner distances = new StringJoiner(",");
            for (int column = 0; column < instance.getSize(); column++) {
                int bits = Float.floatToRawIntBits((float) instance.dist(row, column));
                distances.add(String.format(Locale.ROOT, "%08x", bits));
            }
            StringJoiner neighbors = new StringJoiner(",");
            for (int id : instance.getKnn()[row]) {
                neighbors.add(Integer.toString(id));
            }
            System.out.printf("dist\t%d\t%s%nknn\t%d\t%s%n", row, distances, row, neighbors);
        }
    }
}
