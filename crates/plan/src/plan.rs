//! The graph of operators, how it is built, and the checks it passes.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt;

use racewater_functions::TypedExpr;
use racewater_sql::types::SqlType;

use crate::error::PlanError;
use crate::schema::{Column, ROW_KIND_COLUMN, RowSchema};

/// The number of a node in a [`Plan`]. The [`PlanBuilder`] gives them out
/// in order, from 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(u32);

impl NodeId {
    /// The number.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }

    pub(crate) fn index(self) -> usize {
        self.0 as usize
    }
}

/// `#` and the number: `#3`.
impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.0)
    }
}

/// What a node does.
#[derive(Debug, Clone, PartialEq)]
pub enum NodeKind {
    /// Reads the rows of a table from a connector. It has no input.
    Source {
        /// The full name of the table, such as
        /// `default_catalog.default_database.orders`.
        table: String,
        /// The connector, the table's `connector` option, such as
        /// `datagen`.
        connector: String,
        /// The table's other `WITH` options.
        options: BTreeMap<String, String>,
        /// The columns it reads, which it produces.
        schema: RowSchema,
    },
    /// Keeps the rows on which `predicate` is TRUE. It produces the schema
    /// of its input.
    Filter {
        /// A BOOLEAN expression over the input's columns.
        predicate: TypedExpr,
    },
    /// Computes one output column per expression, over the input's
    /// columns.
    Project {
        /// The name and expression of each output column, in order.
        columns: Vec<(String, TypedExpr)>,
    },
    /// Writes its input rows to a table through a connector. It has no
    /// output.
    Sink {
        /// The full name of the table, such as
        /// `default_catalog.default_database.out`.
        table: String,
        /// The connector, the table's `connector` option, such as `print`.
        connector: String,
        /// The table's other `WITH` options.
        options: BTreeMap<String, String>,
        /// The columns of the table. Its input has their types, in order.
        schema: RowSchema,
    },
}

impl NodeKind {
    /// The name of the kind: `Source`, `Filter`, `Project` or `Sink`.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Source { .. } => "Source",
            Self::Filter { .. } => "Filter",
            Self::Project { .. } => "Project",
            Self::Sink { .. } => "Sink",
        }
    }
}

/// An operator of the plan.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    /// Its number.
    pub id: NodeId,
    /// What it does.
    pub kind: NodeKind,
    /// How many instances of it run. Only 1 is supported yet.
    pub parallelism: u32,
}

/// How the rows on an edge are spread over the instances of the node at
/// its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Partitioning {
    /// Each instance sends its rows to the instance with the same number.
    Forward,
}

/// A stream of rows from one node to another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edge {
    /// The node that produces the rows.
    pub from: NodeId,
    /// The node that receives them.
    pub to: NodeId,
    /// The schema of the rows. [`RowSchema::arrow`] gives the Arrow schema
    /// of the batches.
    pub schema: RowSchema,
    /// How the rows are spread over the instances of `to`.
    pub partitioning: Partitioning,
}

/// A well formed physical plan: a graph of nodes joined by edges.
///
/// Only [`PlanBuilder::build`] makes one, so every plan has passed its
/// checks.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    nodes: Vec<Node>,
    edges: Vec<Edge>,
    order: Vec<NodeId>,
}

impl Plan {
    /// The nodes, in the order of their ids: the node with id `n` is at
    /// index `n`.
    #[must_use]
    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    /// The edges, in the order they were added.
    #[must_use]
    pub fn edges(&self) -> &[Edge] {
        &self.edges
    }

    /// The node with id `id`, if the plan has it.
    #[must_use]
    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(id.index())
    }

    /// The edges that end at `id`, in the order they were added.
    pub fn inputs(&self, id: NodeId) -> impl Iterator<Item = &Edge> {
        self.edges.iter().filter(move |e| e.to == id)
    }

    /// The edges that start at `id`, in the order they were added.
    pub fn outputs(&self, id: NodeId) -> impl Iterator<Item = &Edge> {
        self.edges.iter().filter(move |e| e.from == id)
    }

    /// Every node id, each after the nodes that feed it. Among the nodes
    /// that are ready at the same time, the smallest id comes first, so the
    /// order is the same in every run.
    #[must_use]
    pub fn topological_order(&self) -> &[NodeId] {
        &self.order
    }
}

/// Makes a [`Plan`]: add the nodes, connect them, then
/// [`build`](PlanBuilder::build).
#[derive(Debug, Clone, Default)]
pub struct PlanBuilder {
    nodes: Vec<Node>,
    edges: Vec<Edge>,
}

