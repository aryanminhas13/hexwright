//! A concrete board: terrain, number tokens and harbours on top of the topology.

use crate::resources::Resource;
use crate::rng::Rng;
use crate::topology::{topology, EdgeId, HexId, VertexId, NUM_HEXES, NUM_VERTICES};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Terrain {
    Hills,
    Forest,
    Pasture,
    Fields,
    Mountains,
    Desert,
}

impl Terrain {
    pub fn resource(self) -> Option<Resource> {
        match self {
            Terrain::Hills => Some(Resource::Brick),
            Terrain::Forest => Some(Resource::Lumber),
            Terrain::Pasture => Some(Resource::Wool),
            Terrain::Fields => Some(Resource::Grain),
            Terrain::Mountains => Some(Resource::Ore),
            Terrain::Desert => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Harbor {
    /// Trade any 3 identical cards for 1.
    Generic,
    /// Trade 2 of this resource for 1.
    Special(Resource),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Board {
    pub terrain: [Terrain; NUM_HEXES],
    /// Number token per hex; 0 on the desert.
    pub numbers: [u8; NUM_HEXES],
    pub harbors: Vec<(EdgeId, Harbor)>,
    pub vertex_harbor: [Option<Harbor>; NUM_VERTICES],
    /// Hexes carrying each dice total, indexed 0..=12.
    pub hexes_by_number: [Vec<HexId>; 13],
    pub desert: HexId,
}

const TERRAIN_DECK: [(Terrain, usize); 6] = [
    (Terrain::Hills, 3),
    (Terrain::Forest, 4),
    (Terrain::Pasture, 4),
    (Terrain::Fields, 4),
    (Terrain::Mountains, 3),
    (Terrain::Desert, 1),
];
const NUMBER_TOKENS: [u8; 18] = [2, 3, 3, 4, 4, 5, 5, 6, 6, 8, 8, 9, 9, 10, 10, 11, 11, 12];
/// Gaps between harbours along the 30 coastal edges.
const HARBOR_GAPS: [usize; 9] = [3, 3, 4, 3, 3, 4, 3, 3, 4];

impl Board {
    /// A random legal board: shuffled terrain, numbers with no 6 or 8 touching, shuffled harbours.
    pub fn random(rng: &mut Rng) -> Board {
        let topo = topology();
        let mut terrain: Vec<Terrain> = TERRAIN_DECK
            .iter()
            .flat_map(|&(t, n)| std::iter::repeat_n(t, n))
            .collect();
        rng.shuffle(&mut terrain);

        let numbers = loop {
            let mut tokens = NUMBER_TOKENS.to_vec();
            rng.shuffle(&mut tokens);
            let mut it = tokens.into_iter();
            let mut numbers = [0u8; NUM_HEXES];
            for h in 0..NUM_HEXES {
                if terrain[h] != Terrain::Desert {
                    numbers[h] = it.next().unwrap();
                }
            }
            let red = |n: u8| n == 6 || n == 8;
            let ok = (0..NUM_HEXES).all(|h| {
                !red(numbers[h])
                    || topo
                        .hex_neighbors(h as HexId)
                        .iter()
                        .all(|&n| !red(numbers[n as usize]))
            });
            if ok {
                break numbers;
            }
        };

        let mut kinds = vec![Harbor::Generic; 4];
        kinds.extend(Resource::ALL.iter().map(|&r| Harbor::Special(r)));
        rng.shuffle(&mut kinds);
        let offset = rng.below(topo.coastal_edges.len() as u32) as usize;
        let mut harbors = Vec::new();
        let mut idx = offset;
        for (kind, gap) in kinds.into_iter().zip(HARBOR_GAPS) {
            harbors.push((topo.coastal_edges[idx % topo.coastal_edges.len()], kind));
            idx += gap;
        }

        Board::from_parts(terrain.try_into().unwrap(), numbers, harbors)
    }

    pub fn from_parts(
        terrain: [Terrain; NUM_HEXES],
        numbers: [u8; NUM_HEXES],
        harbors: Vec<(EdgeId, Harbor)>,
    ) -> Board {
        let topo = topology();
        let mut vertex_harbor = [None; NUM_VERTICES];
        for &(e, kind) in &harbors {
            for v in topo.edge_vertices[e as usize] {
                vertex_harbor[v as usize] = Some(kind);
            }
        }
        let mut hexes_by_number: [Vec<HexId>; 13] = Default::default();
        for h in 0..NUM_HEXES {
            if numbers[h] > 0 {
                hexes_by_number[numbers[h] as usize].push(h as HexId);
            }
        }
        let desert = terrain
            .iter()
            .position(|&t| t == Terrain::Desert)
            .unwrap_or(0) as HexId;
        Board {
            terrain,
            numbers,
            harbors,
            vertex_harbor,
            hexes_by_number,
            desert,
        }
    }

    /// Dice combinations (out of 36) that produce on this hex.
    pub fn pips(&self, h: HexId) -> u8 {
        match self.numbers[h as usize] {
            0 => 0,
            n => 6 - (7i8 - n as i8).unsigned_abs(),
        }
    }

    pub fn vertex_pips(&self, v: VertexId) -> u8 {
        topology().vertex_hexes[v as usize]
            .iter()
            .map(|&h| self.pips(h))
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn random_board_has_standard_contents() {
        for seed in 0..200 {
            let b = Board::random(&mut Rng::new(seed));
            assert_eq!(
                b.terrain.iter().filter(|&&t| t == Terrain::Desert).count(),
                1
            );
            assert_eq!(b.numbers[b.desert as usize], 0);
            let mut nums: Vec<u8> = b.numbers.iter().copied().filter(|&n| n > 0).collect();
            nums.sort();
            assert_eq!(nums, NUMBER_TOKENS.to_vec());
            assert_eq!(b.harbors.len(), 9);
            assert_eq!(b.vertex_harbor.iter().filter(|h| h.is_some()).count(), 18);
        }
    }

    #[test]
    fn red_numbers_never_touch() {
        let topo = topology();
        for seed in 0..200 {
            let b = Board::random(&mut Rng::new(seed));
            for h in 0..NUM_HEXES as HexId {
                if matches!(b.numbers[h as usize], 6 | 8) {
                    for n in topo.hex_neighbors(h) {
                        assert!(!matches!(b.numbers[n as usize], 6 | 8));
                    }
                }
            }
        }
    }

    #[test]
    fn pips() {
        let b = Board::random(&mut Rng::new(3));
        let total: u32 = (0..NUM_HEXES as HexId).map(|h| b.pips(h) as u32).sum();
        assert_eq!(total, 58);
    }
}
