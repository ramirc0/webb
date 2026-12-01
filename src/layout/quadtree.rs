use super::{Point, Solver, SplitMix64};

/// `1 / θ` with θ = 0.5, vis-network's Barnes–Hut opening criterion.
const INVERSE_THETA: f64 = 2.0;
/// vis-network's smallest root, for when every body shares one position.
const MIN_ROOT_SIZE: f64 = 1e-5;
/// Below this size a leaf stops splitting and shares its slot, so insertion always ends.
const MIN_CELL_SIZE: f64 = 1e-9;

#[derive(Clone, Copy, Debug)]
enum Content {
    Empty,
    Body(usize),
    /// Index of the first of four children, in the order NW, NE, SW, SE.
    Split(usize),
}

#[derive(Clone, Copy, Debug)]
struct Cell {
    /// The corner with the smallest x and y.
    corner: Point,
    size: f64,
    inverse_size: f64,
    mass: f64,
    center_of_mass: Point,
    content: Content,
}

impl Cell {
    fn new(corner: Point, size: f64) -> Self {
        Cell {
            corner,
            size,
            inverse_size: 1.0 / size,
            mass: 0.0,
            center_of_mass: Point::default(),
            content: Content::Empty,
        }
    }

    /// 0 for NW, 1 for NE, 2 for SW, 3 for SE, as vis-network splits a branch.
    fn quadrant(&self, point: Point) -> usize {
        let half = 0.5 * self.size;
        let east = usize::from(point.x >= self.corner.x + half);
        let south = usize::from(point.y >= self.corner.y + half);
        2 * south + east
    }

    fn add_mass(&mut self, point: Point) {
        let total = self.mass + 1.0;
        self.center_of_mass.x = (self.center_of_mass.x * self.mass + point.x) / total;
        self.center_of_mass.y = (self.center_of_mass.y * self.mass + point.y) / total;
        self.mass = total;
    }
}

/// How bodies push each other apart.
#[derive(Clone, Copy, Debug)]
pub(super) struct Push {
    /// The gravitational constant. Negative values repel.
    pub(super) constant: f64,
    /// `1 − avoidOverlap`.
    pub(super) overlap: f64,
    pub(super) solver: Solver,
}

/// A Barnes–Hut quadtree over unit-mass bodies.
pub(super) struct QuadTree {
    cells: Vec<Cell>,
}

impl QuadTree {
    /// Builds the tree on the bounding square of `positions`.
    ///
    /// A body that lands exactly on another is nudged by up to one unit, as vis-network does.
    pub(super) fn build(positions: &mut [Point], random: &mut SplitMix64) -> Self {
        let mut tree = QuadTree {
            cells: Vec::with_capacity(2 * positions.len()),
        };
        let Some(&first) = positions.first() else {
            return tree;
        };
        let (mut min, mut max) = (first, first);
        for position in positions.iter() {
            min.x = min.x.min(position.x);
            min.y = min.y.min(position.y);
            max.x = max.x.max(position.x);
            max.y = max.y.max(position.y);
        }
        let excess = (max.x - min.x).abs() - (max.y - min.y).abs();
        if excess > 0.0 {
            min.y -= 0.5 * excess;
            max.y += 0.5 * excess;
        } else {
            min.x += 0.5 * excess;
            max.x -= 0.5 * excess;
        }
        let size = (max.x - min.x).abs().max(MIN_ROOT_SIZE);
        let corner = Point {
            x: 0.5 * (min.x + max.x) - 0.5 * size,
            y: 0.5 * (min.y + max.y) - 0.5 * size,
        };
        tree.cells.push(Cell::new(corner, size));
        for body in 0..positions.len() {
            tree.insert(body, positions, random);
        }
        tree
    }

    fn insert(&mut self, body: usize, positions: &mut [Point], random: &mut SplitMix64) {
        let mut cell = 0;
        loop {
            self.cells[cell].add_mass(positions[body]);
            match self.cells[cell].content {
                Content::Empty => {
                    self.cells[cell].content = Content::Body(body);
                    return;
                }
                Content::Split(first) => cell = first + self.cells[cell].quadrant(positions[body]),
                Content::Body(_) if self.cells[cell].size < MIN_CELL_SIZE => return,
                Content::Body(resident) => {
                    if positions[resident] == positions[body] {
                        positions[body].x += random.next_f64();
                        positions[body].y += random.next_f64();
                    }
                    let first = self.split(cell);
                    let home = first + self.cells[cell].quadrant(positions[resident]);
                    self.cells[home].add_mass(positions[resident]);
                    self.cells[home].content = Content::Body(resident);
                    cell = first + self.cells[cell].quadrant(positions[body]);
                }
            }
        }
    }

    fn split(&mut self, cell: usize) -> usize {
        let first = self.cells.len();
        let Cell { corner, size, .. } = self.cells[cell];
        let half = 0.5 * size;
        for (dx, dy) in [(0.0, 0.0), (half, 0.0), (0.0, half), (half, half)] {
            let child_corner = Point {
                x: corner.x + dx,
                y: corner.y + dy,
            };
            self.cells.push(Cell::new(child_corner, half));
        }
        self.cells[cell].content = Content::Split(first);
        first
    }

