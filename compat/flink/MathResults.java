// Prints what Java's Math gives for Flink's floating point math functions,
// on many inputs, as exact bits. It uses only the JDK.
//
// Flink 2.3.1 computes SIN, EXP, POWER and the other functions of
// compat/math/README.md with java.lang.Math, whose results may differ from
// other math libraries in the last bit. The java-math CI job runs this
// program with the Java of the Flink image and compares its output with
// compat/math/java17.txt; a racewater test computes every line again and
// compares the bits.
//
//   java compat/flink/MathResults.java > compat/math/java17.txt
//
// Each output line is the function, the input bits and the result bits, in
// hexadecimal, for example `SIN 3ff0000000000000 3feaed548f090cee`. A
// function of two operands has two inputs, in the order SQL writes them:
// `POWER x y`, `ATAN2 y x`, `LOG base x`. Each function computes what
// Flink's code computes: SQRT(x) is Math.pow(x, 0.5), LOG2(x) is
// Math.log(x) / Math.log(2), COT(x) is 1.0 / Math.tan(x).
//
// The inputs are the edge values below, then values from a splitmix64
// generator with a fixed seed, so the output is the same on every run.

import java.util.ArrayList;
import java.util.List;
import java.util.function.DoubleBinaryOperator;
import java.util.function.DoubleUnaryOperator;

public final class MathResults {

    private static final long SEED = 0x5241434557415445L;

    // Random inputs per function of one operand, and pairs per function of
    // two operands.
    private static final int RANDOM_INPUTS = 1500;

    private static final double[] EDGES = {
        0.0, -0.0, Double.NaN, Double.POSITIVE_INFINITY, Double.NEGATIVE_INFINITY,
        Double.MIN_VALUE, -Double.MIN_VALUE, Double.MIN_NORMAL, -Double.MIN_NORMAL,
        Double.MAX_VALUE, -Double.MAX_VALUE,
        1.0, -1.0, 2.0, -2.0, 0.5, -0.5, 3.0, -3.0, 10.0, -10.0, 100.0, 1000.0,
        0.1, -0.1, 0.25, 0.75, 1.5, 2.5, 1e-8, 1e-300, -1e-300, 1e8, 1e15, 1e16,
        1e22, 1e300, -1e300, 4503599627370496.0, 9007199254740992.0,
        Math.nextUp(1.0), Math.nextDown(1.0), Math.nextUp(-1.0), Math.nextDown(-1.0),
        Math.PI, -Math.PI, Math.PI / 2, -Math.PI / 2, Math.PI / 4, 2 * Math.PI, Math.E,
        709.782712893384, 709.79, 710.0, -708.39, -745.1332191019411, -746.0,
        22.0, -22.0, 0.6931471805599453, 1e-5, 64.0, 1024.0, 1e6, 123456.789,
    };

    // The edge values that are also paired with each other for the functions
    // of two operands.
    private static final double[] PAIR_EDGES = {
        0.0, -0.0, Double.NaN, Double.POSITIVE_INFINITY, Double.NEGATIVE_INFINITY,
        Double.MIN_VALUE, Double.MAX_VALUE, -Double.MAX_VALUE,
        1.0, -1.0, 2.0, -2.0, 0.5, -0.5, 3.0, -3.0, 10.0, 0.1, 1.5, -1.5, 1e-300,
        1e300, Math.nextUp(1.0), Math.nextDown(1.0), Math.PI, Math.E, 1024.0, -1075.0,
    };

    private static long state = SEED;

    private MathResults() {}

    private static long next() {
        state += 0x9e3779b97f4a7c15L;
        long z = state;
        z = (z ^ (z >>> 30)) * 0xbf58476d1ce4e5b9L;
        z = (z ^ (z >>> 27)) * 0x94d049bb133111ebL;
        return z ^ (z >>> 31);
    }

    // A uniform value in [0, 1).
    private static double unit() {
        return (next() >>> 11) * 0x1.0p-53;
    }

    // A random value of one of several kinds, by `kind`.
    private static double random(int kind) {
        switch (kind % 6) {
            case 0:
                // Any bits: every magnitude, subnormals, sometimes NaN.
                return Double.longBitsToDouble(next());
            case 1:
                return 2 * unit() - 1;
            case 2:
                return 20 * unit() - 10;
            case 3:
                return 1600 * unit() - 800;
            case 4:
                {
                    // A magnitude from 2^-64 to 2^64, either sign.
                    int exponent = (int) (next() >>> 57) - 64;
                    double value = Math.scalb(1 + unit(), exponent);
                    return (next() & 1) == 0 ? value : -value;
                }
            default:
                // A small integer or half.
                return ((next() >>> 54) - 512) / 2.0;
        }
    }

    private static String hex(double value) {
        return String.format("%016x", Double.doubleToRawLongBits(value));
    }

    private static List<Double> unaryInputs() {
        List<Double> inputs = new ArrayList<>();
        for (double edge : EDGES) {
            inputs.add(edge);
        }
        for (int i = 0; i < RANDOM_INPUTS; i++) {
            inputs.add(random(i));
        }
        return inputs;
    }

    private static List<double[]> binaryInputs() {
        List<double[]> inputs = new ArrayList<>();
        for (double x : PAIR_EDGES) {
            for (double y : PAIR_EDGES) {
                inputs.add(new double[] {x, y});
            }
        }
        for (int i = 0; i < RANDOM_INPUTS; i++) {
            inputs.add(new double[] {random(i), random(i / 6 + 1)});
        }
        return inputs;
    }

    private static void unary(StringBuilder out, String name, DoubleUnaryOperator function) {
        for (double x : unaryInputs()) {
            out.append(name).append(' ').append(hex(x)).append(' ');
            out.append(hex(function.applyAsDouble(x))).append('\n');
        }
    }

    private static void binary(StringBuilder out, String name, DoubleBinaryOperator function) {
        for (double[] pair : binaryInputs()) {
            out.append(name).append(' ').append(hex(pair[0])).append(' ').append(hex(pair[1]));
            out.append(' ').append(hex(function.applyAsDouble(pair[0], pair[1]))).append('\n');
        }
    }

    public static void main(String[] args) {
        StringBuilder out = new StringBuilder();
        binary(out, "POWER", (x, y) -> Math.pow(x, y));
        unary(out, "SQRT", x -> Math.pow(x, 0.5));
        unary(out, "EXP", x -> Math.exp(x));
        unary(out, "LN", x -> Math.log(x));
        unary(out, "LOG10", x -> Math.log10(x));
        unary(out, "LOG2", x -> Math.log(x) / Math.log(2));
        binary(out, "LOG", (base, x) -> Math.log(x) / Math.log(base));
        unary(out, "SIN", x -> Math.sin(x));
        unary(out, "COS", x -> Math.cos(x));
        unary(out, "TAN", x -> Math.tan(x));
        unary(out, "COT", x -> 1.0d / Math.tan(x));
        unary(out, "ASIN", x -> Math.asin(x));
        unary(out, "ACOS", x -> Math.acos(x));
        unary(out, "ATAN", x -> Math.atan(x));
        binary(out, "ATAN2", (y, x) -> Math.atan2(y, x));
        unary(out, "SINH", x -> Math.sinh(x));
        unary(out, "COSH", x -> Math.cosh(x));
        unary(out, "TANH", x -> Math.tanh(x));
        unary(out, "DEGREES", x -> Math.toDegrees(x));
        unary(out, "RADIANS", x -> Math.toRadians(x));
        System.out.print(out);
    }
}
