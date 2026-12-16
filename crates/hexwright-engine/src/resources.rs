//! Resource kinds and multisets of resources.

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum Resource {
    Brick = 0,
    Lumber = 1,
    Wool = 2,
    Grain = 3,
    Ore = 4,
}

impl Resource {
    pub const ALL: [Resource; 5] = [
        Resource::Brick,
        Resource::Lumber,
        Resource::Wool,
        Resource::Grain,
        Resource::Ore,
    ];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn from_index(i: usize) -> Resource {
        Resource::ALL[i]
    }
}

/// A multiset of resources: how many of each kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ResourceSet(pub [u8; 5]);

impl ResourceSet {
    pub const EMPTY: ResourceSet = ResourceSet([0; 5]);

    pub const fn new(brick: u8, lumber: u8, wool: u8, grain: u8, ore: u8) -> Self {
        ResourceSet([brick, lumber, wool, grain, ore])
    }

    pub fn single(r: Resource, n: u8) -> Self {
        let mut s = ResourceSet::EMPTY;
        s.0[r.index()] = n;
        s
    }

    pub fn get(&self, r: Resource) -> u8 {
        self.0[r.index()]
    }

    pub fn set(&mut self, r: Resource, n: u8) {
        self.0[r.index()] = n;
    }

    pub fn total(&self) -> u32 {
        self.0.iter().map(|&x| x as u32).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.0.iter().all(|&x| x == 0)
    }

    pub fn contains(&self, other: &ResourceSet) -> bool {
        self.0.iter().zip(other.0.iter()).all(|(a, b)| a >= b)
    }

    /// True if no resource kind appears in both sets.
    pub fn disjoint(&self, other: &ResourceSet) -> bool {
        self.0
            .iter()
            .zip(other.0.iter())
            .all(|(a, b)| *a == 0 || *b == 0)
    }

    pub fn add(&mut self, other: &ResourceSet) {
        for i in 0..5 {
            self.0[i] += other.0[i];
        }
    }

    /// Panics if `other` is not contained in `self`; callers check first.
    pub fn sub(&mut self, other: &ResourceSet) {
        for i in 0..5 {
            self.0[i] = self.0[i]
                .checked_sub(other.0[i])
                .expect("resource underflow");
        }
    }
}

impl fmt::Display for ResourceSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names = ["brick", "lumber", "wool", "grain", "ore"];
        let parts: Vec<String> = self
            .0
            .iter()
            .zip(names)
            .filter(|(n, _)| **n > 0)
            .map(|(n, name)| format!("{n} {name}"))
            .collect();
        if parts.is_empty() {
            write!(f, "nothing")
        } else {
            write!(f, "{}", parts.join(", "))
        }
    }
}

pub const ROAD_COST: ResourceSet = ResourceSet::new(1, 1, 0, 0, 0);
pub const SETTLEMENT_COST: ResourceSet = ResourceSet::new(1, 1, 1, 1, 0);
pub const CITY_COST: ResourceSet = ResourceSet::new(0, 0, 0, 2, 3);
pub const DEV_CARD_COST: ResourceSet = ResourceSet::new(0, 0, 1, 1, 1);
/// Cards of each resource in the bank at the start of a game.
pub const BANK_PER_RESOURCE: u8 = 19;
