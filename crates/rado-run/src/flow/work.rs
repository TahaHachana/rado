//! What the stages do that need no browser (FLW-8 to FLW-11).

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

use rado_bot::stage::{
    Direction, Group, OnRowError, Set, SetField, SortBy, Split, Stage, Summary, Test,
    Work as Defined,
};
use rado_bot::{Gives, Reference, Text};
use serde_json::{Map, Number, Value};

use super::order::{Rank, compare, key};
use super::script::Answers;
use super::sources::Matches;
use super::store::{StoreFile, Storing, Tickets};
use super::way::{Members, Way};
use crate::clean;
use crate::condition::equal;
use crate::convert::convert;
use crate::error::Error;
use crate::run::{Result, fill, fill_text};

/// A row on its way through the stages.
#[derive(Debug, Clone, Default)]
pub struct Row {
    pub fields: Map<String, Value>,
    pub way: Way,
    /// Those of the `store` stages that it came through.
    pub tickets: Tickets,
}

impl Row {
    pub fn new() -> Self {
        Self::default()
    }
}

impl From<Map<String, Value>> for Row {
    fn from(fields: Map<String, Value>) -> Self {
        Self {
            fields,
            ..Self::default()
        }
    }
}

impl Deref for Row {
    type Target = Map<String, Value>;

    fn deref(&self) -> &Self::Target {
        &self.fields
    }
}

impl DerefMut for Row {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.fields
    }
}

/// What is the same for all rows of a run.
#[derive(Debug)]
pub struct Values {
    pub inputs: Map<String, Value>,
    pub id: String,
    pub time: String,
}

impl Values {
    pub fn of(&self, reference: &Reference, row: &Row) -> Value {
        match reference {
            Reference::Input(name) => self.inputs.get(name).cloned().unwrap_or_default(),
            Reference::Row(name) => row.get(name).cloned().unwrap_or_default(),
            Reference::RunId => self.id.as_str().into(),
            Reference::RunTime => self.time.as_str().into(),
            // Checked when the flow was read.
            _ => Value::Null,
        }
    }
}

/// A row that came through a stage, or why it did not.
pub struct Took<'t> {
    /// The rows that go on.
    pub out: &'t mut Vec<Row>,
    /// What was passed over.
    pub errors: &'t mut Vec<Error>,
    pub on_error: OnRowError,
}

impl Took<'_> {
    /// Passes over an error if it may. Returns whether the row goes on.
    pub fn pass(&mut self, error: Error) -> Result<bool> {
        if self.on_error == OnRowError::Fail {
            return Err(error);
        }
        self.errors.push(error);
        Ok(self.on_error == OnRowError::Continue)
    }
}