impl PlanBuilder {
    /// An empty builder.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a node with a parallelism of 1, and returns its id.
    pub fn add_node(&mut self, kind: NodeKind) -> NodeId {
        self.add_node_with_parallelism(kind, 1)
    }

    /// Adds a node with `parallelism` instances, and returns its id.
    /// [`build`](PlanBuilder::build) rejects a parallelism of 0, which is
    /// never valid, and one above 1, which racewater does not run yet.
    pub fn add_node_with_parallelism(&mut self, kind: NodeKind, parallelism: u32) -> NodeId {
        // A plan never has 2^32 nodes.
        let id = NodeId(u32::try_from(self.nodes.len()).unwrap_or(u32::MAX));
        self.nodes.push(Node {
            id,
            kind,
            parallelism,
        });
        id
    }

    /// Adds an edge from `from` to `to`, whose rows have `schema`, with
    /// [`Partitioning::Forward`].
    pub fn connect(&mut self, from: NodeId, to: NodeId, schema: RowSchema) {
        self.edges.push(Edge {
            from,
            to,
            schema,
            partitioning: Partitioning::Forward,
        });
    }

    /// The plan, once it passes every check.
    ///
    /// # Errors
    ///
    /// The first problem found, checked in this order: an edge to or from a
    /// node that this builder did not add; a parallelism of 0, or above 1; a
    /// column named [`ROW_KIND_COLUMN`] or two columns with one name in a
    /// source, a project or a sink; no source or no sink; a source with
    /// inputs, another node without exactly one input, a sink with outputs
    /// or another node without outputs; a cycle; a filter predicate that is
    /// not BOOLEAN; an expression that reads a column its input does not
    /// have, or with another type; an edge whose schema is not what its
    /// node produces; a sink whose input does not have the types of its
    /// table, column by column.
    pub fn build(self) -> Result<Plan, PlanError> {
        let Self { nodes, edges } = self;
        for edge in &edges {
            for id in [edge.from, edge.to] {
                if id.index() >= nodes.len() {
                    return Err(PlanError::UnknownNode { node: id });
                }
            }
        }
        for node in &nodes {
            check_node(node)?;
        }
        if !nodes
            .iter()
            .any(|n| matches!(n.kind, NodeKind::Source { .. }))
        {
            return Err(PlanError::NoSource);
        }
        if !nodes
            .iter()
            .any(|n| matches!(n.kind, NodeKind::Sink { .. }))
        {
            return Err(PlanError::NoSink);
        }
        for node in &nodes {
            check_connections(node, &edges)?;
        }
        let order = topological_order(&nodes, &edges)?;
        let plan = Plan {
            nodes,
            edges,
            order,
        };
        for &id in &plan.order {
            check_schemas(&plan, &plan.nodes[id.index()])?;
        }
        Ok(plan)
    }
}

/// The checks on a node alone: its parallelism and its column names.
fn check_node(node: &Node) -> Result<(), PlanError> {
    let kind = node.kind.name();
    if node.parallelism == 0 {
        return Err(PlanError::ZeroParallelism {
            node: node.id,
            kind,
        });
    }
    if node.parallelism != 1 {
        return Err(PlanError::NotSupported {
            node: node.id,
            kind,
            what: format!("a parallelism of {}", node.parallelism),
        });
    }
    let names: Vec<&str> = match &node.kind {
        NodeKind::Source { schema, .. } | NodeKind::Sink { schema, .. } => {
            schema.columns.iter().map(|c| c.name.as_str()).collect()
        }
        NodeKind::Project { columns } => columns.iter().map(|(n, _)| n.as_str()).collect(),
        NodeKind::Filter { .. } => Vec::new(),
    };
    let mut seen = HashSet::new();
    for name in names {
        if name == ROW_KIND_COLUMN {
            return Err(PlanError::ReservedColumn {
                node: node.id,
                kind,
            });
        }
        if !seen.insert(name) {
            return Err(PlanError::DuplicateColumn {
                node: node.id,
                kind,
                name: name.to_owned(),
            });
        }
    }
    Ok(())
}

/// The checks on the edges of a node: how many inputs and outputs it has.
fn check_connections(node: &Node, edges: &[Edge]) -> Result<(), PlanError> {
    let kind = node.kind.name();
    let inputs = edges.iter().filter(|e| e.to == node.id).count();
    let outputs = edges.iter().filter(|e| e.from == node.id).count();
    let expected = usize::from(!matches!(node.kind, NodeKind::Source { .. }));
    if inputs != expected {
        return Err(PlanError::Inputs {
            node: node.id,
            kind,
            expected,
            found: inputs,
        });
    }
    match node.kind {
        NodeKind::Sink { .. } if outputs > 0 => Err(PlanError::SinkOutputs {
            node: node.id,
            found: outputs,
        }),
        NodeKind::Sink { .. } => Ok(()),
        _ if outputs == 0 => Err(PlanError::NoOutput {
            node: node.id,
            kind,
        }),
        _ => Ok(()),
    }
}

