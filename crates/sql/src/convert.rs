//! Converts sqlparser's syntax tree into racewater's (ADR 0007).
//!
//! Every sqlparser node is taken apart with all of its fields named, so a
//! field that racewater does not support must be checked here, and a new
//! field in a sqlparser upgrade does not compile until it is.

use sqlparser::ast as sp;
use sqlparser::ast::Spanned;

use sqlparser::tokenizer::Token;

use crate::ast::{
    BinaryOp, ColumnDef, CreateTable, DataType, Expr, Ident, Insert, Literal, ObjectName, Select,
    SelectItem, Set, Statement, TableOption, TableRef, TrimSide, Truth, UnaryOp, When,
};
use crate::dialect::SYMMETRIC;
use crate::error::Error;
use crate::span::Span;
use crate::tokens::Tokens;

type Result<T> = std::result::Result<T, Error>;

/// The span of a sqlparser node, or `fallback` if sqlparser has none.
fn span_of(node: &impl Spanned, fallback: Span) -> Span {
    Span::from_sqlparser(node.span()).unwrap_or(fallback)
}

/// Fails with `what` at `node` if `unsupported` holds.
fn reject(unsupported: bool, node: &impl Spanned, fallback: Span, what: &str) -> Result<()> {
    if unsupported {
        Err(Error::not_supported(span_of(node, fallback), what))
    } else {
        Ok(())
    }
}

/// Converts one statement that sqlparser read. `span` is the statement's.
pub(crate) fn statement(statement: &sp::Statement, span: Span, t: &Tokens) -> Result<Statement> {
    match statement {
        sp::Statement::CreateTable(create) => {
            create_table(create, span).map(Statement::CreateTable)
        }
        sp::Statement::Insert(insert) => self::insert(insert, span, t).map(Statement::Insert),
        sp::Statement::Set(set) => self::set(set, span).map(Statement::Set),
        other => Err(Error::not_supported(
            span,
            format!("this statement: {}", first_words(&other.to_string())),
        )),
    }
}

/// The start of a statement's text, enough to name it in an error.
fn first_words(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().take(3).collect();
    let mut start = words.join(" ");
    if text.split_whitespace().count() > 3 {
        start.push_str(" ...");
    }
    start
}

/// The span of a name; `Ident` carries its own.
fn ident_span(ident: &sp::Ident, fallback: Span) -> Span {
    Span::from_sqlparser(ident.span).unwrap_or(fallback)
}

fn ident(ident: &sp::Ident, fallback: Span) -> Result<Ident> {
    let span = ident_span(ident, fallback);
    match ident.quote_style {
        None | Some('`') => Ok(Ident {
            value: ident.value.clone(),
            quoted: ident.quote_style.is_some(),
            span,
        }),
        Some(_) => Err(Error::not_supported(span, format!("the name {ident}"))),
    }
}

