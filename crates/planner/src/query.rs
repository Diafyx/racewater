//! `INSERT INTO sink SELECT ...`: the plan of one job.

use std::collections::{BTreeMap, HashSet};

use racewater_functions::{Columns, ExprKind, TypedExpr, bind, rules};
use racewater_plan::{Column, NodeId, NodeKind, Plan, PlanBuilder, ROW_KIND_COLUMN, RowSchema};
use racewater_sql::ast::{self, CreateTable, Expr, ObjectName, Select, SelectItem, TableRef};
use racewater_sql::catalog::{Catalog, TablePath};
use racewater_sql::types::SqlType;
use racewater_sql::{Error, Span};

use crate::connector::{self, TableDef};

/// Plans `INSERT` statements against the tables of a catalog.
pub(crate) struct Insert<'a> {
    catalog: &'a Catalog,
    created: &'a BTreeMap<(bool, TablePath), CreateTable>,
}

/// An item of a select list, typed.
struct Item {
    /// The name Calcite gives the column.
    name: String,
    /// Whether Calcite renamed it, because its name was taken already.
    renamed: bool,
    /// What it computes, from the columns of the query's input.
    expr: TypedExpr,
    /// Where it is written: the expression, or `*`.
    span: Span,
}

/// A query whose select list is typed, before its projection is added.
struct Selected {
    /// The node the select list reads: the source, a subquery's
    /// projection, or the filter of the `WHERE` condition.
    node: NodeId,
    /// The columns that node gives.
    schema: RowSchema,
    /// The select list.
    items: Vec<Item>,
    /// For each column of `schema`, whether it comes straight from a
    /// column of a source table (see `ColumnLookup::is_source_column`).
    source: Vec<bool>,
}

/// The node of a `FROM`, its columns, the name that qualifies them, and
/// for each column whether it comes straight from a column of a source
/// table.
type FromPart = (NodeId, RowSchema, Option<String>, Vec<bool>);

impl<'a> Insert<'a> {
    /// A planner of `INSERT`s that reads the tables of `catalog`, each
    /// created by its statement in `created`.
    pub(crate) fn new(
        catalog: &'a Catalog,
        created: &'a BTreeMap<(bool, TablePath), CreateTable>,
    ) -> Self {
        Self { catalog, created }
    }

    /// The plan of `insert`: its query, then the cast Flink adds to each
    /// column whose type differs from the sink column's, then the sink.
    ///
    /// As in Flink, the query is checked before the sink table.
    pub(crate) fn plan(&self, insert: &ast::Insert) -> Result<Plan, Error> {
        let mut builder = PlanBuilder::new();
        let selected = self.select(&insert.query, &mut builder)?;
        let def = self.table(&insert.table)?;
        let sink = connector::sink(def)?;
        let items = to_sink(selected.items, &def.schema()?, def, insert.query.span)?;
        let (project, schema) = project(&mut builder, selected.node, &selected.schema, items);
        let sink = builder.add_node(sink);
        builder.connect(project, sink, schema);
        // Every check of `build` is made above with the SQL's positions,
        // so a plan that fails it is a bug in the planner.
        let plan = builder.build();
        plan.map_err(|e| Error::not_supported(insert.span, e.to_string()))
    }