/// Every node id, each after its inputs, smallest ready id first; or the
/// first node of a cycle.
fn topological_order(nodes: &[Node], edges: &[Edge]) -> Result<Vec<NodeId>, PlanError> {
    let mut waiting: Vec<usize> = vec![0; nodes.len()];
    for edge in edges {
        waiting[edge.to.index()] += 1;
    }
    let mut ready: BTreeSet<NodeId> = nodes
        .iter()
        .filter(|n| waiting[n.id.index()] == 0)
        .map(|n| n.id)
        .collect();
    let mut order = Vec::with_capacity(nodes.len());
    while let Some(id) = ready.pop_first() {
        order.push(id);
        for edge in edges.iter().filter(|e| e.from == id) {
            waiting[edge.to.index()] -= 1;
        }
        ready.extend(
            edges
                .iter()
                .filter(|e| e.from == id && waiting[e.to.index()] == 0)
                .map(|e| e.to),
        );
    }
    match nodes.iter().find(|n| waiting[n.id.index()] > 0) {
        Some(node) => Err(PlanError::Cycle {
            node: node.id,
            kind: node.kind.name(),
        }),
        None => Ok(order),
    }
}

/// The checks on the schemas around a node: what it reads from its input,
/// and what its output edges carry.
fn check_schemas(plan: &Plan, node: &Node) -> Result<(), PlanError> {
    let kind = node.kind.name();
    // Every node but a source has exactly one input (see
    // check_connections), and a source reads none.
    let empty = RowSchema::default();
    let input = plan.inputs(node.id).next().map_or(&empty, |e| &e.schema);
    let produced = match &node.kind {
        NodeKind::Source { schema, .. } => Produced::Exactly(schema.clone()),
        NodeKind::Filter { predicate } => {
            if predicate.data_type != SqlType::Boolean {
                return Err(PlanError::NotBoolean {
                    node: node.id,
                    found: predicate.data_type,
                });
            }
            check_columns(predicate, input, node)?;
            Produced::Exactly(input.clone())
        }
        NodeKind::Project { columns } => {
            for (_, expr) in columns {
                check_columns(expr, input, node)?;
            }
            Produced::Typed(columns)
        }
        NodeKind::Sink { schema, .. } => {
            if !schema.same_types(input) {
                return Err(PlanError::SinkSchema {
                    node: node.id,
                    expected: schema.clone(),
                    found: input.clone(),
                });
            }
            return Ok(());
        }
    };
    for edge in plan.outputs(node.id) {
        if let Some(expected) = produced.mismatch(&edge.schema) {
            return Err(PlanError::EdgeSchema {
                from: node.id,
                kind,
                to: edge.to,
                expected,
                found: edge.schema.clone(),
            });
        }
    }
    Ok(())
}

/// What a node produces.
enum Produced<'a> {
    /// This schema, nullability included.
    Exactly(RowSchema),
    /// Columns with these names and the types of these expressions. Their
    /// nullability is the one on the edge: an expression does not carry
    /// one.
    Typed(&'a [(String, TypedExpr)]),
}

impl Produced<'_> {
    /// The schema the node produces, if `found` is not it.
    fn mismatch(&self, found: &RowSchema) -> Option<RowSchema> {
        match self {
            Self::Exactly(schema) => (schema != found).then(|| schema.clone()),
            Self::Typed(columns) => {
                let expected = RowSchema::new(
                    columns
                        .iter()
                        .enumerate()
                        .map(|(i, (name, expr))| {
                            let nullable = found.columns.get(i).is_none_or(|c| c.nullable);
                            Column::new(name.clone(), expr.data_type, nullable)
                        })
                        .collect(),
                );
                (expected != *found).then_some(expected)
            }
        }
    }
}

/// Checks that every column `expr` reads is in `input`, with the type
/// `expr` gives it.
fn check_columns(expr: &TypedExpr, input: &RowSchema, node: &Node) -> Result<(), PlanError> {
    for (index, ty) in expr.column_refs() {
        let Some(column) = input.columns.get(index) else {
            return Err(PlanError::UnknownColumn {
                node: node.id,
                kind: node.kind.name(),
                index,
                columns: input.columns.len(),
            });
        };
        if column.ty != ty {
            return Err(PlanError::ColumnType {
                node: node.id,
                kind: node.kind.name(),
                index,
                input: column.ty,
                expr: ty,
            });
        }
    }
    Ok(())
}
