//! Stages with other stages in them, which give rows too (FLW-12).

use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use indexmap::IndexMap;
use rado_bot::Field;
use rado_bot::stage::{Join, Matched};
use serde_json::{Map, Value};

use super::order::key;
use super::way::{Place, Way};
use super::work::Row;
use super::{Answers, Chain, Running, Shared, StageCount, StageState, Tell};
use crate::run::Result;

/// The stage `merge`: its sources, one after the other. A later one starts once those before it
/// have no more rows, so nothing runs that nobody needs.
pub struct MergeSource<'f> {
    pub id: std::sync::Arc<str>,
    /// The fields that any of them gives.
    fields: &'f IndexMap<String, Field>,
    chains: Vec<Chain<'f>>,
    /// Which one gives rows now.
    at: usize,
    went: u64,
    pub ready: VecDeque<Row>,
}

impl<'f> MergeSource<'f> {
    pub fn new(id: &str, fields: &'f IndexMap<String, Field>, chains: Vec<Chain<'f>>) -> Self {
        Self {
            id: id.into(),
            fields,
            chains,
            at: 0,
            went: 0,
            ready: VecDeque::new(),
        }
    }

    pub fn is_over(&self) -> bool {
        self.at == self.chains.len()
    }

    pub fn counts(&self, counts: &mut Vec<StageCount>) {
        self.chains.iter().for_each(|chain| chain.counts(counts));
        counts.push(StageCount {
            stage: self.id.to_string(),
            came: None,
            went: self.went,
            dropped: 0,
            time: Duration::ZERO,
            state: StageState::of(self.is_over(), self.went > 0),
        });
    }

    pub fn end(&mut self) {
        self.chains.iter_mut().for_each(Chain::end);
        self.ready.clear();
        self.at = self.chains.len();
    }

    pub async fn close(&mut self) {
        for chain in &mut self.chains {
            Box::pin(chain.close()).await;
        }
    }

    pub async fn pull(&mut self, shared: &Shared, tell: &mut Tell<'_>) -> Result<()> {
        let Some(chain) = self.chains.get_mut(self.at) else {
            return Ok(());
        };
        let Some(mut row) = Box::pin(chain.next(shared, tell)).await? else {
            self.at += 1;
            return Ok(());
        };
        for name in self.fields.keys() {
            if !row.contains_key(name) {
                row.insert(name.clone(), Value::Null);
            }
        }
        if shared.tracing.is_some() {
            row.way.pass(&self.id, Place::Row(self.went));
        }
        self.went += 1;
        self.ready.push_back(row);
        Ok(())
    }
}

/// The stage `join`, with the chain of the rows that came in and that of the other source.
pub struct JoinSource<'f> {
    pub running: Running<'f>,
    before: Box<Chain<'f>>,
    other: Box<Chain<'f>>,
    /// Whether all rows of the other source are there.
    is_filled: bool,
}

impl<'f> JoinSource<'f> {
    pub fn new(running: Running<'f>, before: Chain<'f>, other: Chain<'f>) -> Self {
        Self {
            running,
            before: Box::new(before),
            other: Box::new(other),
            is_filled: false,
        }
    }

    pub fn counts(&self, counts: &mut Vec<StageCount>) {
        self.before.counts(counts);
        self.other.counts(counts);
        counts.push(self.running.count());
    }

    pub fn end(&mut self) {
        self.before.end();
        self.other.end();
        self.running.ready.clear();
        self.running.is_over = true;
    }

    pub async fn close(&mut self) {
        Box::pin(self.before.close()).await;
        Box::pin(self.other.close()).await;
    }

    pub async fn pull(&mut self, shared: &Shared, tell: &mut Tell<'_>) -> Result<()> {
        while !self.is_filled {
            match Box::pin(self.other.next(shared, tell)).await? {
                Some(row) => self.running.work.keep(row),
                None => self.is_filled = true,
            }
        }
        match Box::pin(self.before.next(shared, tell)).await? {
            Some(row) => self.running.take(row, Answers::default(), shared, tell),
            None => {
                self.running.is_over = true;
                Ok(())
            }
        }
    }
}

/// The rows of the other source of a `join`, by what must be equal.
pub struct Matches<'f> {
    join: &'f Join,
    /// The fields to take: their new names, and those that the other source has.
    fields: Vec<(&'f str, &'f str)>,
    rows: HashMap<String, Vec<Row>>,
}

impl<'f> Matches<'f> {
    /// `there` are the fields that the other source gives.
    pub fn new(join: &'f Join, there: Option<&'f IndexMap<String, Field>>) -> Self {
        let fields = match &join.fields {
            _ if join.only == Some(Matched::Unmatched) => Vec::new(),
            Some(names) => {
                let names = names.0.iter();
                names.map(|(a, b)| (a.as_str(), b.as_str())).collect()
            }
            None => {
                let is_key = |name: &&String| join.by.0.values().any(|by| by == *name);
                let others = there
                    .into_iter()
                    .flat_map(IndexMap::keys)
                    .filter(|name| !is_key(name));
                others.map(|name| (name.as_str(), name.as_str())).collect()
            }
        };
        Self {
            join,
            fields,
            rows: HashMap::new(),
        }
    }

    /// What must be equal, or `None` if some of it is null, which is equal to nothing.
    fn key<'n>(row: &Row, names: impl Iterator<Item = &'n String>) -> Option<String> {
        let values = names.map(|name| row.get(name).filter(|value| !value.is_null()));
        Some(key(values.collect::<Option<Vec<_>>>()?))
    }

    /// Keeps what is needed of a row of the other source.
    pub fn keep(&mut self, mut row: Row) {
        // It is not a row of the flow any more.
        std::mem::take(&mut row.tickets).done();
        let Some(key) = Self::key(&row, self.join.by.0.values()) else {
            return;
        };
        let rows = self.rows.entry(key).or_default();
        // The first is enough, unless all are wanted.
        if rows.is_empty() || self.join.into.is_some() {
            let found = self.fields.iter().map(|(name, there)| {
                let value = row.fields.get(*there).cloned();
                ((*name).to_owned(), value.unwrap_or_default())
            });
            row.fields = found.collect();
            rows.push(row);
        }
    }

    /// The row with what matches it, unless it does not go on.
    pub fn add_to(&self, mut row: Row) -> Option<Row> {
        let key = Self::key(&row, self.join.by.0.keys());
        let found = key.and_then(|key| self.rows.get(&key));
        match self.join.only {
            Some(Matched::Matched) if found.is_none() => return None,
            Some(Matched::Unmatched) if found.is_some() => return None,
            _ => {}
        }
        let found = found.map(Vec::as_slice).unwrap_or_default();
        row.way.join(found.iter().map(|row| &row.way));
        match (&self.join.into, found.first()) {
            (Some(into), _) => {
                let items = found.iter().map(|row| Value::Object(row.fields.clone()));
                row.insert(into.clone(), items.collect());
            }
            (None, Some(first)) => row.extend(first.fields.clone()),
            (None, None) => {
                let names = self.fields.iter();
                let nulls = names.map(|(name, _)| ((*name).to_owned(), Value::Null));
                row.extend(nulls.collect::<Map<_, _>>());
            }
        }
        Some(row)
    }
}

impl Way {
    /// Adds the ways of the rows that were joined to it in the last stage.
    fn join<'w>(&mut self, others: impl Iterator<Item = &'w Way>) {
        self.change(|place| {
            if let Place::Row(row) = *place {
                *place = Place::Joined(row, others.take(super::way::MEMBERS).cloned().collect());
            }
        });
    }
}
