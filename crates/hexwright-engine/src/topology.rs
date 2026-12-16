//! Fixed geometry of the 19-hex board: hexes, the 54 corners (vertices) where
//! buildings go, and the 72 sides (edges) where roads go.
//!
//! Hexes are pointy-top and addressed with axial coordinates `(q, r)`. Positions
//! use an integer lattice so corners shared by neighbouring hexes dedupe exactly:
//! x is in units of sqrt(3)/2 and y in units of 1/2 of the hex radius.

use std::collections::HashMap;
use std::sync::OnceLock;

pub type HexId = u8;
pub type VertexId = u8;
pub type EdgeId = u8;

pub const NUM_HEXES: usize = 19;
pub const NUM_VERTICES: usize = 54;
pub const NUM_EDGES: usize = 72;

/// Corner offsets of a pointy-top hex, clockwise from the top.
const CORNERS: [(i32, i32); 6] = [(0, -2), (1, -1), (1, 1), (0, 2), (-1, 1), (-1, -1)];

#[derive(Debug)]
pub struct Topology {
    /// Axial coordinates of each hex, row by row from the top.
    pub hex_coords: Vec<(i8, i8)>,
    /// Lattice position of each hex centre.
    pub hex_center: Vec<(i32, i32)>,
    pub hex_vertices: Vec<[VertexId; 6]>,
    pub hex_edges: Vec<[EdgeId; 6]>,
    pub vertex_pos: Vec<(i32, i32)>,
    pub vertex_hexes: Vec<Vec<HexId>>,
    pub vertex_neighbors: Vec<Vec<VertexId>>,
    pub vertex_edges: Vec<Vec<EdgeId>>,
    pub edge_vertices: Vec<[VertexId; 2]>,
    /// Edges on the outside of the board, ordered clockwise around it.
    pub coastal_edges: Vec<EdgeId>,
}

impl Topology {
    fn build() -> Topology {
        let mut hex_coords = Vec::with_capacity(NUM_HEXES);
        for r in -2i8..=2 {
            for q in -2i8..=2 {
                let s = -q - r;
                if (-2..=2).contains(&s) {
                    hex_coords.push((q, r));
                }
            }
        }

        let mut vertex_index: HashMap<(i32, i32), VertexId> = HashMap::new();
        let mut vertex_pos = Vec::new();
        let mut edge_index: HashMap<(VertexId, VertexId), EdgeId> = HashMap::new();
        let mut edge_vertices = Vec::new();
        let mut hex_center = Vec::new();
        let mut hex_vertices = Vec::new();
        let mut hex_edges = Vec::new();

        for &(q, r) in &hex_coords {
            let center = (2 * q as i32 + r as i32, 3 * r as i32);
            hex_center.push(center);
            let mut verts = [0u8; 6];
            for (i, (dx, dy)) in CORNERS.iter().enumerate() {
                let pos = (center.0 + dx, center.1 + dy);
                let id = *vertex_index.entry(pos).or_insert_with(|| {
                    vertex_pos.push(pos);
                    (vertex_pos.len() - 1) as VertexId
                });
                verts[i] = id;
            }
            let mut edges = [0u8; 6];
            for i in 0..6 {
                let (a, b) = (verts[i], verts[(i + 1) % 6]);
                let key = (a.min(b), a.max(b));
                let id = *edge_index.entry(key).or_insert_with(|| {
                    edge_vertices.push([key.0, key.1]);
                    (edge_vertices.len() - 1) as EdgeId
                });
                edges[i] = id;
            }
            hex_vertices.push(verts);
            hex_edges.push(edges);
        }

        let nv = vertex_pos.len();
        let mut vertex_hexes = vec![Vec::new(); nv];
        for (h, verts) in hex_vertices.iter().enumerate() {
            for &v in verts {
                vertex_hexes[v as usize].push(h as HexId);
            }
        }
        let mut vertex_neighbors = vec![Vec::new(); nv];
        let mut vertex_edges = vec![Vec::new(); nv];
        for (e, [a, b]) in edge_vertices.iter().enumerate() {
            vertex_neighbors[*a as usize].push(*b);
            vertex_neighbors[*b as usize].push(*a);
            vertex_edges[*a as usize].push(e as EdgeId);
            vertex_edges[*b as usize].push(e as EdgeId);
        }

        let mut edge_hex_count = vec![0u8; edge_vertices.len()];
        for edges in &hex_edges {
            for &e in edges {
                edge_hex_count[e as usize] += 1;
            }
        }
        let mut coastal_edges: Vec<EdgeId> = (0..edge_vertices.len())
            .filter(|&e| edge_hex_count[e] == 1)
            .map(|e| e as EdgeId)
            .collect();
        // Clockwise from the top, by the angle of each edge's midpoint.
        let angle = |e: EdgeId| {
            let [a, b] = edge_vertices[e as usize];
            let (pa, pb) = (vertex_pos[a as usize], vertex_pos[b as usize]);
            let x = (pa.0 + pb.0) as f64 * 3f64.sqrt() / 2.0;
            let y = (pa.1 + pb.1) as f64 / 2.0;
            let mut t = x.atan2(-y);
            if t < 0.0 {
                t += std::f64::consts::TAU;
            }
            t
        };
        coastal_edges.sort_by(|&a, &b| angle(a).partial_cmp(&angle(b)).unwrap());

        Topology {
            hex_coords,
            hex_center,
            hex_vertices,
            hex_edges,
            vertex_pos,
            vertex_hexes,
            vertex_neighbors,
            vertex_edges,
            edge_vertices,
            coastal_edges,
        }
    }

    /// Hexes that share a side with `h`.
    pub fn hex_neighbors(&self, h: HexId) -> Vec<HexId> {
        let (q, r) = self.hex_coords[h as usize];
        const DIRS: [(i8, i8); 6] = [(1, 0), (1, -1), (0, -1), (-1, 0), (-1, 1), (0, 1)];
        DIRS.iter()
            .filter_map(|(dq, dr)| {
                self.hex_coords
                    .iter()
                    .position(|&c| c == (q + dq, r + dr))
                    .map(|i| i as HexId)
            })
            .collect()
    }

    pub fn other_end(&self, e: EdgeId, v: VertexId) -> VertexId {
        let [a, b] = self.edge_vertices[e as usize];
        if a == v {
            b
        } else {
            a
        }
    }
}

/// The board geometry, built once per process.
pub fn topology() -> &'static Topology {
    static TOPO: OnceLock<Topology> = OnceLock::new();
    TOPO.get_or_init(Topology::build)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_match_the_standard_board() {
        let t = topology();
        assert_eq!(t.hex_coords.len(), NUM_HEXES);
        assert_eq!(t.vertex_pos.len(), NUM_VERTICES);
        assert_eq!(t.edge_vertices.len(), NUM_EDGES);
        assert_eq!(t.coastal_edges.len(), 30);
    }

    #[test]
    fn every_vertex_has_two_or_three_neighbours() {
        let t = topology();
        for v in 0..NUM_VERTICES {
            let n = t.vertex_neighbors[v].len();
            assert!(n == 2 || n == 3, "vertex {v} has {n}");
            assert_eq!(n, t.vertex_edges[v].len());
            assert!((1..=3).contains(&t.vertex_hexes[v].len()));
        }
    }

    #[test]
    fn centre_hex_has_six_neighbours() {
        let t = topology();
        let centre = t.hex_coords.iter().position(|&c| c == (0, 0)).unwrap();
        assert_eq!(t.hex_neighbors(centre as HexId).len(), 6);
    }
}