    /// The table `name` names, with its `CREATE TABLE`.
    fn table(&self, name: &ObjectName) -> Result<TableDef<'a>, Error> {
        let table = self.catalog.table(name)?;
        // The planner adds a table's statement whenever the catalog adds
        // the table.
        let create = &self.created[&(table.temporary, table.path.clone())];
        Ok(TableDef { table, create })
    }

    /// Adds the nodes of `select`'s `FROM` and `WHERE` and types its select
    /// list. As Calcite does, `FROM` is checked first, then `WHERE`, then
    /// the select list.
    fn select(&self, select: &Select, builder: &mut PlanBuilder) -> Result<Selected, Error> {
        let (mut node, schema, qualifier, source) = self.from(&select.from, builder)?;
        let columns = Columns::new(
            schema
                .columns
                .iter()
                .map(|c| (c.name.clone(), c.ty))
                .collect(),
        )
        .with_source_columns(source.clone());
        let columns = match qualifier {
            Some(qualifier) => columns.with_qualifier(qualifier),
            None => columns,
        };
        if let Some(condition) = &select.filter {
            let predicate = bind(condition, &columns)?;
            if predicate.data_type != SqlType::Boolean {
                return Err(Error::invalid(
                    condition.span(),
                    format!(
                        "the WHERE condition must be BOOLEAN, not {}",
                        predicate.data_type
                    ),
                ));
            }
            let filter = builder.add_node(NodeKind::Filter { predicate });
            builder.connect(node, filter, schema.clone());
            node = filter;
        }
        let items = items(&select.items, &columns, &schema)?;
        Ok(Selected {
            node,
            schema,
            items,
            source,
        })
    }

    /// Adds the nodes of a `FROM`, and gives the last one, its columns, the
    /// name that qualifies them and which of them come straight from a
    /// source table: every column of a table, and a subquery's column that
    /// is just such a column of its own input. Flink may fold any other
    /// column to a constant.
    fn from(&self, from: &TableRef, builder: &mut PlanBuilder) -> Result<FromPart, Error> {
        match from {
            TableRef::Table { name, alias, .. } => {
                let def = self.table(name)?;
                let source = connector::source(def)?;
                let schema = def.schema()?;
                let node = builder.add_node(source);
                let qualifier = alias.as_ref().or(name.parts.last());
                let marks = vec![true; schema.columns.len()];
                Ok((node, schema, qualifier.map(|q| q.value.clone()), marks))
            }
            TableRef::Subquery { query, alias, .. } => {
                let selected = self.select(query, builder)?;
                if let Some(item) = selected.items.iter().find(|item| item.renamed) {
                    return Err(Error::not_supported(
                        item.span,
                        format!(
                            "a subquery with two columns of one name: Calcite renames this one \
                             `{}`, and racewater does not follow that yet",
                            item.name
                        ),
                    ));
                }
                let marks = selected
                    .items
                    .iter()
                    .map(|item| matches!(item.expr.kind, ExprKind::Column(i) if selected.source[i]))
                    .collect();
                let (node, schema) =
                    project(builder, selected.node, &selected.schema, selected.items);
                Ok((node, schema, alias.as_ref().map(|a| a.value.clone()), marks))
            }
        }
    }
}

/// The select list, typed, with the names Calcite gives the columns: an
/// alias, the name of a column, or `EXPR$i` for the `i`th item. A name
/// that is taken already gets the first free number added: `a`, `a0`,
/// `a1`.
fn items(written: &[SelectItem], columns: &Columns, input: &RowSchema) -> Result<Vec<Item>, Error> {
    let mut used = HashSet::new();
    let mut items = Vec::with_capacity(written.len());
    for item in written {
        match item {
            SelectItem::Wildcard(span) => {
                for (index, column) in input.columns.iter().enumerate() {
                    let (name, renamed) = unique(column.name.clone(), &mut used);
                    items.push(Item {
                        name,
                        renamed,
                        expr: TypedExpr {
                            kind: ExprKind::Column(index),
                            data_type: column.ty,
                        },
                        span: *span,
                    });
                }
            }
            SelectItem::Expr { expr, alias } => {
                let typed = bind(expr, columns)?;
                let name = match (alias, expr) {
                    (Some(alias), _) => alias.value.clone(),
                    (None, Expr::Column(name)) => name
                        .parts
                        .last()
                        .map(|p| p.value.clone())
                        .unwrap_or_default(),
                    (None, _) => format!("EXPR${}", items.len()),
                };
                if name == ROW_KIND_COLUMN {
                    return Err(Error::not_supported(
                        alias.as_ref().map_or(expr.span(), |a| a.span),
                        format!(
                            "a column named `{ROW_KIND_COLUMN}`: racewater keeps that name \
                             for the kind of each row"
                        ),
                    ));
                }
                let (name, renamed) = unique(name, &mut used);
                items.push(Item {
                    name,
                    renamed,
                    expr: typed,
                    span: expr.span(),
                });
            }
        }
    }
    Ok(items)
}

