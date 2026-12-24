import java.util.Locale;
import java.util.stream.Collectors;

/**
 * Prints what Java's String.toUpperCase() and String.toLowerCase() give for
 * every Unicode code point, with the JVM's default locale, as Flink's UPPER
 * and LOWER call them for text that is not all ASCII.
 *
 * <p>The first lines are comments: the default locale and the Java feature
 * version. Then comes one line for each code point that either method
 * changes, in order: the code point, its upper case and its lower case, each
 * as hexadecimal code points joined by a dot, such as {@code 00DF 0053.0053
 * 00DF}. Surrogate code points are left out, since a string of valid UTF-8
 * cannot hold them alone.
 *
 * <p>The java-strings CI job runs this with the Java of the pinned Flink image
 * and compares the output with crates/functions/src/string/java17.txt.
 */
public final class CaseMappingResults {
    private CaseMappingResults() {}

    public static void main(String[] args) {
        StringBuilder out = new StringBuilder();
        out.append("# locale: ").append(Locale.getDefault().toLanguageTag()).append('\n');
        out.append("# java: ").append(Runtime.version().feature()).append('\n');
        for (int cp = 0; cp <= Character.MAX_CODE_POINT; cp++) {
            if (cp >= Character.MIN_SURROGATE && cp <= Character.MAX_SURROGATE) {
                continue;
            }
            String s = new String(Character.toChars(cp));
            String upper = s.toUpperCase();
            String lower = s.toLowerCase();
            if (!upper.equals(s) || !lower.equals(s)) {
                out.append(hex(cp))
                        .append(' ')
                        .append(codePoints(upper))
                        .append(' ')
                        .append(codePoints(lower))
                        .append('\n');
            }
        }
        System.out.print(out);
        System.out.flush();
    }

    private static String hex(int cp) {
        return String.format(Locale.ROOT, "%04X", cp);
    }

    private static String codePoints(String s) {
        return s.codePoints().mapToObj(CaseMappingResults::hex).collect(Collectors.joining("."));
    }
}