/// A stage at work.
pub enum Work<'f> {
    Set(&'f Set),
    Filter(&'f Test),
    Unique {
        by: &'f [String],
        seen: HashSet<String>,
    },
    Split(&'f Split),
    Sort {
        by: &'f [SortBy],
        rows: Vec<(Vec<Option<Rank>>, Row)>,
    },
    Group {
        group: &'f Group,
        /// Where each group is in `groups`.
        places: HashMap<String, usize>,
        groups: Vec<(Row, Vec<Sum>, Members)>,
    },
    Limit {
        left: u32,
    },
    Join(Matches<'f>),
    Store(Storing<'f>),
}

impl<'f> Work<'f> {
    pub fn new(
        stage: &'f Stage,
        values: &Values,
        store: Option<&Arc<StoreFile>>,
        gives: &'f Gives,
    ) -> Result<Self> {
        Ok(match &stage.work {
            Defined::Set(set) => Self::Set(set),
            Defined::Filter(filter) => Self::Filter(&filter.when),
            Defined::Unique(unique) => Self::Unique {
                by: &unique.by,
                seen: HashSet::new(),
            },
            Defined::Split(split) => Self::Split(split),
            Defined::Sort(sort) => Self::Sort {
                by: &sort.by,
                rows: Vec::new(),
            },
            Defined::Group(group) => Self::Group {
                group,
                places: HashMap::new(),
                groups: Vec::new(),
            },
            Defined::Limit(limit) => {
                let max = limit.max.fill(|r| Ok(values.of(r, &Row::new())));
                Self::Limit {
                    left: max.map_err(Error::invalid_value)?.get(),
                }
            }
            Defined::Join(join) => {
                let last = join.stages.last();
                let there = last.and_then(|stage| gives.get(&stage.common.id.0));
                Self::Join(Matches::new(join, there))
            }
            Defined::Store(work) => {
                Self::Store(Storing::new(&stage.common.id.0, work, store.cloned()))
            }
            Defined::RunBot(_) | Defined::Read(_) | Defined::Merge(_) => {
                unreachable!("these give rows, and take none")
            }
        })
    }

    /// Whether no more rows are needed.
    pub fn is_full(&self) -> bool {
        matches!(self, Self::Limit { left: 0 })
    }

    /// Takes a row, and gives those that go on.
    pub fn take(
        &mut self,
        mut row: Row,
        answers: Answers<'_>,
        values: &Values,
        took: &mut Took<'_>,
    ) -> Result<()> {
        match self {
            Self::Set(set) => {
                let mut found = Vec::with_capacity(set.fields.len());
                for (name, field) in &set.fields {
                    let value = work_out(name, &field.0, &row, answers, values);
                    let value = value.map_err(|e| e.fact("field", name.as_str()));
                    found.push(match value {
                        Ok(value) => value,
                        Err(e) => match took.pass(e)? {
                            true => Value::Null,
                            false => return Ok(()),
                        },
                    });
                }
                for (name, value) in set.fields.keys().zip(found) {
                    match row.get_mut(name) {
                        Some(old) => *old = value,
                        None => {
                            row.insert(name.clone(), value);
                        }
                    }
                }
                took.out.push(row);
            }
            Self::Filter(when) => {
                let goes_on = match holds(when, &row, answers, values) {
                    Ok(holds) => holds,
                    Err(e) => took.pass(e)?,
                };
                if goes_on {
                    took.out.push(row);
                }
            }
            Self::Unique { by, seen } => {
                if seen.insert(key_of(&row, by)) {
                    took.out.push(row);
                }
            }
            Self::Split(split) => {
                let list = row.shift_remove(&split.field);
                let Some(Value::Array(items)) = list else {
                    return Ok(());
                };
                let to = split.to.as_ref();
                for (number, item) in items.into_iter().enumerate() {
                    let mut row = row.clone();
                    row.way.item(number);
                    match (to, item) {
                        (None, Value::Object(item)) => row.extend(item),
                        (to, item) => {
                            row.insert(to.unwrap_or(&split.field).clone(), item);
                        }
                    }
                    took.out.push(row);
                }
            }
            Self::Sort { by, rows } => {
                let ranks = by.iter().map(|by| Rank::of(field(&row, &by.field)));
                rows.push((ranks.collect(), row));
            }
            Self::Group {
                group,
                places,
                groups,
            } => {
                let place = places.entry(key_of(&row, &group.by)).or_insert_with(|| {
                    let by = group.by.iter();
                    let kept = by.map(|name| (name.clone(), field(&row, name).clone()));
                    let kept = Row::from(kept.collect::<Map<_, _>>());
                    let sums = group.fields.values().map(Sum::new).collect();
                    groups.push((kept, sums, Members::default()));
                    groups.len() - 1
                });
                let (group_row, sums, members) = &mut groups[*place];
                members.add(&row.way);
                group_row.tickets.add(std::mem::take(&mut row.tickets));
                for (summary, sum) in group.fields.values().zip(sums) {
                    let name = match summary {
                        Summary::Count => None,
                        Summary::Sum(name)
                        | Summary::Min(name)
                        | Summary::Max(name)
                        | Summary::Average(name)
                        | Summary::First(name)
                        | Summary::List(name) => Some(name),
                    };
                    sum.add(name.map(|name| field(&row, name)));
                }
            }
            Self::Join(matches) => took.out.extend(matches.add_to(row)),
            Self::Store(store) => took.out.extend(store.take(row)),
            Self::Limit { left } => {
                *left -= 1;
                took.out.push(row);
            }
        }
        Ok(())
    }

    /// What the person should know of the rows until now.
    pub fn warning(&self) -> Option<String> {
        match self {
            Self::Store(store) => store.warning(),
            _ => None,
        }
    }

    /// Keeps a row of the other source of `join`.
    pub fn keep(&mut self, row: Row) {
        if let Self::Join(matches) = self {
            matches.keep(row);
        }
    }

    /// Gives what was kept until the last row came.
    pub fn finish(&mut self, out: &mut Vec<Row>) {
        match self {
            Self::Sort { by, rows } => {
                let mut rows = std::mem::take(rows);
                rows.sort_by(|(a, _), (b, _)| {
                    let each = by.iter().zip(a.iter().zip(b));
                    let mut each = each.map(|(by, (a, b))| in_order(a, b, by.direction));
                    each.find(|order| order.is_ne()).unwrap_or(Ordering::Equal)
                });
                out.extend(rows.into_iter().map(|(_, row)| row));
            }
            Self::Group { group, groups, .. } => {
                for (mut row, sums, members) in std::mem::take(groups) {
                    let sums = sums.into_iter().map(Sum::end);
                    row.extend(group.fields.keys().cloned().zip(sums));
                    row.way = members.end();
                    out.push(row);
                }
            }
            _ => {}
        }
    }
}

/// Null comes last, whichever way the others go.
fn in_order(a: &Option<Rank>, b: &Option<Rank>, direction: Direction) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) => match direction {
            Direction::Asc => a.order(b),
            Direction::Desc => b.order(a),
        },
        (a, b) => a.is_none().cmp(&b.is_none()),
    }
}

fn field<'r>(row: &'r Row, name: &str) -> &'r Value {
    row.get(name).unwrap_or(&Value::Null)
}

fn key_of(row: &Row, by: &[String]) -> String {
    key(by.iter().map(|name| field(row, name)))
}