fn object_name(name: &sp::ObjectName, fallback: Span) -> Result<ObjectName> {
    let span = span_of(name, fallback);
    let parts = name
        .0
        .iter()
        .map(|part| match part {
            sp::ObjectNamePart::Identifier(i) => ident(i, span),
            other @ sp::ObjectNamePart::Function(_) => {
                Err(Error::not_supported(span, format!("the name {other}")))
            }
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(ObjectName { parts, span })
}

/// A key in single quotes, as in `WITH` options and `SET`. sqlparser reads
/// it as a name quoted with `'`.
fn quoted_key(key: &sp::ObjectName, fallback: Span) -> Result<String> {
    match key.0.as_slice() {
        [sp::ObjectNamePart::Identifier(part)] if part.quote_style == Some('\'') => {
            Ok(part.value.clone())
        }
        _ => Err(Error::not_supported(
            span_of(key, fallback),
            format!("the key {key}: Flink option keys are strings in single quotes"),
        )),
    }
}

fn string_value(value: &sp::Expr, fallback: Span) -> Result<String> {
    match value {
        sp::Expr::Value(sp::ValueWithSpan {
            value: sp::Value::SingleQuotedString(s),
            ..
        }) => Ok(s.clone()),
        other => Err(Error::not_supported(
            span_of(other, fallback),
            format!("the value {other}: Flink option values are strings in single quotes"),
        )),
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "it names every field of sqlparser's CreateTable"
)]
fn create_table(create: &sp::CreateTable, span: Span) -> Result<CreateTable> {
    let sp::CreateTable {
        or_replace,
        temporary,
        external,
        dynamic,
        global,
        if_not_exists,
        transient,
        volatile,
        iceberg,
        name,
        columns,
        constraints,
        hive_distribution,
        hive_formats,
        file_format,
        location,
        query,
        like,
        clone,
        version,
        comment,
        on_commit,
        on_cluster,
        primary_key,
        order_by,
        partition_by,
        cluster_by,
        clustered_by,
        inherits,
        partition_of,
        for_values,
        copy_grants,
        enable_schema_evolution,
        change_tracking,
        data_retention_time_in_days,
        max_data_extension_time_in_days,
        default_ddl_collation,
        with_aggregation_policy,
        with_row_access_policy,
        with_tags,
        external_volume,
        base_location,
        catalog,
        catalog_sync,
        storage_serialization_policy,
        table_options,
        target_lag,
        warehouse,
        refresh_mode,
        initialize,
        require_user,
        unlogged,
        snapshot,
        sqlite_table_options,
        with_storage_lifecycle_policy,
        with_connection,
        diststyle,
        distkey,
        sortkey,
        backup,
        multiset,
        fallback,
        with_data,
    } = create;
    let other = *or_replace
        || *external
        || *dynamic
        || global.is_some()
        || *transient
        || *volatile
        || *iceberg
        || hive_formats.is_some()
        || file_format.is_some()
        || location.is_some()
        || clone.is_some()
        || version.is_some()
        || comment.is_some()
        || on_commit.is_some()
        || on_cluster.is_some()
        || primary_key.is_some()
        || order_by.is_some()
        || cluster_by.is_some()
        || clustered_by.is_some()
        || inherits.is_some()
        || partition_of.is_some()
        || for_values.is_some()
        || *copy_grants
        || enable_schema_evolution.is_some()
        || change_tracking.is_some()
        || data_retention_time_in_days.is_some()
        || max_data_extension_time_in_days.is_some()
        || default_ddl_collation.is_some()
        || with_aggregation_policy.is_some()
        || with_row_access_policy.is_some()
        || with_tags.is_some()
        || external_volume.is_some()
        || base_location.is_some()
        || catalog.is_some()
        || catalog_sync.is_some()
        || storage_serialization_policy.is_some()
        || target_lag.is_some()
        || warehouse.is_some()
        || refresh_mode.is_some()
        || initialize.is_some()
        || *require_user
        || *unlogged
        || *snapshot
        || sqlite_table_options != &sp::SqliteTableOptions::default()
        || with_storage_lifecycle_policy.is_some()
        || with_connection.is_some()
        || diststyle.is_some()
        || distkey.is_some()
        || sortkey.is_some()
        || backup.is_some()
        || multiset.is_some()
        || fallback.is_some()
        || with_data.is_some();
    reject(other, create, span, "this form of CREATE TABLE")?;
    reject(query.is_some(), create, span, "CREATE TABLE ... AS SELECT")?;
    reject(like.is_some(), create, span, "CREATE TABLE ... LIKE")?;
    if let Some(constraint) = constraints.first() {
        return Err(Error::not_supported(
            span_of(constraint, span),
            format!("the constraint {constraint}"),
        ));
    }
    // Flink's PARTITIONED BY is Hive's, which sqlparser keeps apart.
    match hive_distribution {
        sp::HiveDistributionStyle::NONE => {}
        sp::HiveDistributionStyle::PARTITIONED { .. } => {
            return Err(Error::not_supported(span, "PARTITIONED BY"));
        }
        sp::HiveDistributionStyle::SKEWED { .. } => {
            return Err(Error::not_supported(span, "SKEWED BY"));
        }
    }
    reject(partition_by.is_some(), create, span, "PARTITION BY")?;
    let options = match table_options {
        sp::CreateTableOptions::None => Vec::new(),
        sp::CreateTableOptions::With(options) => options
            .iter()
            .map(|option| table_option(option, span))
            .collect::<Result<_>>()?,
        other => {
            return Err(Error::not_supported(
                span,
                format!("the table options {other}: Flink uses WITH ('key' = 'value')"),
            ));
        }
    };
    Ok(CreateTable {
        temporary: *temporary,
        if_not_exists: *if_not_exists,
        name: object_name(name, span)?,
        columns: columns
            .iter()
            .map(|column| column_def(column, span))
            .collect::<Result<_>>()?,
        options,
        span,
    })
}

fn table_option(option: &sp::SqlOption, fallback: Span) -> Result<TableOption> {
    match option {
        sp::SqlOption::KeyValue { key, value } => Ok(TableOption {
            key: quoted_key(key, fallback)?,
            value: string_value(value, fallback)?,
            span: span_of(option, fallback),
        }),
        other => Err(Error::not_supported(
            span_of(other, fallback),
            format!("the option {other}"),
        )),
    }
}

fn column_def(column: &sp::ColumnDef, fallback: Span) -> Result<ColumnDef> {
    let sp::ColumnDef {
        name,
        data_type: written,
        options,
    } = column;
    let span = span_of(column, fallback);
    let mut not_null = false;
    for option in options {
        match option {
            sp::ColumnOptionDef {
                name: None,
                option: sp::ColumnOption::NotNull,
            } => not_null = true,
            sp::ColumnOptionDef {
                name: None,
                option: sp::ColumnOption::Null,
            } => not_null = false,
            other => {
                return Err(Error::not_supported(
                    span_of(other, span),
                    format!("the column option {other}"),
                ));
            }
        }
    }
    Ok(ColumnDef {
        name: ident(name, span)?,
        data_type: data_type(written, span)?,
        not_null,
        span,
    })
}

fn decimal(info: &sp::ExactNumberInfo, written: &sp::DataType, span: Span) -> Result<DataType> {
    match *info {
        sp::ExactNumberInfo::None => Ok(DataType::Decimal {
            precision: None,
            scale: None,
        }),
        sp::ExactNumberInfo::Precision(p) => Ok(DataType::Decimal {
            precision: Some(p),
            scale: None,
        }),
        sp::ExactNumberInfo::PrecisionAndScale(p, s) => match u64::try_from(s) {
            Ok(s) => Ok(DataType::Decimal {
                precision: Some(p),
                scale: Some(s),
            }),
            Err(_) => Err(Error::not_supported(span, format!("the type {written}"))),
        },
    }
}

fn length(
    length: Option<&sp::CharacterLength>,
    written: &sp::DataType,
    span: Span,
) -> Result<Option<u64>> {
    match length {
        None => Ok(None),
        Some(sp::CharacterLength::IntegerLength { length, unit: None }) => Ok(Some(*length)),
        Some(_) => Err(Error::not_supported(span, format!("the type {written}"))),
    }
}

/// The v0.1.0 types, in the spellings Flink accepts.
pub(crate) fn data_type(written: &sp::DataType, span: Span) -> Result<DataType> {
    let unsupported = || Err(Error::not_supported(span, format!("the type {written}")));
    match written {
        sp::DataType::Boolean => Ok(DataType::Boolean),
        sp::DataType::TinyInt(None) => Ok(DataType::TinyInt),
        sp::DataType::SmallInt(None) => Ok(DataType::SmallInt),
        sp::DataType::Int(None) | sp::DataType::Integer(None) => Ok(DataType::Int),
        sp::DataType::BigInt(None) => Ok(DataType::BigInt),
        sp::DataType::Float(sp::ExactNumberInfo::None) => Ok(DataType::Float),
        sp::DataType::Double(sp::ExactNumberInfo::None) | sp::DataType::DoublePrecision => {
            Ok(DataType::Double)
        }
        sp::DataType::Decimal(info) | sp::DataType::Dec(info) | sp::DataType::Numeric(info) => {
            decimal(info, written, span)
        }
        sp::DataType::Char(len) => Ok(DataType::Char(length(len.as_ref(), written, span)?)),
        sp::DataType::Varchar(len) => Ok(DataType::Varchar(length(len.as_ref(), written, span)?)),
        sp::DataType::String(None) => Ok(DataType::String),
        _ => unsupported(),
    }
}

fn insert(insert: &sp::Insert, span: Span, t: &Tokens) -> Result<Insert> {
    let sp::Insert {
        insert_token: _,
        optimizer_hints,
        or,
        ignore,
        into,
        table,
        table_alias,
        columns,
        overwrite,
        source,
        assignments,
        partitioned,
        after_columns,
        has_table_keyword,
        on,
        returning,
        replace_into,
        priority,
        insert_alias,
        settings,
        format_clause,
        by_name,
        overriding,
        output,
        multi_table_insert_type,
        multi_table_into_clauses,
        multi_table_when_clauses,
        multi_table_else_clause,
    } = insert;
    reject(*overwrite, insert, span, "INSERT OVERWRITE")?;
    reject(!columns.is_empty(), insert, span, "a column list in INSERT")?;
    reject(partitioned.is_some(), insert, span, "PARTITION in INSERT")?;
    let other = !optimizer_hints.is_empty()
        || or.is_some()
        || *ignore
        || !*into
        || table_alias.is_some()
        || !assignments.is_empty()
        || !after_columns.is_empty()
        || *has_table_keyword
        || on.is_some()
        || returning.is_some()
        || *replace_into
        || priority.is_some()
        || insert_alias.is_some()
        || settings.is_some()
        || format_clause.is_some()
        || *by_name
        || overriding.is_some()
        || output.is_some()
        || multi_table_insert_type.is_some()
        || !multi_table_into_clauses.is_empty()
        || !multi_table_when_clauses.is_empty()
        || multi_table_else_clause.is_some();
    reject(other, insert, span, "this form of INSERT")?;
    let sp::TableObject::TableName(name) = table else {
        return Err(Error::not_supported(span, format!("INSERT INTO {table}")));
    };
    let Some(source) = source else {
        return Err(Error::not_supported(span, "INSERT without a query"));
    };
    Ok(Insert {
        table: object_name(name, span)?,
        query: Box::new(query(source, span, t)?),
        span,
    })
}

fn set(set: &sp::Set, span: Span) -> Result<Set> {
    match set {
        sp::Set::SingleAssignment {
            scope: None,
            hivevar: false,
            variable,
            values,
        } => {
            let [value] = values.as_slice() else {
                return Err(Error::not_supported(span, "SET with more than one value"));
            };
            Ok(Set {
                key: quoted_key(variable, span)?,
                value: string_value(value, span)?,
                span,
            })
        }
        other => Err(Error::not_supported(
            span,
            format!("this form of SET: {other}"),
        )),
    }
}

fn query(query: &sp::Query, fallback: Span, t: &Tokens) -> Result<Select> {
    let sp::Query {
        with,
        body,
        order_by,
        limit_clause,
        fetch,
        locks,
        for_clause,
        settings,
        format_clause,
        pipe_operators,
    } = query;
    let span = span_of(query, fallback);
    reject(with.is_some(), query, span, "WITH in a query")?;
    reject(order_by.is_some(), query, span, "ORDER BY")?;
    reject(
        limit_clause.is_some() || fetch.is_some(),
        query,
        span,
        "LIMIT",
    )?;
    let other = !locks.is_empty()
        || for_clause.is_some()
        || settings.is_some()
        || format_clause.is_some()
        || !pipe_operators.is_empty();
    reject(other, query, span, "this form of query")?;
    match body.as_ref() {
        sp::SetExpr::Select(s) => select(s, span, t),
        sp::SetExpr::Query(inner) => self::query(inner, span, t),
        other => Err(Error::not_supported(
            span_of(other, span),
            format!("this query: {}", first_words(&other.to_string())),
        )),
    }
}

fn select(select: &sp::Select, fallback: Span, t: &Tokens) -> Result<Select> {
    let sp::Select {
        select_token: _,
        optimizer_hints,
        distinct,
        select_modifiers,
        top,
        top_before_distinct: _,
        projection,
        exclude,
        into,
        from,
        lateral_views,
        prewhere,
        selection,
        group_by,
        cluster_by,
        distribute_by,
        sort_by,
        having,
        named_window,
        qualify,
        window_before_qualify: _,
        value_table_mode,
        connect_by,
        flavor,
    } = select;
    let span = span_of(select, fallback);
    reject(distinct.is_some(), select, span, "DISTINCT")?;
    let no_group_by =
        matches!(group_by, sp::GroupByExpr::Expressions(e, m) if e.is_empty() && m.is_empty());
    reject(!no_group_by, select, span, "GROUP BY")?;
    reject(having.is_some(), select, span, "HAVING")?;
    reject(!named_window.is_empty(), select, span, "WINDOW")?;
    let other = !optimizer_hints.is_empty()
        || select_modifiers.is_some()
        || top.is_some()
        || exclude.is_some()
        || into.is_some()
        || !lateral_views.is_empty()
        || prewhere.is_some()
        || !cluster_by.is_empty()
        || !distribute_by.is_empty()
        || !sort_by.is_empty()
        || qualify.is_some()
        || value_table_mode.is_some()
        || !connect_by.is_empty()
        || *flavor != sp::SelectFlavor::Standard;
    reject(other, select, span, "this form of SELECT")?;
    let [table] = from.as_slice() else {
        return Err(Error::not_supported(
            span,
            if from.is_empty() {
                "SELECT without FROM"
            } else {
                "more than one table in FROM"
            },
        ));
    };
    if let Some(join) = table.joins.first() {
        return Err(Error::not_supported(span_of(join, span), "JOIN"));
    }
    Ok(Select {
        items: projection
            .iter()
            .map(|item| select_item(item, span, t))
            .collect::<Result<_>>()?,
        from: table_ref(&table.relation, span, t)?,
        filter: selection.as_ref().map(|e| expr(e, span, t)).transpose()?,
        span,
    })
}

fn select_item(item: &sp::SelectItem, fallback: Span, t: &Tokens) -> Result<SelectItem> {
    match item {
        sp::SelectItem::UnnamedExpr(e) => Ok(SelectItem::Expr {
            expr: expr(e, fallback, t)?,
            alias: None,
        }),
        sp::SelectItem::ExprWithAlias { expr: e, alias } => Ok(SelectItem::Expr {
            expr: expr(e, fallback, t)?,
            alias: Some(ident(alias, fallback)?),
        }),
        sp::SelectItem::Wildcard(options) => {
            let span = span_of(item, fallback);
            let sp::WildcardAdditionalOptions {
                wildcard_token: _,
                opt_ilike,
                opt_exclude,
                opt_except,
                opt_replace,
                opt_rename,
                opt_alias,
            } = options;
            let plain = opt_ilike.is_none()
                && opt_exclude.is_none()
                && opt_except.is_none()
                && opt_replace.is_none()
                && opt_rename.is_none()
                && opt_alias.is_none();
            if plain {
                Ok(SelectItem::Wildcard(span))
            } else {
                Err(Error::not_supported(
                    span,
                    format!("the select item {item}"),
                ))
            }
        }
        other => Err(Error::not_supported(
            span_of(other, fallback),
            format!("the select item {other}"),
        )),
    }
}

fn table_alias(alias: Option<&sp::TableAlias>, fallback: Span) -> Result<Option<Ident>> {
    match alias {
        None => Ok(None),
        Some(sp::TableAlias {
            explicit: _,
            name,
            columns,
            at,
        }) => {
            if columns.is_empty() && at.is_none() {
                ident(name, fallback).map(Some)
            } else {
                Err(Error::not_supported(
                    ident_span(name, fallback),
                    "this table alias",
                ))
            }
        }
    }
}

fn table_ref(factor: &sp::TableFactor, fallback: Span, t: &Tokens) -> Result<TableRef> {
    let span = span_of(factor, fallback);
    match factor {
        sp::TableFactor::Table {
            name,
            alias,
            args,
            with_hints,
            version,
            with_ordinality,
            partitions,
            json_path,
            sample,
            index_directives,
            inheritance,
        } => {
            let other = args.is_some()
                || !with_hints.is_empty()
                || version.is_some()
                || *with_ordinality
                || !partitions.is_empty()
                || json_path.is_some()
                || sample.is_some()
                || !index_directives.is_empty()
                || inheritance.is_some();
            reject(
                other,
                factor,
                span,
                &format!("the table reference {factor}"),
            )?;
            Ok(TableRef::Table {
                name: object_name(name, span)?,
                alias: table_alias(alias.as_ref(), span)?,
                span,
            })
        }
        sp::TableFactor::Derived {
            lateral,
            subquery,
            alias,
            sample,
        } => {
            reject(*lateral, factor, span, "LATERAL")?;
            reject(sample.is_some(), factor, span, "TABLESAMPLE")?;
            Ok(TableRef::Subquery {
                query: Box::new(query(subquery, span, t)?),
                alias: table_alias(alias.as_ref(), span)?,
                span,
            })
        }
        other => Err(Error::not_supported(
            span,
            format!("the table reference {other}"),
        )),
    }
}

fn binary_op(op: &sp::BinaryOperator) -> Option<BinaryOp> {
    Some(match op {
        sp::BinaryOperator::Plus => BinaryOp::Plus,
        sp::BinaryOperator::Minus => BinaryOp::Minus,
        sp::BinaryOperator::Multiply => BinaryOp::Multiply,
        sp::BinaryOperator::Divide => BinaryOp::Divide,
        sp::BinaryOperator::Modulo => BinaryOp::Modulo,
        sp::BinaryOperator::Eq => BinaryOp::Eq,
        sp::BinaryOperator::NotEq => BinaryOp::NotEq,
        sp::BinaryOperator::Lt => BinaryOp::Lt,
        sp::BinaryOperator::LtEq => BinaryOp::LtEq,
        sp::BinaryOperator::Gt => BinaryOp::Gt,
        sp::BinaryOperator::GtEq => BinaryOp::GtEq,
        sp::BinaryOperator::And => BinaryOp::And,
        sp::BinaryOperator::Or => BinaryOp::Or,
        sp::BinaryOperator::StringConcat => BinaryOp::Concat,
        _ => return None,
    })
}

/// The tree of `e`, with the span of `e` and the parentheses written around
/// it. A parent's span starts or ends with that span.
fn part(e: &sp::Expr, fallback: Span, t: &Tokens) -> Result<(Box<Expr>, Span)> {
    let converted = expr(e, fallback, t)?;
    let mut span = converted.span();
    let mut inner = e;
    while let sp::Expr::Nested(next) = inner {
        span = t
            .before(span.start, &Token::LParen)
            .zip(t.after(span.end, &Token::RParen))
            .map_or(span, |(open, close)| open.union(close));
        inner = next;
    }
    Ok((Box::new(converted), span))
}

fn optional_part(
    e: Option<&sp::Expr>,
    fallback: Span,
    t: &Tokens,
) -> Result<Option<(Box<Expr>, Span)>> {
    e.map(|e| part(e, fallback, t)).transpose()
}

/// The span of `operand` up to the keyword `last` within the next
/// `within` tokens, as in `x IS NOT NULL`.
fn through_word(t: &Tokens, operand: Span, last: &str, within: usize) -> Span {
    t.word_after(operand.end, last, within)
        .map_or(operand, |word| operand.union(word))
}

/// The span of a call written as a word and parentheses, such as
/// `TRIM(...)`, from the span of the first part inside the parentheses.
fn call_span(t: &Tokens, first: Span, fallback: Span) -> Span {
    t.call(first).unwrap_or(fallback)
}

#[expect(clippy::too_many_lines, reason = "one arm for each form of expression")]
pub(crate) fn expr(e: &sp::Expr, fallback: Span, t: &Tokens) -> Result<Expr> {
    let span = span_of(e, fallback);
    let unsupported = || Err(Error::not_supported(span, format!("the expression {e}")));
    match e {
        sp::Expr::Identifier(i) => {
            let i = ident(i, span)?;
            Ok(Expr::Column(ObjectName {
                span: i.span,
                parts: vec![i],
            }))
        }
        sp::Expr::CompoundIdentifier(parts) => Ok(Expr::Column(ObjectName {
            parts: parts
                .iter()
                .map(|i| ident(i, span))
                .collect::<Result<_>>()?,
            span,
        })),
        sp::Expr::Value(value) => literal(&value.value)
            .map(|value| Expr::Literal { value, span })
            .map_or_else(unsupported, Ok),
        sp::Expr::Nested(inner) => expr(inner, span, t),
        sp::Expr::UnaryOp { op, expr: inner } => {
            let op = match op {
                sp::UnaryOperator::Not => UnaryOp::Not,
                sp::UnaryOperator::Minus => UnaryOp::Minus,
                sp::UnaryOperator::Plus => UnaryOp::Plus,
                _ => return unsupported(),
            };
            let (operand, at) = part(inner, span, t)?;
            Ok(Expr::Unary {
                op,
                expr: operand,
                // The operator is the token before the operand.
                span: t.previous(at.start).map_or(at, |op| op.union(at)),
            })
        }
        sp::Expr::BinaryOp { left, op, right } => match binary_op(op) {
            Some(op) => {
                let (left, start) = part(left, span, t)?;
                let (right, end) = part(right, span, t)?;
                Ok(Expr::Binary {
                    left,
                    op,
                    right,
                    span: start.union(end),
                })
            }
            None => unsupported(),
        },
        sp::Expr::IsNull(inner) | sp::Expr::IsNotNull(inner) => {
            let (operand, at) = part(inner, span, t)?;
            Ok(Expr::IsNull {
                expr: operand,
                negated: matches!(e, sp::Expr::IsNotNull(_)),
                span: through_word(t, at, "NULL", 3),
            })
        }
        sp::Expr::IsTrue(inner)
        | sp::Expr::IsNotTrue(inner)
        | sp::Expr::IsFalse(inner)
        | sp::Expr::IsNotFalse(inner)
        | sp::Expr::IsUnknown(inner)
        | sp::Expr::IsNotUnknown(inner) => {
            let (value, word) = match e {
                sp::Expr::IsTrue(_) | sp::Expr::IsNotTrue(_) => (Truth::True, "TRUE"),
                sp::Expr::IsFalse(_) | sp::Expr::IsNotFalse(_) => (Truth::False, "FALSE"),
                _ => (Truth::Unknown, "UNKNOWN"),
            };
            let (operand, at) = part(inner, span, t)?;
            Ok(Expr::IsTruth {
                expr: operand,
                value,
                negated: matches!(
                    e,
                    sp::Expr::IsNotTrue(_) | sp::Expr::IsNotFalse(_) | sp::Expr::IsNotUnknown(_)
                ),
                span: through_word(t, at, word, 3),
            })
        }
        sp::Expr::IsDistinctFrom(left, right) | sp::Expr::IsNotDistinctFrom(left, right) => {
            let (left, start) = part(left, span, t)?;
            let (right, end) = part(right, span, t)?;
            Ok(Expr::IsDistinctFrom {
                left,
                right,
                negated: matches!(e, sp::Expr::IsNotDistinctFrom(..)),
                span: start.union(end),
            })
        }
        sp::Expr::Cast {
            kind: kind @ (sp::CastKind::Cast | sp::CastKind::TryCast),
            expr: inner,
            data_type: target,
            format: None,
        } => {
            let (operand, at) = part(inner, span, t)?;
            let span = call_span(t, at, span);
            let target = data_type(target, span)?;
            Ok(if *kind == sp::CastKind::Cast {
                Expr::Cast {
                    expr: operand,
                    data_type: target,
                    span,
                }
            } else {
                Expr::TryCast {
                    expr: operand,
                    data_type: target,
                    span,
                }
            })
        }
        sp::Expr::Function(function) => self::function(function, span, t),
        sp::Expr::Ceil { expr: inner, field } | sp::Expr::Floor { expr: inner, field } => {
            ceil_floor(inner, field, span, t)
        }
        sp::Expr::Case {
            case_token,
            end_token,
            operand,
            conditions,
            else_result,
        } => {
            let span = Span::from_sqlparser(case_token.0.span)
                .zip(Span::from_sqlparser(end_token.0.span))
                .map_or(span, |(case, end)| case.union(end));
            let whens = conditions
                .iter()
                .map(|sp::CaseWhen { condition, result }| {
                    let (condition, start) = part(condition, span, t)?;
                    let (result, end) = part(result, span, t)?;
                    Ok(When {
                        condition: *condition,
                        result: *result,
                        // WHEN is the token before the condition.
                        span: t.previous(start.start).map_or(start, |w| w.union(end)),
                    })
                })
                .collect::<Result<_>>()?;
            Ok(Expr::Case {
                operand: optional_part(operand.as_deref(), span, t)?.map(|(e, _)| e),
                whens,
                else_result: optional_part(else_result.as_deref(), span, t)?.map(|(e, _)| e),
                span,
            })
        }
        sp::Expr::Like {
            negated,
            any,
            expr: inner,
            pattern,
            escape_char,
        } => {
            reject(*any, e, span, "LIKE ANY")?;
            let (inner, start, pattern, escape, end) =
                matching(inner, pattern, escape_char.as_deref(), span, t)?;
            Ok(Expr::Like {
                expr: inner,
                pattern,
                escape,
                negated: *negated,
                span: start.union(end),
            })
        }
        sp::Expr::SimilarTo {
            negated,
            expr: inner,
            pattern,
            escape_char,
        } => {
            let (inner, start, pattern, escape, end) =
                matching(inner, pattern, escape_char.as_deref(), span, t)?;
            Ok(Expr::SimilarTo {
                expr: inner,
                pattern,
                escape,
                negated: *negated,
                span: start.union(end),
            })
        }
        sp::Expr::In {
            expr: inner,
            target: sp::InTarget::List(list),
            negated,
            global: false,
        } => {
            reject(list.is_empty(), e, span, "IN with an empty list")?;
            let (inner, start) = part(inner, span, t)?;
            let parts = list
                .iter()
                .map(|item| part(item, span, t))
                .collect::<Result<Vec<_>>>()?;
            // From the operand to the `)` of the list.
            let span = parts
                .first()
                .and_then(|(_, first)| t.call(*first))
                .map_or(start, |list| start.union(list));
            Ok(Expr::InList {
                expr: inner,
                list: parts.into_iter().map(|(e, _)| *e).collect(),
                negated: *negated,
                span,
            })
        }
        sp::Expr::Between {
            expr: inner,
            negated,
            low,
            high,
        } => {
            let (low, symmetric) = match low.as_ref() {
                sp::Expr::Prefixed { prefix, value }
                    if prefix.quote_style.is_none() && prefix.value == SYMMETRIC =>
                {
                    (value.as_ref(), true)
                }
                other => (other, false),
            };
            let (inner, start) = part(inner, span, t)?;
            let (low, _) = part(low, span, t)?;
            let (high, end) = part(high, span, t)?;
            Ok(Expr::Between {
                expr: inner,
                low,
                high,
                negated: *negated,
                symmetric,
                span: start.union(end),
            })
        }
        sp::Expr::Trim {
            expr: inner,
            trim_where,
            trim_what,
            trim_characters,
        } => {
            // FlinkDialect reads TRIM itself and never gives a list.
            reject(trim_characters.is_some(), e, span, "TRIM with a list")?;
            let characters = optional_part(trim_what.as_deref(), span, t)?;
            let (inner, at) = part(inner, span, t)?;
            let first = characters.as_ref().map_or(at, |(_, c)| *c);
            Ok(Expr::Trim {
                side: match trim_where {
                    None | Some(sp::TrimWhereField::Both) => TrimSide::Both,
                    Some(sp::TrimWhereField::Leading) => TrimSide::Leading,
                    Some(sp::TrimWhereField::Trailing) => TrimSide::Trailing,
                },
                characters: characters.map(|(c, _)| c),
                expr: inner,
                span: call_span(t, first, span),
            })
        }
        sp::Expr::Position { expr: needle, r#in } => {
            reject(
                !atomic(needle),
                e,
                span,
                "POSITION with an operator before IN: Flink takes it only in parentheses",
            )?;
            let (needle, at) = part(needle, span, t)?;
            Ok(Expr::Position {
                needle,
                haystack: part(r#in, span, t)?.0,
                span: call_span(t, at, span),
            })
        }
        sp::Expr::Substring {
            expr: inner,
            substring_from,
            substring_for,
            special: _,
            shorthand,
        } => {
            // FlinkDialect reads SUBSTR as a plain call.
            reject(*shorthand, e, span, "SUBSTR with FROM")?;
            let Some(start) = substring_from else {
                return Err(Error::not_supported(
                    span,
                    "SUBSTRING without a start: Flink writes SUBSTRING(x FROM start)",
                ));
            };
            let (inner, at) = part(inner, span, t)?;
            Ok(Expr::Substring {
                expr: inner,
                start: part(start, span, t)?.0,
                length: optional_part(substring_for.as_deref(), span, t)?.map(|(e, _)| e),
                span: call_span(t, at, span),
            })
        }
        sp::Expr::Overlay {
            expr: inner,
            overlay_what,
            overlay_from,
            overlay_for,
        } => {
            let (inner, at) = part(inner, span, t)?;
            Ok(Expr::Overlay {
                expr: inner,
                replacement: part(overlay_what, span, t)?.0,
                start: part(overlay_from, span, t)?.0,
                length: optional_part(overlay_for.as_deref(), span, t)?.map(|(e, _)| e),
                span: call_span(t, at, span),
            })
        }
        _ => unsupported(),
    }
}

/// The parts of `LIKE` and `SIMILAR TO`: the string and its span, the
/// pattern, the escape, and the end of the last of them.
type Matching = (Box<Expr>, Span, Box<Expr>, Option<Box<Expr>>, Span);

fn matching(
    inner: &sp::Expr,
    pattern: &sp::Expr,
    escape: Option<&sp::Expr>,
    fallback: Span,
    t: &Tokens,
) -> Result<Matching> {
    let (inner, start) = part(inner, fallback, t)?;
    let (pattern, pattern_span) = part(pattern, fallback, t)?;
    let escape = optional_part(escape, fallback, t)?;
    let end = escape.as_ref().map_or(pattern_span, |(_, s)| *s);
    Ok((inner, start, pattern, escape.map(|(e, _)| e), end))
}

/// Whether Calcite takes `e` before `IN` in `POSITION`: an atomic
/// expression, such as a name, a literal, a call or anything in
/// parentheses, but no operator.
fn atomic(e: &sp::Expr) -> bool {
    matches!(
        e,
        sp::Expr::Identifier(_)
            | sp::Expr::CompoundIdentifier(_)
            | sp::Expr::Value(_)
            | sp::Expr::Nested(_)
            | sp::Expr::Function(_)
            | sp::Expr::Cast { .. }
            | sp::Expr::Case { .. }
            | sp::Expr::Trim { .. }
            | sp::Expr::Position { .. }
            | sp::Expr::Substring { .. }
            | sp::Expr::Overlay { .. }
            | sp::Expr::Ceil { .. }
            | sp::Expr::Floor { .. }
    )
}

/// `CEIL(x)`, `CEILING(x)` and `FLOOR(x)`, which sqlparser reads as special
/// syntax, are plain calls. `CEIL(x TO unit)` needs time types.
fn ceil_floor(inner: &sp::Expr, field: &sp::CeilFloorKind, span: Span, t: &Tokens) -> Result<Expr> {
    let plain = matches!(
        field,
        sp::CeilFloorKind::DateTimeField(sp::DateTimeField::NoDateTime)
    );
    let (operand, at) = part(inner, span, t)?;
    let span = call_span(t, at, span);
    if !plain {
        return Err(Error::not_supported(
            span,
            "CEIL or FLOOR with a unit or a scale",
        ));
    }
    let name = t.word_at(span.start).unwrap_or("CEIL");
    Ok(Expr::Function {
        name: Ident {
            value: name.to_owned(),
            quoted: false,
            span: t.word_after(span.start, name, 1).unwrap_or(span),
        },
        args: vec![*operand],
        span,
    })
}

fn literal(value: &sp::Value) -> Option<Literal> {
    Some(match value {
        sp::Value::Null => Literal::Null,
        sp::Value::Boolean(b) => Literal::Boolean(*b),
        sp::Value::Number(n, false) => Literal::Number(n.clone()),
        sp::Value::SingleQuotedString(s) => Literal::String(s.clone()),
        _ => return None,
    })
}

/// A call with plain arguments: no `DISTINCT`, `FILTER`, `OVER` and the like.
fn function(function: &sp::Function, span: Span, t: &Tokens) -> Result<Expr> {
    let sp::Function {
        name,
        uses_odbc_syntax,
        parameters,
        args,
        filter,
        null_treatment,
        over,
        within_group,
    } = function;
    let plain = !*uses_odbc_syntax
        && matches!(parameters, sp::FunctionArguments::None)
        && filter.is_none()
        && null_treatment.is_none()
        && over.is_none()
        && within_group.is_empty();
    let [sp::ObjectNamePart::Identifier(fname)] = name.0.as_slice() else {
        return Err(Error::not_supported(span, "this function name"));
    };
    let sp::FunctionArguments::List(list) = args else {
        return Err(Error::not_supported(span, "this function call"));
    };
    if !plain || list.duplicate_treatment.is_some() || !list.clauses.is_empty() {
        return Err(Error::not_supported(span, "this function call"));
    }
    let name = ident(fname, span)?;
    let span = t
        .parenthesized_after(name.span.end)
        .map_or(span, |args| name.span.union(args));
    // sqlparser reads POSITION(a, b) as a call; Calcite takes only
    // POSITION(a IN b).
    reject(
        !name.quoted && name.value.eq_ignore_ascii_case("POSITION"),
        function,
        span,
        "POSITION(a, b): Flink writes POSITION(a IN b)",
    )?;
    // The same for OVERLAY(s, r, n); Calcite takes only the PLACING form.
    reject(
        !name.quoted && name.value.eq_ignore_ascii_case("OVERLAY"),
        function,
        span,
        "OVERLAY(s, r, n): Flink writes OVERLAY(s PLACING r FROM n)",
    )?;
    let args = list
        .args
        .iter()
        .map(|arg| match arg {
            sp::FunctionArg::Unnamed(sp::FunctionArgExpr::Expr(e)) => expr(e, span, t),
            _ => Err(Error::not_supported(span, "this function argument")),
        })
        .collect::<Result<_>>()?;
    Ok(Expr::Function { name, args, span })
}

/// Branches that no Flink SQL text reaches through `FlinkDialect`, so each
/// test takes a parsed statement and changes one sqlparser node.
#[cfg(test)]
mod tests {
    use sqlparser::ast as sp;
    use sqlparser::parser::Parser;

    use super::{data_type, expr, ident, object_name, statement, table_option};
    use crate::dialect::FlinkDialect;
    use crate::span::{Location, Span};
    use crate::tokens::Tokens;

    const SPAN: Span = Span::new(Location::new(1, 1), Location::new(1, 1));

    /// No tokens: every span falls back to the one given.
    fn none() -> Tokens {
        Tokens::new(&[])
    }

    fn parsed(sql: &str) -> sp::Statement {
        Parser::parse_sql(&FlinkDialect, sql).unwrap().remove(0)
    }

    fn rejected(statement: &sp::Statement) -> String {
        super::statement(statement, SPAN, &none())
            .unwrap_err()
            .message()
            .to_owned()
    }

    fn create_table(f: impl FnOnce(&mut sp::CreateTable)) -> String {
        let mut parsed = parsed("CREATE TABLE t (a INT) WITH ('k' = 'v')");
        let sp::Statement::CreateTable(create) = &mut parsed else { unreachable!() };
        f(create);
        rejected(&parsed)
    }

    fn insert(f: impl FnOnce(&mut sp::Insert)) -> String {
        let mut parsed = parsed("INSERT INTO s SELECT * FROM t");
        let sp::Statement::Insert(insert) = &mut parsed else { unreachable!() };
        f(insert);
        rejected(&parsed)
    }

    fn select(f: impl FnOnce(&mut sp::Select)) -> String {
        insert(|insert| {
            let source = insert.source.as_mut().unwrap();
            let sp::SetExpr::Select(select) = source.body.as_mut() else { unreachable!() };
            f(select);
        })
    }

    fn call() -> sp::Expr {
        Parser::new(&FlinkDialect)
            .try_with_sql("f()")
            .unwrap()
            .parse_expr()
            .unwrap()
    }

    #[test]
    fn names_in_other_quotes_are_not_supported() {
        let error = ident(&sp::Ident::with_quote('"', "a"), SPAN).unwrap_err();
        assert_eq!(error.message(), "the name \"a\"");
        let compound = sp::Expr::CompoundIdentifier(vec![
            sp::Ident::new("t"),
            sp::Ident::with_quote('"', "a"),
        ]);
        assert_eq!(
            expr(&compound, SPAN, &none()).unwrap_err().message(),
            "the name \"a\""
        );
    }

    #[test]
    fn a_name_made_by_a_function_is_not_supported() {
        let name = sp::ObjectName(vec![sp::ObjectNamePart::Function(
            sp::ObjectNamePartFunction {
                name: sp::Ident::new("IDENTIFIER"),
                args: Vec::new(),
            },
        )]);
        let error = object_name(&name, SPAN).unwrap_err();
        assert!(error.message().starts_with("the name IDENTIFIER"));
    }

    #[test]
    fn hive_skew_and_other_table_options_are_not_supported() {
        let skewed = create_table(|create| {
            create.hive_distribution = sp::HiveDistributionStyle::SKEWED {
                columns: Vec::new(),
                on: Vec::new(),
                stored_as_directories: false,
            };
        });
        assert_eq!(skewed, "SKEWED BY");
        let plain = create_table(|create| {
            create.table_options = sp::CreateTableOptions::Plain(Vec::new());
        });
        assert!(plain.starts_with("the table options"), "{plain}");
        assert!(plain.ends_with("Flink uses WITH ('key' = 'value')"));
    }

    #[test]
    fn an_option_that_is_not_a_pair_is_not_supported() {
        let option = sp::SqlOption::Ident(sp::ObjectName::from(vec![sp::Ident::new("HEAP")]));
        let error = table_option(&option, SPAN).unwrap_err();
        assert_eq!(error.message(), "the option HEAP");
    }

    #[test]
    fn other_decimal_scales_and_lengths_are_not_supported() {
        let negative = sp::DataType::Decimal(sp::ExactNumberInfo::PrecisionAndScale(10, -2));
        let error = data_type(&negative, SPAN).unwrap_err();
        assert!(error.message().starts_with("the type DECIMAL"));
        let max = sp::DataType::Varchar(Some(sp::CharacterLength::Max));
        let error = data_type(&max, SPAN).unwrap_err();
        assert!(error.message().starts_with("the type VARCHAR"));
    }

    #[test]
    fn insert_into_a_function_or_without_a_query_is_not_supported() {
        let into_function = insert(|insert| {
            let sp::Expr::Function(function) = call() else { unreachable!() };
            insert.table = sp::TableObject::TableFunction(function);
        });
        assert!(into_function.starts_with("INSERT INTO"), "{into_function}");
        let no_query = insert(|insert| insert.source = None);
        assert_eq!(no_query, "INSERT without a query");
    }

    #[test]
    fn other_forms_of_set_are_not_supported() {
        let mut parsed = parsed("SET 'k' = 'v'");
        let sp::Statement::Set(set) = &mut parsed else { unreachable!() };
        let sp::Set::SingleAssignment { scope, .. } = set else { unreachable!() };
        *scope = Some(sp::ContextModifier::Session);
        assert!(rejected(&parsed).starts_with("this form of SET: "));
    }

    #[test]
    fn a_wildcard_with_options_is_not_supported() {
        let message = select(|select| {
            let item = &mut select.projection[0];
            let sp::SelectItem::Wildcard(options) = item else { unreachable!() };
            options.opt_exclude = Some(sp::ExcludeSelectItem::Single(sp::ObjectName::from(vec![
                sp::Ident::new("a"),
            ])));
        });
        assert!(message.starts_with("the select item *"), "{message}");
    }

    #[test]
    fn other_table_references_are_not_supported() {
        let message = select(|select| {
            let table = select.from[0].clone();
            select.from[0].relation = sp::TableFactor::NestedJoin {
                table_with_joins: Box::new(table),
                alias: None,
            };
        });
        assert!(message.starts_with("the table reference"), "{message}");
    }

    #[test]
    fn other_unary_operators_are_not_supported() {
        let not = sp::Expr::UnaryOp {
            op: sp::UnaryOperator::BitwiseNot,
            expr: Box::new(sp::Expr::Identifier(sp::Ident::new("a"))),
        };
        assert!(expr(&not, SPAN, &none()).is_err());
    }

    #[test]
    fn every_statement_has_its_span() {
        for sql in [
            "CREATE TABLE t (a INT) WITH ('k' = 'v')",
            "INSERT INTO s SELECT * FROM t",
            "SET 'k' = 'v'",
        ] {
            assert_eq!(
                statement(&parsed(sql), SPAN, &none()).unwrap().span(),
                SPAN,
                "{sql}"
            );
        }
    }
}
