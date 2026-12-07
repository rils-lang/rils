//! A row is one match arm. Specializing a constructor keeps its fields in
//! the same row, so matches on different fields cannot lose their correlation.
use super::{Checker, Type};
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Form {
    Unit,
    Tuple,
    TupleLiteral,
    Array,
    Record,
}

#[derive(Clone)]
pub(super) struct Constructor {
    pub name: String,
    pub form: Form,
    pub fields: Vec<(String, Type)>,
}

impl Constructor {
    pub(super) fn unit(name: String) -> Self {
        Self {
            name,
            form: Form::Unit,
            fields: Vec::new(),
        }
    }

    fn display(&self, arguments: &[String]) -> String {
        match self.form {
            Form::Unit => self.name.clone(),
            Form::Tuple => format!("{}({})", self.name, arguments.join(", ")),
            Form::TupleLiteral => {
                if arguments.len() == 1 {
                    format!("({},)", arguments[0])
                } else {
                    format!("({})", arguments.join(", "))
                }
            }
            Form::Array => format!("[{}]", arguments.join(", ")),
            Form::Record => {
                let fields = self
                    .fields
                    .iter()
                    .zip(arguments)
                    .map(|((name, _), value)| format!("{name}: {value}"))
                    .collect::<Vec<_>>();
                format!("{} {{ {} }}", self.name, fields.join(", "))
            }
        }
    }
}

#[derive(Clone)]
pub(super) enum Cover {
    Any,
    Case(Constructor, Vec<Cover>),
}

impl Cover {
    fn covers(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Any, _) => true,
            (Self::Case(left, fields), Self::Case(right, other)) => {
                left.name == right.name
                    && fields.len() == other.len()
                    && fields.iter().zip(other).all(|(a, b)| a.covers(b))
            }
            _ => false,
        }
    }

    fn display(&self) -> String {
        match self {
            Self::Any => "_".into(),
            Self::Case(ctor, fields) => {
                ctor.display(&fields.iter().map(Self::display).collect::<Vec<_>>())
            }
        }
    }

    fn fields_for(&self, ctor: &Constructor) -> Option<Vec<&Cover>> {
        match self {
            Self::Any => Some(vec![&Cover::Any; ctor.fields.len()]),
            Self::Case(head, fields) if head.name == ctor.name => Some(fields.iter().collect()),
            Self::Case(..) => None,
        }
    }
}

/// Index outer constructors so unrelated arms (in particular scalar literals)
/// never have to be compared when checking reachability.
#[derive(Default)]
pub(super) struct MatchCoverage {
    cases: HashMap<String, Vec<Vec<Cover>>>,
    catch_all: bool,
}

impl MatchCoverage {
    pub(super) fn is_reachable(&self, checker: &Checker<'_>, pattern: &Cover, ty: &Type) -> bool {
        if self.catch_all {
            return false;
        }
        match pattern {
            Cover::Case(ctor, fields) => self.uncovered_fields(checker, ctor, fields).is_some(),
            Cover::Any => !self
                .missing(checker, ty)
                .is_some_and(|missing| missing.is_empty()),
        }
    }

    pub(super) fn insert(&mut self, checker: &Checker<'_>, pattern: Cover, ty: &Type) -> bool {
        if self.catch_all {
            return false;
        }
        match pattern {
            Cover::Case(ctor, fields) => {
                if self.uncovered_fields(checker, &ctor, &fields).is_none() {
                    return false;
                }
                self.cases.entry(ctor.name).or_default().push(fields);
            }
            Cover::Any => {
                if self
                    .missing(checker, ty)
                    .is_some_and(|missing| missing.is_empty())
                {
                    return false;
                }
                self.catch_all = true;
            }
        }
        true
    }

