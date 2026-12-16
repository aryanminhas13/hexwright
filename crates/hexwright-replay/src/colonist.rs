//! Colonist's replay format: coordinates, enums and JSON merge patches.

use std::collections::HashMap;

use hexwright_engine::topology::{topology, EdgeId, HexId, VertexId};
use hexwright_engine::{DevCard, Harbor, Resource, Terrain};
use serde_json::Value;

/// Colonist resource enum (1..=5) to engine resource.
pub fn resource(n: i64) -> Option<Resource> {
    Some(match n {
        1 => Resource::Lumber,
        2 => Resource::Brick,
        3 => Resource::Wool,
        4 => Resource::Grain,
        5 => Resource::Ore,
        _ => return None,
    })
}

pub fn terrain(tile_type: i64) -> Terrain {
    match resource(tile_type) {
        Some(Resource::Lumber) => Terrain::Forest,
        Some(Resource::Brick) => Terrain::Hills,
        Some(Resource::Wool) => Terrain::Pasture,
        Some(Resource::Grain) => Terrain::Fields,
        Some(Resource::Ore) => Terrain::Mountains,
        None => Terrain::Desert,
    }
}

pub fn harbor(port_type: i64) -> Option<Harbor> {
    match port_type {
        1 => Some(Harbor::Generic),
        n => resource(n - 1).map(Harbor::Special),
    }
}

pub fn dev_card(n: i64) -> Option<DevCard> {
    Some(match n {
        11 => DevCard::Knight,
        12 => DevCard::VictoryPoint,
        13 => DevCard::Monopoly,
        14 => DevCard::RoadBuilding,
        15 => DevCard::YearOfPlenty,
        _ => return None,
    })
}

/// Lattice position of a hex centre, matching the engine's topology.
fn center(x: i64, y: i64) -> (i32, i32) {
    (2 * x as i32 + y as i32, 3 * y as i32)
}

const CORNERS: [(i32, i32); 6] = [(0, -2), (1, -1), (1, 1), (0, 2), (-1, 1), (-1, -1)];

/// Converts Colonist's map coordinates to engine ids.
///
/// Colonist gives each hex `(x, y)` (axial) two corners (`z = 0` top, `z = 1`
/// bottom) and three sides (`z = 0` upper-left, `1` left, `2` lower-left). This
/// mapping was found by searching all orientations for the one that covers the
/// engine's 54 corners and 72 sides exactly.
pub struct Coords {
    vertex_by_pos: HashMap<(i32, i32), VertexId>,
    edge_by_verts: HashMap<(VertexId, VertexId), EdgeId>,
}

impl Coords {
    pub fn new() -> Self {
        let t = topology();
        Coords {
            vertex_by_pos: t
                .vertex_pos
                .iter()
                .enumerate()
                .map(|(i, &p)| (p, i as VertexId))
                .collect(),
            edge_by_verts: t
                .edge_vertices
                .iter()
                .enumerate()
                .map(|(i, &[a, b])| ((a, b), i as EdgeId))
                .collect(),
        }
    }

    pub fn hex(&self, x: i64, y: i64) -> Option<HexId> {
        topology()
            .hex_coords
            .iter()
            .position(|&(q, r)| q as i64 == x && r as i64 == y)
            .map(|i| i as HexId)
    }

    fn corner_pos(x: i64, y: i64, k: usize) -> (i32, i32) {
        let c = center(x, y);
        (c.0 + CORNERS[k].0, c.1 + CORNERS[k].1)
    }

    pub fn vertex(&self, x: i64, y: i64, z: i64) -> Option<VertexId> {
        let k = if z == 0 { 0 } else { 3 };
        self.vertex_by_pos.get(&Self::corner_pos(x, y, k)).copied()
    }

    pub fn edge(&self, x: i64, y: i64, z: i64) -> Option<EdgeId> {
        let k = [5usize, 4, 3].get(z as usize).copied()?;
        let a = *self.vertex_by_pos.get(&Self::corner_pos(x, y, k))?;
        let b = *self
            .vertex_by_pos
            .get(&Self::corner_pos(x, y, (k + 1) % 6))?;
        self.edge_by_verts.get(&(a.min(b), a.max(b))).copied()
    }
}

impl Default for Coords {
    fn default() -> Self {
        Self::new()
    }
}

/// RFC 7386 JSON merge patch: objects merge recursively, `null` deletes a key.
pub fn merge(target: &mut Value, patch: &Value) {
    match patch {
        Value::Object(p) => {
            if !target.is_object() {
                *target = Value::Object(Default::default());
            }
            let t = target.as_object_mut().unwrap();
            for (k, v) in p {
                if v.is_null() {
                    t.remove(k);
                } else {
                    merge(t.entry(k.clone()).or_insert(Value::Null), v);
                }
            }
        }
        other => *target = other.clone(),
    }
}

pub fn int(v: &Value) -> i64 {
    v.as_i64().unwrap_or(0)
}

pub fn ints(v: &Value) -> Vec<i64> {
    v.as_array()
        .map(|a| a.iter().map(int).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use hexwright_engine::topology::{NUM_EDGES, NUM_VERTICES};
    use std::collections::HashSet;

    #[test]
    fn every_colonist_corner_and_side_maps_to_a_unique_engine_id() {
        let c = Coords::new();
        let mut verts = HashSet::new();
        let mut edges = HashSet::new();
        // Colonist's corner and side coordinates cover hexes one ring past the board.
        for x in -3..=3 {
            for y in -3..=3 {
                for z in 0..2 {
                    if let Some(v) = c.vertex(x, y, z) {
                        verts.insert(v);
                    }
                }
                for z in 0..3 {
                    if let Some(e) = c.edge(x, y, z) {
                        edges.insert(e);
                    }
                }
            }
        }
        assert_eq!(verts.len(), NUM_VERTICES);
        assert_eq!(edges.len(), NUM_EDGES);
    }

    #[test]
    fn merge_patch() {
        let mut a = serde_json::json!({"a": {"b": 1, "c": 2}, "d": 3});
        merge(
            &mut a,
            &serde_json::json!({"a": {"b": 5, "c": null}, "e": [1]}),
        );
        assert_eq!(a, serde_json::json!({"a": {"b": 5}, "d": 3, "e": [1]}));
    }
}
