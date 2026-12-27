# Changelog

## 0.1.0 (2026-12-27)


### Features

* **cli:** add racewater check, which reports the statements it cannot read ([#48](https://github.com/Diafyx/racewater/issues/48)) ([fed879b](https://github.com/Diafyx/racewater/commit/fed879b88bf1ebb0ade4eca5aad62ab0d1bdb1d1)), closes [#44](https://github.com/Diafyx/racewater/issues/44)
* **connectors:** generate datagen rows and format print rows as Flink does ([#46](https://github.com/Diafyx/racewater/issues/46)) ([91ae95b](https://github.com/Diafyx/racewater/commit/91ae95b4a9f07f78a06f90dbac2aeb21abd99b1f)), closes [#42](https://github.com/Diafyx/racewater/issues/42)
* **functions:** evaluate filters and projections exactly as Flink does ([#55](https://github.com/Diafyx/racewater/issues/55)) ([2913329](https://github.com/Diafyx/racewater/commit/291332935b0656ff60b05d18a1b703a1f08e5afd)), closes [#29](https://github.com/Diafyx/racewater/issues/29)
* **functions:** evaluate Flink's conditional and comparison functions ([#69](https://github.com/Diafyx/racewater/issues/69)) ([a6a6843](https://github.com/Diafyx/racewater/commit/a6a68434b1bc426d9a98028ea4ca71eb0f55ca45)), closes [#57](https://github.com/Diafyx/racewater/issues/57)
* **functions:** evaluate Flink's core string functions ([#71](https://github.com/Diafyx/racewater/issues/71)) ([45215f8](https://github.com/Diafyx/racewater/commit/45215f8ca2151280c694634d996df31442c48644)), closes [#59](https://github.com/Diafyx/racewater/issues/59)
* **functions:** evaluate Flink's hashing and encoding functions ([#70](https://github.com/Diafyx/racewater/issues/70)) ([ad7e6dd](https://github.com/Diafyx/racewater/commit/ad7e6ddb554ae03d6a7455c461e16386a077056d)), closes [#61](https://github.com/Diafyx/racewater/issues/61)
* **planner:** add the physical plan that the planner builds and the runtime runs ([#63](https://github.com/Diafyx/racewater/issues/63)) ([582bd30](https://github.com/Diafyx/racewater/commit/582bd308bc2298067ae01ce6c90ed148289f6647)), closes [#52](https://github.com/Diafyx/racewater/issues/52)
* **planner:** turn INSERT statements into plans and reject the rest with a reason ([#66](https://github.com/Diafyx/racewater/issues/66)) ([a285c63](https://github.com/Diafyx/racewater/commit/a285c631bb4789da74fee01d2c3f1e6cda7645c5)), closes [#30](https://github.com/Diafyx/racewater/issues/30)
* **runtime:** run a plan's operators as async tasks in one process ([#65](https://github.com/Diafyx/racewater/issues/65)) ([afcfe24](https://github.com/Diafyx/racewater/commit/afcfe24945e6a144acdf12f861693d31de99de18)), closes [#53](https://github.com/Diafyx/racewater/issues/53)
* **sql:** add the racewater-sql crate and parse the v0.1.0 statements ([#40](https://github.com/Diafyx/racewater/issues/40)) ([145303d](https://github.com/Diafyx/racewater/commit/145303d6b2dfd2e01c90ee0916d0c61f2d0c1326)), closes [#26](https://github.com/Diafyx/racewater/issues/26)
* **sql:** map the v0.1.0 types to Arrow and keep tables in a catalog ([#47](https://github.com/Diafyx/racewater/issues/47)) ([9aa2c66](https://github.com/Diafyx/racewater/commit/9aa2c668ab0995662a751f8af2dc288718c062de)), closes [#28](https://github.com/Diafyx/racewater/issues/28)
* **sql:** parse the special syntax of Flink's built-in functions ([#64](https://github.com/Diafyx/racewater/issues/64)) ([3592a3a](https://github.com/Diafyx/racewater/commit/3592a3a8ea758d128157bc4b2a729694a6809b7d)), closes [#54](https://github.com/Diafyx/racewater/issues/54)