/// `name`, or `name` with the first number that makes it unique, as
/// Calcite's `SqlValidatorUtil.uniquify` does, and whether it was renamed.
fn unique(name: String, used: &mut HashSet<String>) -> (String, bool) {
    if used.insert(name.clone()) {
        return (name, false);
    }
    let mut attempt = 0_u32;
    loop {
        let candidate = format!("{name}{attempt}");
        if used.insert(candidate.clone()) {
            return (candidate, true);
        }
        attempt += 1;
    }
}

/// Adds the projection of `items` after `input`, which gives `schema`, and
/// gives the projection and its columns.
fn project(
    builder: &mut PlanBuilder,
    input: NodeId,
    schema: &RowSchema,
    items: Vec<Item>,
) -> (NodeId, RowSchema) {
    let output = RowSchema::new(
        items
            .iter()
            .map(|item| {
                Column::new(
                    item.name.clone(),
                    item.expr.data_type,
                    nullable(&item.expr, schema),
                )
            })
            .collect(),
    );
    let columns = items
        .into_iter()
        .map(|item| (item.name, item.expr))
        .collect();
    let node = builder.add_node(NodeKind::Project { columns });
    builder.connect(input, node, schema.clone());
    (node, output)
}

/// Whether `expr` can be `NULL`, as far as the planner knows: a column as
/// its input says, a literal other than `NULL` never, and anything else
/// maybe. A DECIMAL result can be `NULL` on overflow even when no operand
/// is, so an expression is never taken to be `NOT NULL` from its operands.
fn nullable(expr: &TypedExpr, input: &RowSchema) -> bool {
    match &expr.kind {
        ExprKind::Column(index) => input.columns.get(*index).is_none_or(|c| c.nullable),
        ExprKind::Literal(Some(_)) => false,
        _ => true,
    }
}

/// The select list with the casts Flink adds where a column's type differs
/// from its sink column's (`DynamicSinkUtils.validateSchemaAndApplyImplicitCast`).
/// Flink compares by position, and ignores `NOT NULL` of the sink here.
fn to_sink(
    items: Vec<Item>,
    sink: &RowSchema,
    def: TableDef<'_>,
    query: Span,
) -> Result<Vec<Item>, Error> {
    let path = &def.table.path;
    if items.len() != sink.columns.len() {
        return Err(Error::invalid(
            query,
            format!(
                "the sink table {path} has {} columns, and the query gives {}",
                sink.columns.len(),
                items.len()
            ),
        ));
    }
    items
        .into_iter()
        .zip(&sink.columns)
        .map(|(item, column)| {
            let (from, to) = (item.expr.data_type, column.ty);
            if from == to {
                return Ok(item);
            }
            match implicit_cast(from, to) {
                Cast::Added => {
                    rules::cast_type(from, to, item.span)?;
                    let expr = TypedExpr {
                        kind: ExprKind::Cast(Box::new(item.expr)),
                        data_type: to,
                    };
                    Ok(Item { expr, ..item })
                }
                Cast::NotChecked => Err(Error::not_supported(
                    item.span,
                    format!(
                        "{from} into the sink column `{}` of {to}: whether Flink cuts or pads \
                         the string there is not checked yet",
                        column.name
                    ),
                )),
                Cast::Rejected => Err(Error::invalid(
                    item.span,
                    format!(
                        "the sink column `{}` of the table {path} is {to}, and Flink does not \
                         cast {from} to it",
                        column.name
                    ),
                )),
            }
        })
        .collect()
}

/// What Flink does with a query column of one type and a sink column of
/// another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cast {
    /// It adds a `CAST` to the sink column's type.
    Added,
    /// It adds a `CAST` that may cut or pad a string, which racewater does
    /// not follow yet.
    NotChecked,
    /// It rejects the `INSERT`.
    Rejected,
}

