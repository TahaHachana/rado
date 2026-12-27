//! The way that a row took through the stages (FLW-18).

use std::sync::Arc;

use serde::ser::{SerializeMap, SerializeSeq};
use serde::{Serialize, Serializer};
use serde_json::Value;

/// How many rows of a group, or that were joined to one, are noted.
pub const MEMBERS: usize = 20;

/// Where a row came through, up to now. Empty if no trace is kept.
#[derive(Debug, Clone, Default)]
pub struct Way(Option<Arc<Mark>>);

/// A stage on the way.
#[derive(Debug, Clone)]
struct Mark {
    stage: Arc<str>,
    place: Place,
    before: Way,
}

/// What a row was in a stage. All numbers are from 0.
#[derive(Debug, Clone)]
pub enum Place {
    /// The number of the row there.
    Row(u64),
    /// An item of the list in a row.
    Item(u64, u64),
    /// What a run of a bot gave: the row that it was for, the run, and which of its rows this is, or
    /// none if it has them all or the run failed.
    Run(Option<u64>, Option<Arc<str>>, Option<u64>),
    /// The number of the row, with the ways of the first that were joined to it.
    Joined(u64, Vec<Way>),
    /// So many rows, with the ways of the first.
    Group(u64, Vec<Way>),
    /// All of the way up to there, as the trace of an earlier run has it.
    Kept(Vec<Value>),
}

impl Way {
    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    /// Goes on through a stage.
    pub fn pass(&mut self, stage: &Arc<str>, place: Place) {
        let before = std::mem::take(self);
        let stage = stage.clone();
        self.0 = Some(Arc::new(Mark {
            stage,
            place,
            before,
        }));
    }

    /// The way that a row had in an earlier run, up to `stage`.
    pub fn kept(stage: &Arc<str>, marks: Vec<Value>) -> Self {
        let mut way = Self::default();
        way.pass(stage, Place::Kept(marks));
        way
    }

    /// Says which item of the row in the last stage it is.
    pub fn item(&mut self, number: usize) {
        self.change(|place| {
            if let Place::Row(row) = *place {
                *place = Place::Item(row, number as u64);
            }
        });
    }

    /// Changes what it is in the last stage, if there is a trace.
    pub fn change(&mut self, change: impl FnOnce(&mut Place)) {
        if let Some(mark) = &mut self.0 {
            change(&mut Arc::make_mut(mark).place);
        }
    }
}

/// The rows of a group.
#[derive(Debug, Default)]
pub struct Members {
    count: u64,
    first: Vec<Way>,
}

impl Members {
    pub fn add(&mut self, way: &Way) {
        self.count += 1;
        if self.first.len() < MEMBERS && !way.is_empty() {
            self.first.push(way.clone());
        }
    }

    /// The way of the row for all of them. The stage is the one that they came to last.
    pub fn end(self) -> Way {
        let stage = self.first.first().and_then(|way| way.0.as_ref());
        let Some(stage) = stage.map(|mark| mark.stage.clone()) else {
            return Way::default();
        };
        let mut way = Way::default();
        way.pass(&stage, Place::Group(self.count, self.first));
        way
    }
}

/// A list of the stages, from the first.
impl Serialize for Way {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut marks = Vec::new();
        let mut way = self;
        while let Some(mark) = &way.0 {
            marks.push(&**mark);
            way = &mark.before;
        }
        let mut list = serializer.serialize_seq(None)?;
        for mark in marks.into_iter().rev() {
            match &mark.place {
                Place::Kept(marks) => {
                    for mark in marks {
                        list.serialize_element(mark)?;
                    }
                }
                _ => list.serialize_element(mark)?,
            }
        }
        list.end()
    }
}

impl Serialize for Mark {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("stage", &*self.stage)?;
        match &self.place {
            Place::Row(row) => map.serialize_entry("row", row)?,
            Place::Item(row, item) => {
                map.serialize_entry("row", row)?;
                map.serialize_entry("item", item)?;
            }
            Place::Run(row, run, out) => {
                if let Some(row) = row {
                    map.serialize_entry("row", row)?;
                }
                if let Some(run) = run {
                    map.serialize_entry("run", &**run)?;
                }
                if let Some(out) = out {
                    map.serialize_entry("out", out)?;
                }
            }
            Place::Joined(row, others) => {
                map.serialize_entry("row", row)?;
                map.serialize_entry("with", others)?;
            }
            // The way has these one by one.
            Place::Kept(_) => {}
            Place::Group(rows, first) => {
                map.serialize_entry("rows", rows)?;
                map.serialize_entry("from", first)?;
            }
        }
        map.end()
    }
}
