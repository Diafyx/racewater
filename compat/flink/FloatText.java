// Prints Float.toString and Double.toString for each value in
// compat/floats/values.txt, which is the text Flink's print sink writes for
// FLOAT and DOUBLE values. It uses only the JDK.
//
// The java-floats CI job runs it with Java 17, the Java of the Flink 2.3.1
// image, and compares the output with compat/floats/java17.txt:
//
//   java compat/flink/FloatText.java compat/floats/values.txt
//
// Each output line is the input line followed by a space and the text, for
// example `d 3ff0000000000000 1.0`. Comment lines (`#`) and blank lines are
// skipped.

import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;

public final class FloatText {

    private FloatText() {}

    public static void main(String[] args) throws Exception {
        if (args.length != 1) {
            System.err.println("usage: FloatText VALUES");
            System.exit(2);
        }
        List<String> lines = Files.readAllLines(Path.of(args[0]));
        StringBuilder out = new StringBuilder();
        for (String line : lines) {
            if (line.isEmpty() || line.startsWith("#")) {
                continue;
            }
            String[] parts = line.split(" ");
            if (parts.length != 2) {
                throw new IllegalArgumentException("not `f HEX` or `d HEX`: " + line);
            }
            String text;
            if (parts[0].equals("f") && parts[1].length() == 8) {
                text = Float.toString(Float.intBitsToFloat(Integer.parseUnsignedInt(parts[1], 16)));
            } else if (parts[0].equals("d") && parts[1].length() == 16) {
                text = Double.toString(Double.longBitsToDouble(Long.parseUnsignedLong(parts[1], 16)));
            } else {
                throw new IllegalArgumentException("not `f HEX` or `d HEX`: " + line);
            }
            out.append(line).append(' ').append(text).append('\n');
        }
        System.out.print(out);
    }
}
