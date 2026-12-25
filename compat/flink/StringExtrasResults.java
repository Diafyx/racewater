import java.io.IOException;
import java.net.URL;
import java.net.URLDecoder;
import java.net.URLEncoder;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Paths;
import java.util.Arrays;
import java.util.Formatter;
import java.util.List;
import java.util.Locale;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/**
 * Prints what Java gives for the calls in a samples file, the way Flink 2.3.1
 * calls Java for PRINTF, PARSE_URL, URL_ENCODE, URL_DECODE and IS_DECIMAL.
 *
 * <p>The only argument is the samples file,
 * crates/functions/src/string_extras/java_samples.txt, whose format its first
 * lines describe. The output starts with a comment line with the Java feature
 * version, then has one line for each call: {@code null}, {@code s:text} or
 * {@code b:true} / {@code b:false}, with a backslash as {@code \\} and every
 * character outside printable ASCII as {@code \\uXXXX}, so the output is
 * ASCII whatever the JVM's default charset is.
 *
 * <p>Each call does what Flink's code does around Java's classes:
 *
 * <ul>
 *   <li>PRINTF: a {@code Formatter} with {@code Locale.US}; any failure gives
 *       null, and a string argument is an object whose {@code toString} is the
 *       text, as Flink passes its internal string values (PrintfFunction).
 *   <li>PARSE_URL: {@code new URL(url)}, then the getter of the part, or the
 *       value of a query key found with {@code (&|^)key=([^&]*)}; a URL that
 *       Java cannot read gives null (SqlFunctionUtils.parseUrl).
 *   <li>URL_ENCODE and URL_DECODE: {@code URLEncoder.encode} and
 *       {@code URLDecoder.decode} with UTF-8; a failure of the decoder gives
 *       null (UrlEncodeFunction, UrlDecodeFunction).
 *   <li>IS_DECIMAL: {@code Integer.parseInt}, {@code Long.parseLong} or
 *       {@code Double.parseDouble} reads the text (SqlFunctionUtils.isDecimal).
 * </ul>
 *
 * <p>The java-strings CI job runs this with the Java of the pinned Flink image
 * and compares the output with crates/functions/src/string_extras/java17.txt.
 */
public final class StringExtrasResults {
    private StringExtrasResults() {}

    /** A string value whose text is its toString, as Flink's own string values are. */
    private static final class Text {
        private final String text;

        Text(String text) {
            this.text = text;
        }

        @Override
        public String toString() {
            return text;
        }
    }

    public static void main(String[] args) throws IOException {
        List<String> lines = Files.readAllLines(Paths.get(args[0]), StandardCharsets.US_ASCII);
        StringBuilder out = new StringBuilder();
        out.append("# java: ").append(Runtime.version().feature()).append('\n');
        for (String line : lines) {
            if (line.isEmpty() || line.startsWith("#")) {
                continue;
            }
            String[] fields = line.split("\t", -1);
            Object[] values = new Object[fields.length - 1];
            for (int i = 1; i < fields.length; i++) {
                values[i - 1] = value(fields[i]);
            }
            out.append(result(call(fields[0], values))).append('\n');
        }
        System.out.print(out);
        System.out.flush();
    }

    private static Object call(String function, Object[] args) {
        switch (function) {
            case "PRINTF":
                return printf((String) args[0], Arrays.copyOfRange(args, 1, args.length));
            case "PARSE_URL":
                return parseUrl((String) args[0], (String) args[1], args.length > 2 ? (String) args[2] : null);
            case "URL_ENCODE":
                return URLEncoder.encode((String) args[0], StandardCharsets.UTF_8);
            case "URL_DECODE":
                try {
                    return URLDecoder.decode((String) args[0], StandardCharsets.UTF_8);
                } catch (RuntimeException e) {
                    return null;
                }
            case "IS_DECIMAL":
                return isDecimal((String) args[0]);
            default:
                throw new IllegalArgumentException("unknown function " + function);
        }
    }

    private static String printf(String format, Object[] args) {
        Object[] objects = new Object[args.length];
        for (int i = 0; i < args.length; i++) {
            objects[i] = args[i] instanceof String ? new Text((String) args[i]) : args[i];
        }
        StringBuilder text = new StringBuilder();
        try (Formatter formatter = new Formatter(text, Locale.US)) {
            formatter.format(format, objects);
        } catch (Throwable t) {
            return null;
        }
        return text.toString();
    }

    @SuppressWarnings("deprecation")
    private static String parseUrl(String spec, String part, String key) {
        if (key != null && !"QUERY".equals(part)) {
            return null;
        }
        URL url;
        try {
            url = new URL(spec);
        } catch (Exception e) {
            return null;
        }
        String value;
        switch (part) {
            case "HOST":
                value = url.getHost();
                break;
            case "PATH":
                value = url.getPath();
                break;
            case "QUERY":
                value = url.getQuery();
                break;
            case "REF":
                value = url.getRef();
                break;
            case "PROTOCOL":
                value = url.getProtocol();
                break;
            case "FILE":
                value = url.getFile();
                break;
            case "AUTHORITY":
                value = url.getAuthority();
                break;
            case "USERINFO":
                value = url.getUserInfo();
                break;
            default:
                return null;
        }
        if (key == null || value == null) {
            return value;
        }
        Matcher m = Pattern.compile("(&|^)" + Pattern.quote(key) + "=([^&]*)").matcher(value);
        return m.find() ? m.group(2) : null;
    }

    private static boolean isDecimal(String s) {
        if (s.isEmpty()) {
            return false;
        }
        try {
            Integer.parseInt(s);
            return true;
        } catch (NumberFormatException e) {
            // try the next parser
        }
        try {
            Long.parseLong(s);
            return true;
        } catch (NumberFormatException e) {
            // try the next parser
        }
        try {
            Double.parseDouble(s);
            return true;
        } catch (NumberFormatException e) {
            return false;
        }
    }

    private static Object value(String field) {
        int colon = field.indexOf(':');
        String tag = field.substring(0, colon);
        String rest = field.substring(colon + 1);
        switch (tag) {
            case "null":
                return null;
            case "s":
                return unescape(rest);
            case "i":
                return Integer.valueOf(rest);
            case "l":
                return Long.valueOf(rest);
            case "t":
                return Byte.valueOf(rest);
            case "h":
                return Short.valueOf(rest);
            case "b":
                return Boolean.valueOf(rest);
            default:
                throw new IllegalArgumentException("unknown value " + field);
        }
    }

    private static String unescape(String text) {
        StringBuilder out = new StringBuilder();
        for (int i = 0; i < text.length(); i++) {
            char c = text.charAt(i);
            if (c != '\\') {
                out.append(c);
            } else if (text.charAt(i + 1) == '\\') {
                out.append('\\');
                i += 1;
            } else {
                out.append((char) Integer.parseInt(text.substring(i + 2, i + 6), 16));
                i += 5;
            }
        }
        return out.toString();
    }

    private static String result(Object value) {
        if (value == null) {
            return "null";
        }
        if (value instanceof Boolean) {
            return "b:" + value;
        }
        StringBuilder out = new StringBuilder("s:");
        String text = (String) value;
        for (int i = 0; i < text.length(); i++) {
            char c = text.charAt(i);
            if (c == '\\') {
                out.append("\\\\");
            } else if (c >= 0x20 && c < 0x7f) {
                out.append(c);
            } else {
                out.append(String.format(Locale.ROOT, "\\u%04X", (int) c));
            }
        }
        return out.toString();
    }
}