    /// Sums the repulsion on `body` from every other body, approximating far cells by
    /// their center of mass.
    ///
    /// `weight` is the body's `degree + 1`, which only ForceAtlas2Based uses. `stack` is
    /// scratch space, reused across calls.
    pub(super) fn repulsion(
        &self,
        body: usize,
        positions: &[Point],
        radius: f64,
        weight: f64,
        push: Push,
        stack: &mut Vec<usize>,
    ) -> Point {
        let mut force = Point::default();
        if self.cells.is_empty() {
            return force;
        }
        let position = positions[body];
        stack.clear();
        stack.push(0);
        while let Some(index) = stack.pop() {
            let cell = &self.cells[index];
            if cell.mass == 0.0 {
                continue;
            }
            let dx = cell.center_of_mass.x - position.x;
            let dy = cell.center_of_mass.y - position.y;
            let distance = (dx * dx + dy * dy).sqrt();
            let acts = if distance * cell.inverse_size > INVERSE_THETA {
                true
            } else {
                match cell.content {
                    Content::Split(first) => {
                        stack.extend([first + 3, first + 2, first + 1, first]);
                        false
                    }
                    Content::Body(other) => other != body,
                    Content::Empty => false,
                }
            };
            if acts {
                let (mut distance, mut dx) = (distance, dx);
                if distance == 0.0 {
                    distance = 0.1;
                    dx = distance;
                }
                if push.overlap < 1.0 && radius > 0.0 {
                    distance = (0.1 + push.overlap * radius).max(distance - radius);
                }
                let strength = match push.solver {
                    Solver::BarnesHut => {
                        push.constant * cell.mass / (distance * distance * distance)
                    }
                    Solver::ForceAtlas2Based => {
                        push.constant * cell.mass * weight / (distance * distance)
                    }
                };
                force.x += dx * strength;
                force.y += dy * strength;
            }
        }
        force
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BARNES_HUT: Push = Push {
        constant: -80000.0,
        overlap: 1.0,
        solver: Solver::BarnesHut,
    };

    #[test]
    fn force_atlas_repulsion_falls_off_as_one_over_distance() {
        let mut positions = vec![Point { x: 0.0, y: 0.0 }, Point { x: 10.0, y: 0.0 }];
        let tree = QuadTree::build(&mut positions, &mut SplitMix64(1));
        let push = Push {
            constant: -50.0,
            overlap: 1.0,
            solver: Solver::ForceAtlas2Based,
        };
        let force = tree.repulsion(0, &positions, 0.0, 3.0, push, &mut Vec::new());
        // G · M · weight / d² along an unnormalized offset of length d: −50 · 1 · 3 / 10.
        assert_eq!(force, Point { x: -15.0, y: 0.0 });
    }

    /// The exact repulsion on `body`, and the summed size of every pairwise term.
    fn brute_force(body: usize, positions: &[Point], gravitational_constant: f64) -> (Point, f64) {
        let mut force = Point::default();
        let mut scale = 0.0;
        for (other, position) in positions.iter().enumerate() {
            if other == body {
                continue;
            }
            let dx = position.x - positions[body].x;
            let dy = position.y - positions[body].y;
            let distance = (dx * dx + dy * dy).sqrt();
            let strength = gravitational_constant / (distance * distance * distance);
            force.x += dx * strength;
            force.y += dy * strength;
            scale += (strength * distance).abs();
        }
        (force, scale)
    }

    #[test]
    fn repulsion_approximates_the_exact_sum() {
        let mut random = SplitMix64(7);
        let mut positions: Vec<Point> = (0..300)
            .map(|_| Point {
                x: 1000.0 * random.next_f64(),
                y: 600.0 * random.next_f64(),
            })
            .collect();
        let tree = QuadTree::build(&mut positions, &mut random);
        let mut stack = Vec::new();
        for body in [0, 57, 299] {
            let (exact, scale) = brute_force(body, &positions, -80000.0);
            let approximate = tree.repulsion(body, &positions, 0.0, 1.0, BARNES_HUT, &mut stack);
            let error =
                ((exact.x - approximate.x).powi(2) + (exact.y - approximate.y).powi(2)).sqrt();
            assert!(
                error < 0.02 * scale,
                "body {body}: error {error} against {scale}"
            );
        }
    }

    #[test]
    fn coincident_bodies_are_separated() {
        let mut positions = vec![Point { x: 3.0, y: 3.0 }; 3];
        let mut random = SplitMix64(1);
        let tree = QuadTree::build(&mut positions, &mut random);
        assert_ne!(positions[0], positions[1]);
        assert_ne!(positions[1], positions[2]);
        let mut stack = Vec::new();
        let force = tree.repulsion(0, &positions, 0.0, 1.0, BARNES_HUT, &mut stack);
        assert!(force.x.is_finite() && force.y.is_finite());
    }

    #[test]
    fn a_single_body_feels_nothing() {
        let mut positions = vec![Point { x: 5.0, y: -2.0 }];
        let tree = QuadTree::build(&mut positions, &mut SplitMix64(1));
        let force = tree.repulsion(0, &positions, 0.0, 1.0, BARNES_HUT, &mut Vec::new());
        assert_eq!(force, Point::default());
    }
}
