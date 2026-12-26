//! The text of a plan, as `EXPLAIN` gives it.

use std::collections::BTreeMap;
use std::fmt::{self, Write as _};

use crate::plan::{NodeKind, Plan};

/// One node per line, in topological order, each line ending with a new
/// line:
///
/// ```text
/// #0 Source datagen default_catalog.default_database.orders [id INT NOT NULL, price DECIMAL(10, 2)] {number-of-rows=10}
/// #1 Filter ($1 > 10) <- #0
/// #2 Project [id = $0, double_price = ($1 * 2)] <- #1
/// #3 Sink print default_catalog.default_database.out [id INT, double_price DECIMAL(21, 2)] <- #2
/// ```
///
/// Options are shown in braces, sorted by key, when there are any.
/// Expressions have the text of [`TypedExpr`](racewater_functions::TypedExpr)'s
/// `Display`, which reads column `i` of the input as `$i`. `<-` lists the
/// nodes the node reads from.
impl fmt::Display for Plan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for &id in self.topological_order() {
            let node = &self.nodes()[id.index()];
            write!(f, "{id} {}", node.kind.name())?;
            match &node.kind {
                NodeKind::Source {
                    table,
                    connector,
                    options,
                    schema,
                }
                | NodeKind::Sink {
                    table,
                    connector,
                    options,
                    schema,
                } => {
                    write!(f, " {connector} {table} {schema}")?;
                    write_options(f, options)?;
                }
                NodeKind::Filter { predicate } => write!(f, " {predicate}")?,
                NodeKind::Project { columns } => {
                    f.write_str(" [")?;
                    for (i, (name, expr)) in columns.iter().enumerate() {
                        if i > 0 {
                            f.write_str(", ")?;
                        }
                        write!(f, "{name} = {expr}")?;
                    }
                    f.write_str("]")?;
                }
            }
            for (i, edge) in self.inputs(id).enumerate() {
                f.write_str(if i == 0 { " <- " } else { ", " })?;
                write!(f, "{}", edge.from)?;
            }
            f.write_char('\n')?;
        }
        Ok(())
    }
}

fn write_options(f: &mut fmt::Formatter<'_>, options: &BTreeMap<String, String>) -> fmt::Result {
    for (i, (key, value)) in options.iter().enumerate() {
        f.write_str(if i == 0 { " {" } else { ", " })?;
        write!(f, "{key}={value}")?;
    }
    if !options.is_empty() {
        f.write_char('}')?;
    }
    Ok(())
}