/// The implicit casts of Flink's `LogicalTypeCasts` between two different
/// types of v0.1.0: integers to wider integers, every number but DOUBLE to
/// FLOAT, every number to DOUBLE and DECIMAL, CHAR to CHAR, and CHAR and
/// VARCHAR to VARCHAR.
fn implicit_cast(from: SqlType, to: SqlType) -> Cast {
    let width = |t: SqlType| match t {
        SqlType::TinyInt => 1,
        SqlType::SmallInt => 2,
        SqlType::Int => 3,
        SqlType::BigInt => 4,
        _ => 0,
    };
    let integer = width(from) > 0;
    let numeric = integer
        || matches!(
            from,
            SqlType::Float | SqlType::Double | SqlType::Decimal { .. }
        );
    let added = match (from, to) {
        (_, SqlType::TinyInt | SqlType::SmallInt | SqlType::Int | SqlType::BigInt) => {
            integer && width(from) <= width(to)
        }
        (_, SqlType::Float) => integer || matches!(from, SqlType::Decimal { .. }),
        (_, SqlType::Double | SqlType::Decimal { .. }) => numeric,
        (SqlType::Char(n) | SqlType::Varchar(n), SqlType::Varchar(m)) if n <= m => true,
        (SqlType::Char(_), SqlType::Char(_))
        | (SqlType::Char(_) | SqlType::Varchar(_), SqlType::Varchar(_)) => {
            return Cast::NotChecked;
        }
        _ => false,
    };
    if added { Cast::Added } else { Cast::Rejected }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use racewater_sql::types::{MAX_LENGTH, SqlType};

    use super::{Cast, implicit_cast, unique};

    #[test]
    fn taken_names_get_the_first_free_number() {
        let mut used = HashSet::new();
        let names: Vec<String> = ["a", "a", "a", "a0", "b"]
            .into_iter()
            .map(|n| unique(n.to_owned(), &mut used).0)
            .collect();
        assert_eq!(names, ["a", "a0", "a1", "a00", "b"]);
        assert_eq!(unique("c".to_owned(), &mut used), ("c".to_owned(), false));
        assert_eq!(unique("c".to_owned(), &mut used), ("c0".to_owned(), true));
    }

    #[test]
    fn implicit_casts_follow_flinks_table() {
        use SqlType::{
            BigInt, Boolean, Char, Decimal, Double, Float, Int, SmallInt, TinyInt, Varchar,
        };
        let dec = Decimal {
            precision: 10,
            scale: 2,
        };
        let added = [
            (TinyInt, SmallInt),
            (SmallInt, Int),
            (TinyInt, BigInt),
            (Int, BigInt),
            (BigInt, Float),
            (dec, Float),
            (Float, Double),
            (dec, Double),
            (Int, dec),
            (Double, dec),
            (
                Decimal {
                    precision: 5,
                    scale: 1,
                },
                dec,
            ),
            (Char(3), Varchar(3)),
            (Varchar(3), Varchar(MAX_LENGTH)),
        ];
        for (from, to) in added {
            assert_eq!(implicit_cast(from, to), Cast::Added, "{from} to {to}");
        }
        let not_checked = [
            (Char(3), Char(5)),
            (Char(5), Varchar(3)),
            (Varchar(MAX_LENGTH), Varchar(3)),
        ];
        for (from, to) in not_checked {
            assert_eq!(implicit_cast(from, to), Cast::NotChecked, "{from} to {to}");
        }
        let rejected = [
            (Int, Boolean),
            (Boolean, Int),
            (BigInt, Int),
            (Float, Int),
            (dec, BigInt),
            (Double, Float),
            (Varchar(3), Char(3)),
            (Int, Varchar(MAX_LENGTH)),
            (Varchar(3), Double),
            (Boolean, Varchar(MAX_LENGTH)),
        ];
        for (from, to) in rejected {
            assert_eq!(implicit_cast(from, to), Cast::Rejected, "{from} to {to}");
        }
    }
}
