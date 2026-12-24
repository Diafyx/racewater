import java.io.IOException;
import java.io.PrintStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Paths;
import java.util.ArrayList;
import java.util.List;
import java.util.regex.Matcher;
import java.util.regex.Pattern;
import java.util.regex.PatternSyntaxException;

/**
 * Prints what Java's regular expressions give for each probe of a file, as
 * Flink's pattern functions call them.
 *
 * <p>Each probe line holds a pattern and a string, each in double quotes with
 * the escapes {@code \\}, {@code \"}, {@code \n}, {@code \r}, {@code \t} and
 * {@code \}{@code uXXXX}, such as {@code "a\\d+" "xa12"}. Blank lines and
 * lines that start with {@code #} are skipped.
 *
 * <p>The first line of the output is a comment with the Java feature version.
 * Then comes, for each probe, its line as written, {@code  -> } and either
 * {@code invalid}, when {@code Pattern.compile} throws, or whether
 * {@code Matcher.matches()} is true, followed by each match that
 * {@code Matcher.find()} gives one after the other, as
 * {@code [start,end;g1start,g1end;...]} in UTF-16 units, with {@code -} for
 * a group that did not take part.
 *
 * <p>The java-strings CI job runs this with the Java of the pinned Flink image
 * on crates/functions/src/pattern/probes.txt and compares the output with
 * crates/functions/src/pattern/java17-regex.txt.
 */
public final class RegexResults {
    private RegexResults() {}

    public static void main(String[] args) throws IOException {
        PrintStream out = new PrintStream(System.out, false, StandardCharsets.UTF_8);
        out.print("# java: " + Runtime.version().feature() + "\n");
        for (String line : Files.readAllLines(Paths.get(args[0]), StandardCharsets.UTF_8)) {
            if (line.isEmpty() || line.startsWith("#")) {
                continue;
            }
            List<String> fields = fields(line);
            out.print(line + " -> " + result(fields.get(0), fields.get(1)) + "\n");
        }
        out.flush();
    }

    private static String result(String regex, String input) {
        Pattern pattern;
        try {
            pattern = Pattern.compile(regex);
        } catch (PatternSyntaxException e) {
            return "invalid";
        }
        StringBuilder result = new StringBuilder();
        result.append(pattern.matcher(input).matches());
        Matcher matcher = pattern.matcher(input);
        while (matcher.find()) {
            result.append(" [").append(matcher.start()).append(',').append(matcher.end());
            for (int group = 1; group <= matcher.groupCount(); group++) {
                if (matcher.start(group) < 0) {
                    result.append(";-");
                } else {
                    result.append(';').append(matcher.start(group));
                    result.append(',').append(matcher.end(group));
                }
            }
            result.append(']');
        }
        return result.toString();
    }

    /** The quoted fields of a probe line. */
    private static List<String> fields(String line) {
        List<String> fields = new ArrayList<>();
        int i = 0;
        while (i < line.length()) {
            char c = line.charAt(i);
            if (c == ' ') {
                i++;
                continue;
            }
            if (c != '"') {
                throw new IllegalArgumentException("a field must be quoted: " + line);
            }
            StringBuilder field = new StringBuilder();
            i++;
            while (line.charAt(i) != '"') {
                char d = line.charAt(i);
                if (d == '\\') {
                    char e = line.charAt(i + 1);
                    i += 2;
                    switch (e) {
                        case 'n':
                            field.append('\n');
                            break;
                        case 'r':
                            field.append('\r');
                            break;
                        case 't':
                            field.append('\t');
                            break;
                        case 'u':
                            field.append((char) Integer.parseInt(line.substring(i, i + 4), 16));
                            i += 4;
                            break;
                        default:
                            field.append(e);
                    }
                } else {
                    field.append(d);
                    i++;
                }
            }
            fields.add(field.toString());
            i++;
        }
        if (fields.size() != 2) {
            throw new IllegalArgumentException("a probe has two fields: " + line);
        }
        return fields;
    }
}
