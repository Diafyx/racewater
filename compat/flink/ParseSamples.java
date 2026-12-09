// Parses each SQL file named on the command line with the SQL parser of the
// Apache Flink planner on the class path. It follows ParserImpl.parse of
// Flink 2.3 for the default SQL dialect and stops before the statement is
// converted to an operation, the step that needs the tables to exist.
//
// The flink-syntax CI job runs it on compat/syntax/*.sql with the jars of the
// Flink image that compat/flink/compose.yaml pins:
//
//   java -cp "$FLINK/opt/flink-table-planner_2.12-<version>.jar:$FLINK/lib/*" \
//       compat/flink/ParseSamples.java compat/syntax/*.sql

import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;

import org.apache.calcite.config.Lex;
import org.apache.calcite.sql.SqlNode;
import org.apache.calcite.sql.parser.SqlParser;
import org.apache.calcite.sql.validate.SqlConformance;
import org.apache.flink.sql.parser.validate.FlinkSqlConformance;
import org.apache.flink.table.planner.delegation.FlinkSqlParserFactories;
import org.apache.flink.table.planner.parse.CalciteParser;
import org.apache.flink.table.planner.parse.ExtendedParser;

public final class ParseSamples {

    private ParseSamples() {}

    public static void main(String[] args) throws Exception {
        if (args.length == 0) {
            System.err.println("usage: ParseSamples FILE...");
            System.exit(2);
        }
        // The parser settings of PlannerContext.getSqlParserConfig for the
        // default dialect.
        SqlConformance conformance = FlinkSqlConformance.DEFAULT;
        CalciteParser parser =
                new CalciteParser(
                        SqlParser.config()
                                .withParserFactory(FlinkSqlParserFactories.create(conformance))
                                .withConformance(conformance)
                                .withLex(Lex.JAVA)
                                .withIdentifierMaxLength(256));
        int failed = 0;
        for (String file : args) {
            String problem = check(parser, Files.readString(Path.of(file)));
            if (problem == null) {
                System.out.println("ok      " + file);
            } else {
                failed++;
                System.out.println("FAILED  " + file);
                System.out.println("        " + problem.replace("\n", "\n        "));
            }
        }
        if (failed > 0) {
            System.out.println(failed + " of " + args.length + " files do not parse");
            System.exit(1);
        }
        System.out.println("all " + args.length + " files parse");
    }

    /** Returns null if Flink parses the text as one statement, or else why not. */
    private static String check(CalciteParser parser, String sql) {
        try {
            // ParserImpl.parse first tries the statements that Flink parses
            // without Calcite, such as SET key = value.
            if (ExtendedParser.INSTANCE.parse(sql).isPresent()) {
                return null;
            }
            List<SqlNode> statements = parser.parseSqlList(sql).getList();
            if (statements.size() != 1) {
                return "only single statement supported, found " + statements.size();
            }
            return null;
        } catch (RuntimeException e) {
            return e.getMessage();
        }
    }
}