    /// One witness for each incomplete outer constructor; open domains need a catch-all.
    pub(super) fn missing(&self, checker: &Checker<'_>, ty: &Type) -> Option<Vec<String>> {
        if self.catch_all {
            return Some(vec![]);
        }
        Some(
            checker
                .constructors(ty)?
                .into_iter()
                .filter_map(|ctor| {
                    let fields = (0..ctor.fields.len())
                        .map(|_| Cover::Any)
                        .collect::<Vec<_>>();
                    self.uncovered_fields(checker, &ctor, &fields)
                        .map(|witness| ctor.display(&witness))
                })
                .collect(),
        )
    }

    fn uncovered_fields(
        &self,
        checker: &Checker<'_>,
        ctor: &Constructor,
        fields: &[Cover],
    ) -> Option<Vec<String>> {
        let rows = self
            .cases
            .get(&ctor.name)
            .into_iter()
            .flatten()
            .map(|arm| arm.iter().collect())
            .collect::<Vec<_>>();
        let query = fields
            .iter()
            .zip(ctor.fields.iter().map(|(_, ty)| ty))
            .collect::<Vec<_>>();
        checker.witness(&rows, &query)
    }
}

impl Checker<'_> {
    fn witness(&self, rows: &[Vec<&Cover>], query: &[(&Cover, &Type)]) -> Option<Vec<String>> {
        let Some(first) = rows.first() else {
            return Some(query.iter().map(|(pattern, _)| pattern.display()).collect());
        };
        if rows.iter().any(|row| {
            row.iter()
                .zip(query)
                .all(|(pattern, (candidate, _))| pattern.covers(candidate))
        }) {
            return None;
        }
        // Only inspect columns tested by an arm. Wildcard fields, even on
        // recursive types, need no expansion. Empty rows cover an empty query.
        let column = first.iter().position(|p| matches!(p, Cover::Case(..)))?;
        let (candidate, ty) = query[column];
        if let Cover::Case(ctor, _) = candidate {
            return self.constructor_witness(rows, query, column, ctor);
        }
        if let Some(domain) = self.constructors(ty) {
            // For an absent constructor only wildcard rows apply. If those
            // cover the remaining columns, they do so for every constructor.
            if let Some(absent) = domain.iter().find(|ctor| {
                !rows.iter().any(
                    |row| matches!(row[column], Cover::Case(head, _) if head.name == ctor.name),
                )
            }) {
                return self.constructor_witness(rows, query, column, absent);
            }
            return domain
                .iter()
                .find_map(|ctor| self.constructor_witness(rows, query, column, ctor));
        }

        // A finite set of literals cannot exhaust an open scalar domain.
        let defaults = rows
            .iter()
            .filter(|row| matches!(row[column], Cover::Any))
            .map(|row| without(row, column))
            .collect::<Vec<_>>();
        let mut witness = self.witness(&defaults, &without(query, column))?;
        witness.insert(column, "_".into());
        Some(witness)
    }

    fn constructor_witness(
        &self,
        rows: &[Vec<&Cover>],
        query: &[(&Cover, &Type)],
        column: usize,
        ctor: &Constructor,
    ) -> Option<Vec<String>> {
        let rows = rows
            .iter()
            .filter_map(|row| {
                let fields = row[column].fields_for(ctor)?;
                let mut specialized = without(row, column);
                specialized.extend(fields);
                Some(specialized)
            })
            .collect::<Vec<_>>();
        let mut specialized = without(query, column);
        let rest = specialized.len();
        specialized.extend(
            query[column]
                .0
                .fields_for(ctor)?
                .into_iter()
                .zip(ctor.fields.iter().map(|(_, ty)| ty)),
        );
        let mut witness = self.witness(&rows, &specialized)?;
        let fields = witness.split_off(rest);
        witness.insert(column, ctor.display(&fields));
        Some(witness)
    }
}

fn without<T: Copy>(columns: &[T], index: usize) -> Vec<T> {
    columns[..index]
        .iter()
        .chain(&columns[index + 1..])
        .copied()
        .collect()
}