/// Works out a value that `set` puts in a field.
fn work_out(
    name: &str,
    set: &SetField,
    row: &Row,
    answers: Answers<'_>,
    values: &Values,
) -> Result<Value> {
    let value_of = |reference: &Reference| values.of(reference, row);
    let text = |text: &Text| fill_text(text, &value_of);
    let mut value = match (&set.value, &set.js) {
        (Some(value), _) => fill(value, &value_of)?,
        (None, Some(code)) => answers.of(&code.0)?,
        (None, None) => Value::Null,
    };
    if !set.clean.is_empty() {
        let change = |value| clean::apply(value, &set.clean, false, text);
        value = match value {
            Value::Array(items) => {
                let items = items.into_iter().map(change);
                Value::Array(items.collect::<Result<_>>()?)
            }
            value => change(value)?,
        };
    }
    match set.declared() {
        Some(field) => convert(&value, &field, name).map_err(super::mismatch),
        None => Ok(value),
    }
}

fn holds(test: &Test, row: &Row, answers: Answers<'_>, values: &Values) -> Result<bool> {
    let value_of = |reference: &Reference| values.of(reference, row);
    let pair = |a, b| -> Result<_> { Ok((fill(a, &value_of)?, fill(b, &value_of)?)) };
    Ok(match test {
        Test::Equals((a, b)) => {
            let (a, b) = pair(a, b)?;
            equal(&a, &b)
        }
        Test::AtMost((a, b)) => {
            let (a, b) = pair(a, b)?;
            compare(&a, &b)?.is_some_and(Ordering::is_le)
        }
        Test::AtLeast((a, b)) => {
            let (a, b) = pair(a, b)?;
            compare(&a, &b)?.is_some_and(Ordering::is_ge)
        }
        Test::Matches((text, pattern)) => pattern.0.is_match(&fill_text(text, &value_of)?),
        Test::Js(code) => answers.of(&code.0)? == true,
        Test::All(tests) => {
            for test in tests {
                if !holds(test, row, answers, values)? {
                    return Ok(false);
                }
            }
            true
        }
        Test::Any(tests) => {
            for test in tests {
                if holds(test, row, answers, values)? {
                    return Ok(true);
                }
            }
            false
        }
        Test::Not(test) => !holds(test, row, answers, values)?,
    })
}

/// A value of a group, while its rows come.
pub enum Sum {
    Count(u64),
    Total(Total),
    Average(Total, u64),
    /// The one that is most so in this direction.
    Most(Ordering, Option<(Rank, Value)>),
    First(Value),
    List(Vec<Value>),
}

/// Whole as long as all numbers are.
#[derive(Clone, Copy)]
pub enum Total {
    Whole(i64),
    Float(f64),
}

impl Total {
    fn add(&mut self, number: &Number) {
        *self = match (*self, number.as_i64()) {
            (Self::Whole(total), Some(number)) => match total.checked_add(number) {
                Some(total) => Self::Whole(total),
                None => Self::Float(total as f64 + number as f64),
            },
            (total, _) => Self::Float(total.float() + number.as_f64().unwrap_or_default()),
        };
    }

    fn float(self) -> f64 {
        match self {
            Self::Whole(total) => total as f64,
            Self::Float(total) => total,
        }
    }
}

impl Sum {
    fn new(summary: &Summary) -> Self {
        match summary {
            Summary::Count => Self::Count(0),
            Summary::Sum(_) => Self::Total(Total::Whole(0)),
            Summary::Average(_) => Self::Average(Total::Whole(0), 0),
            Summary::Min(_) => Self::Most(Ordering::Less, None),
            Summary::Max(_) => Self::Most(Ordering::Greater, None),
            Summary::First(_) => Self::First(Value::Null),
            Summary::List(_) => Self::List(Vec::new()),
        }
    }

    /// Adds the value of a row; `count` has none.
    fn add(&mut self, value: Option<&Value>) {
        if let Self::Count(count) = self {
            *count += 1;
        }
        let Some(value) = value.filter(|value| !value.is_null()) else {
            return;
        };
        match self {
            Self::Count(_) => {}
            Self::Total(total) => {
                if let Value::Number(number) = value {
                    total.add(number);
                }
            }
            Self::Average(total, count) => {
                if let Value::Number(number) = value {
                    total.add(number);
                    *count += 1;
                }
            }
            Self::Most(direction, most) => {
                if let Some(rank) = Rank::of(value)
                    && most
                        .as_ref()
                        .is_none_or(|(most, _)| rank.order(most) == *direction)
                {
                    *most = Some((rank, value.clone()));
                }
            }
            Self::First(first) => {
                if first.is_null() {
                    *first = value.clone();
                }
            }
            Self::List(list) => list.push(value.clone()),
        }
    }

    fn end(self) -> Value {
        match self {
            Self::Count(count) => count.into(),
            Self::Total(Total::Whole(total)) => total.into(),
            Self::Total(Total::Float(total)) => total.into(),
            Self::Average(_, 0) => Value::Null,
            Self::Average(total, count) => (total.float() / count as f64).into(),
            Self::Most(_, most) => most.map_or(Value::Null, |(_, value)| value),
            Self::First(first) => first,
            Self::List(list) => list.into(),
        }
    }
}
