# racewater

The `racewater` command line: a stream processing engine written in Rust that
aims to run existing [Apache Flink](https://flink.apache.org/) SQL jobs
unchanged, without a JVM.

> [!WARNING]
> racewater is at a very early stage. Nothing runs yet. Do not use it for real
> work.

racewater targets Flink 2.3 SQL. For every query it gets, it either produces
the same results Flink would produce, or rejects the query before any data is
read and says which part it does not support.

## Install

```sh
cargo install racewater --locked
```

Each [GitHub Release](https://github.com/Diafyx/racewater/releases) also has
the command line built for Linux, macOS and Windows.

## Learn more

- [The project README](https://github.com/Diafyx/racewater#readme): the goal,
  the compatibility promise and the roadmap
- [The design](https://github.com/Diafyx/racewater/blob/main/docs/DESIGN.md)
- [How to contribute](https://github.com/Diafyx/racewater/blob/main/CONTRIBUTING.md)

## License

Licensed under the Apache License, Version 2.0: see `LICENSE`. Copyright The
racewater Authors; see `NOTICE`.

Apache, Apache Flink and Flink are either registered trademarks or trademarks
of The Apache Software Foundation in the United States and/or other countries.
No endorsement by The Apache Software Foundation is implied by the use of these
marks. racewater is not an Apache project.
