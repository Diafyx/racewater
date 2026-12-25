# Math function results

Flink 2.3.1 computes `EXP`, `LN`, `LOG10`, `LOG2`, `LOG`, `POWER`, `SQRT`,
`SIN`, `COS`, `TAN`, `COT`, `ASIN`, `ACOS`, `ATAN`, `ATAN2`, `SINH`, `COSH`,
`TANH`, `DEGREES` and `RADIANS` with `java.lang.Math` on DOUBLE values. Java's
Math may give other results than other math libraries in the last bit, and
on x86-64 the JVM replaces some of its methods with its own code. racewater
supports a function only if its results match Java's bit for bit.

| Functions | Java 17 | racewater | Supported |
| --- | --- | --- | --- |
| `SINH`, `COSH`, `TANH`, `ATAN2` | fdlibm | fdlibm's code, written again in Rust (`crates/functions/src/math/fdlibm.rs`) | yes |
| `ASIN`, `ACOS`, `ATAN` | fdlibm | the `libm` crate | yes |
| `SQRT`, `DEGREES`, `RADIANS` | `Math.pow(x, 0.5)`, a multiplication | IEEE square root, a multiplication | yes |
| `POWER`, `EXP`, `LN`, `LOG`, `LOG10`, `LOG2`, `SIN`, `COS`, `TAN`, `COT` | the JVM's own code | the `libm` crate | no: other last bits on some inputs |

```text
compat/math/
  java17.txt  what the Java of the Flink image gives, made by CI, never by hand
```

Each line of `java17.txt` is the function, its inputs and the result, each
as the 16 hexadecimal digits of the DOUBLE's bits:

```text
SIN 3ff0000000000000 3feaed548f090cee
POWER 4000000000000000 4008000000000000 4020000000000000
```

A function of two operands has its inputs in the order SQL writes them:
`POWER x y`, `ATAN2 y x`, `LOG base x`. Each line computes what Flink's code
computes: `SQRT(x)` is `Math.pow(x, 0.5)`, `LOG2(x)` is
`Math.log(x) / Math.log(2)` and `COT(x)` is `1.0 / Math.tan(x)`.

- The `java-math` CI job runs `compat/flink/MathResults.java` with the Java
  of the pinned Flink image, and fails if the output differs from
  `java17.txt`. It uploads the output as the `java-math` artifact.
- The test `results_match_java_or_are_not_supported` in
  `crates/functions/src/math/tests.rs` computes every line with racewater.
  Every function in `JAVA_CHECKED` (`crates/functions/src/math.rs`) must give
  the same bits on every line; NaN matches any NaN, since NaN always prints
  as `NaN`. A function with a different result leaves `JAVA_CHECKED`, and
  racewater rejects it at planning time.

The inputs are edge values (zeros, NaN, the infinities, the smallest and
largest values, values near the limits of `EXP`) and values from a seeded
splitmix64 generator: any bits, ranges around zero, magnitudes from 2^-64
to 2^64, and small integers and halves.

## Changing the inputs

After a change to `MathResults.java`, the `java-math` job fails, because
`java17.txt` is out of date: commit the `java17.txt` of its `java-math`
artifact, and check which functions still match.
