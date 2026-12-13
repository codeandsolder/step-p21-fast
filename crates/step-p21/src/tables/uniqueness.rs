//! Aggregate equality without expanding a shared defined-value graph.
use super::{AttributeSlot, domain::ValueKey, numeric::NumericContext};
use crate::{
    ast::Name,
    error::{Error, Result},
};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
};

/// Check known inline values immediately, retaining only an aggregate with
/// a value-dependent comparison for deferred graph validation.
pub(super) struct UniqueKeys<'a> {
    known: HashMap<ValueKey<'a>, usize>,
    indirect: Vec<(usize, ValueKey<'a>)>,
}

impl<'a> UniqueKeys<'a> {
    pub(super) fn new(unique: bool, capacity: usize) -> Self {
        Self {
            known: if unique {
                HashMap::with_capacity(capacity)
            } else {
                HashMap::new()
            },
            indirect: Vec::new(),
        }
    }

    pub(super) fn insert(
        &mut self,
        index: usize,
        key: ValueKey<'a>,
    ) -> Result<()> {
        if key.indirect() {
            self.indirect.push((index, key));
        } else if self.known.insert(key, index).is_some() {
            return Err(Error::DuplicateAggregateElement(index));
        }
        Ok(())
    }

    pub(super) fn finish(self, context: Option<&dyn NumericContext>) {
        if self.indirect.is_empty() {
            return;
        }
        if let Some(context) = context {
            let mut keys: Vec<_> = self
                .known
                .into_iter()
                .map(|(key, index)| (index, key.into_owned()))
                .chain(
                    self.indirect
                        .into_iter()
                        .map(|(index, key)| (index, key.into_owned())),
                )
                .collect();
            keys.sort_unstable_by_key(|(index, _)| *index);
            context.unique_values(keys);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct UniqueCheck {
    pub source: u64,
    pub slot: Option<AttributeSlot>,
    pub keys: Vec<(usize, ValueKey<'static>)>,
}

/// Lookup returns a canonical payload key, an entity identity, an
/// indeterminate value, or a reference still awaiting its target.
pub(super) enum KeyTarget {
    Entity,
    Value(Option<ValueKey<'static>>),
    Pending,
}

/// Interned child IDs represent structural equality exactly. Unlike hashing
/// an expanded recursive key, a shared subgraph is visited only once.
#[derive(PartialEq, Eq, Hash)]
enum Node {
    Leaf(ValueKey<'static>),
    Typed(Cow<'static, str>, usize),
    Aggregate(bool, Vec<usize>),
}

enum Frame {
    Visit(ValueKey<'static>),
    Typed(Cow<'static, str>),
    Aggregate { unordered: bool, count: usize },
    Reference(u64),
}

#[derive(Default)]
struct Interner {
    nodes: HashMap<Node, usize>,
    references: HashMap<u64, Option<usize>>,
    active: HashSet<u64>,
    missing: Option<Name>,
}

impl Interner {
    fn intern(&mut self, node: Node) -> usize {
        let next = self.nodes.len();
        *self.nodes.entry(node).or_insert(next)
    }

    fn lookup_reference(
        &mut self,
        name: Cow<'static, Name>,
        lookup: &impl Fn(&Name) -> Result<KeyTarget>,
        frames: &mut Vec<Frame>,
        results: &mut Vec<Option<usize>>,
    ) -> Result<()> {
        let Name::Entity(id) = *name else {
            self.remember_missing(name.into_owned());
            results.push(None);
            return Ok(());
        };
        if let Some(key) = self.references.get(&id) {
            results.push(*key);
            return Ok(());
        }
        match lookup(&name)? {
            KeyTarget::Entity => {
                let key = self.intern(Node::Leaf(ValueKey::Reference(name)));
                self.references.insert(id, Some(key));
                results.push(Some(key));
            }
            KeyTarget::Value(Some(key)) => {
                if !self.active.insert(id) {
                    return Err(Error::CyclicDefinedValue(id));
                }
                frames.push(Frame::Reference(id));
                frames.push(Frame::Visit(key));
            }
            KeyTarget::Value(None) => {
                self.references.insert(id, None);
                results.push(None);
            }
            KeyTarget::Pending => {
                self.references.insert(id, None);
                self.remember_missing(name.into_owned());
                results.push(None);
            }
        }
        Ok(())
    }

    fn remember_missing(&mut self, name: Name) {
        if self.missing.as_ref().is_none_or(|current| &name < current) {
            self.missing = Some(name);
        }
    }

    fn resolve(
        &mut self,
        key: ValueKey<'static>,
        lookup: &impl Fn(&Name) -> Result<KeyTarget>,
    ) -> Result<Option<usize>> {
        let mut frames = vec![Frame::Visit(key)];
        let mut results = Vec::new();
        while let Some(frame) = frames.pop() {
            match frame {
                Frame::Visit(ValueKey::Indirect(name)) => self
                    .lookup_reference(
                        name,
                        lookup,
                        &mut frames,
                        &mut results,
                    )?,
                Frame::Visit(ValueKey::Aggregate { unordered, keys }) => {
                    frames.push(Frame::Aggregate {
                        unordered,
                        count: keys.len(),
                    });
                    frames.extend(keys.into_iter().rev().map(Frame::Visit));
                }
                Frame::Visit(ValueKey::Typed(name, key)) => {
                    frames.push(Frame::Typed(name));
                    frames.push(Frame::Visit(*key));
                }
                Frame::Visit(key) => {
                    results.push(Some(self.intern(Node::Leaf(key))));
                }
                Frame::Typed(name) => {
                    let child = pop_key(&mut results)?;
                    results
                        .push(child.map(|child| {
                            self.intern(Node::Typed(name, child))
                        }));
                }
                Frame::Aggregate { unordered, count } => {
                    let start = results.len().checked_sub(count).ok_or(
                        Error::DomainShape("aggregate equality stack"),
                    )?;
                    let children: Option<Vec<_>> =
                        results.drain(start..).collect();
                    results.push(children.map(|mut children| {
                        if unordered {
                            children.sort_unstable();
                        }
                        self.intern(Node::Aggregate(unordered, children))
                    }));
                }
                Frame::Reference(id) => {
                    self.active.remove(&id);
                    let child = pop_key(&mut results)?;
                    // Cache unresolved and indeterminate subgraphs too;
                    // a pending dependency is recorded for the whole attempt.
                    self.references.insert(id, child);
                    results.push(child);
                }
            }
        }
        pop_key(&mut results)
    }
}

fn pop_key(results: &mut Vec<Option<usize>>) -> Result<Option<usize>> {
    results
        .pop()
        .ok_or(Error::DomainShape("value equality stack"))
}

impl UniqueCheck {
    /// Returns one unresolved dependency, if any. Reschedule only when that
    /// target arrives; all known pairs are still checked on every attempt.
    pub(super) fn validate(
        &self,
        lookup: impl Fn(&Name) -> Result<KeyTarget>,
    ) -> Result<Option<Name>> {
        let mut interner = Interner::default();
        let mut seen = HashSet::with_capacity(self.keys.len());
        for (index, key) in &self.keys {
            if let Some(key) = interner.resolve(key.clone(), &lookup)?
                && !seen.insert(key)
            {
                return Err(Error::ReferencedAggregateDuplicate {
                    source_id: self.source,
                    slot: self.slot,
                    index: *index,
                });
            }
        }
        Ok(interner.missing)
    }
}
