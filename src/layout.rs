use rayon::prelude::*;

use crate::PromoterGraph;

mod quadtree;

use quadtree::{Push, QuadTree};

const MAX_VELOCITY: f64 = 50.0;
const MIN_VELOCITY: f64 = 0.75;
const BASE_TIMESTEP: f64 = 0.5;
const STABILIZATION_TICKS: usize = 1000;
const ADAPTIVE_INTERVAL: i64 = 3;
const ADAPTIVE_MEAN_SPEED: f64 = 5.0;
const STEP_TOLERANCE: f64 = 0.3;
const TIMESTEP_GROWTH: f64 = 1.2;
const SEED: u64 = 0x4855_4262_6C65;
/// Bodies per rayon task, small enough to balance load across cores.
const BODIES_PER_TASK: usize = 256;

/// A position in world units. One unit is one logical pixel at zoom 1.
///
/// # Examples
///
/// ```
/// use webb::Point;
///
/// let origin = Point::default();
/// assert_eq!(origin, Point { x: 0.0, y: 0.0 });
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    /// Horizontal position, growing to the right.
    pub x: f64,
    /// Vertical position, growing downward.
    pub y: f64,
}

/// The vis-network solver that computes repulsion and the pull toward the center.
///
/// Both approximate repulsion with the same Barnes–Hut quadtree and use the same springs.
///
/// # Examples
///
/// ```
/// use webb::{Physics, Solver};
///
/// assert_eq!(Physics::PROMOTER_DEFAULTS.solver, Solver::BarnesHut);
/// assert_eq!(Physics::FORCE_ATLAS_DEFAULTS.solver, Solver::ForceAtlas2Based);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Solver {
    /// Repulsion `G · M / d²` and a pull of constant size toward the center. Separate
    /// groups spread until the pull balances repulsion from all other bodies, which for
    /// large graphs takes a long time.
    #[default]
    BarnesHut,
    /// Repulsion `G · M · (degree + 1) / d` and a pull that grows with distance and
    /// degree, so separate groups stay near the center.
    ForceAtlas2Based,
}

/// Parameters of a vis-network solver.
///
/// # Examples
///
/// ```
/// use webb::Physics;
///
/// let looser = Physics { spring_length: 300.0, ..Physics::PROMOTER_DEFAULTS };
/// assert_eq!(looser.gravitational_constant, -80000.0);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Physics {
    /// Which solver the other parameters feed.
    pub solver: Solver,
    /// Repulsion strength. Negative values repel.
    pub gravitational_constant: f64,
    /// Strength of the constant pull toward the origin.
    pub central_gravity: f64,
    /// Rest length of a contact, split across its two springs.
    pub spring_length: f64,
    /// Spring stiffness.
    pub spring_constant: f64,
    /// Fraction of velocity lost per unit time.
    pub damping: f64,
    /// From 0 to 1. Above 0, repulsion acts from a promoter's edge instead of its center.
    pub avoid_overlap: f64,
}

impl Physics {
    /// The values of the original promoter graphs, which use Barnes–Hut.
    pub const PROMOTER_DEFAULTS: Physics = Physics {
        solver: Solver::BarnesHut,
        gravitational_constant: -80000.0,
        central_gravity: 0.3,
        spring_length: 200.0,
        spring_constant: 0.01,
        damping: 0.09,
        avoid_overlap: 0.0,
    };

    /// vis-network's defaults for ForceAtlas2Based.
    pub const FORCE_ATLAS_DEFAULTS: Physics = Physics {
        solver: Solver::ForceAtlas2Based,
        gravitational_constant: -50.0,
        central_gravity: 0.01,
        spring_length: 100.0,
        spring_constant: 0.08,
        damping: 0.4,
        avoid_overlap: 0.0,
    };
}

impl Default for Physics {
    fn default() -> Self {
        Physics::PROMOTER_DEFAULTS
    }
}

/// A force-directed layout that reproduces vis-network 9.1.2's Barnes–Hut solver.
///
/// Each promoter is a body, and each contact adds a support body joined to both ends by
/// springs of half the spring length. Results depend only on the graph and the physics,
/// so they match across runs and platforms.
///
/// # Examples
///
/// ```
/// # use webb::{GeneTable, PromoterGraph};
/// # let text = "P1\tP2\tgene_P1\tgene_P2\tRPKM_antisense_P1\tRPKM_sense_P1\tgene_name_P1\t\
/// #             RPKM_antisense_P2\tRPKM_sense_P2\tgene_name_P2\tTPM_P1\tTPM_P2\n\
/// #             EH38E1\tEH38E2\t\t\t\t\t\t\t\t\t\t\n";
/// # let graph = PromoterGraph::parse(text, &GeneTable::default())?;
/// use webb::{Layout, Physics};
///
/// let mut layout = Layout::new(&graph, Physics::PROMOTER_DEFAULTS);
/// while !layout.stabilize(50) {}
/// assert_eq!(layout.positions().len(), 2);
/// # Ok::<(), webb::LoadError>(())
/// ```
#[derive(Clone, Debug)]
pub struct Layout {
    physics: Physics,
    promoter_count: usize,
    /// `[from, support, to]` for each contact.
    springs: Vec<[usize; 3]>,
    radii: Vec<f64>,
    /// `degree + 1` per body, the weight ForceAtlas2Based gives it. Support bodies have no
    /// contacts of their own, so theirs is 1.
    weights: Vec<f64>,
    positions: Vec<Point>,
    velocities: Vec<Point>,
    forces: Vec<Point>,
    pinned: Option<usize>,
    timestep: f64,
    adaptive_counter: i64,
    adaptive_enabled: bool,
    stable: bool,
    ticks: usize,
    random: SplitMix64,
}

impl Layout {
    /// Places promoters on a circle of radius `n + 50` and support bodies at contact midpoints.
    ///
    /// # Examples
    ///
    /// ```
    /// # use webb::{GeneTable, PromoterGraph};
    /// # let text = "P1\tP2\tgene_P1\tgene_P2\tRPKM_antisense_P1\tRPKM_sense_P1\tgene_name_P1\t\
    /// #             RPKM_antisense_P2\tRPKM_sense_P2\tgene_name_P2\tTPM_P1\tTPM_P2\n\
    /// #             EH38E1\tEH38E2\t\t\t\t\t\t\t\t\t\t\n";
    /// # let graph = PromoterGraph::parse(text, &GeneTable::default())?;
    /// use webb::{Layout, Physics};
    ///
    /// let layout = Layout::new(&graph, Physics::PROMOTER_DEFAULTS);
    /// let p = layout.positions()[0];
    /// assert!(((p.x * p.x + p.y * p.y).sqrt() - 52.0).abs() < 1e-9);
    /// # Ok::<(), webb::LoadError>(())
    /// ```
    pub fn new(graph: &PromoterGraph, physics: Physics) -> Self {
        let promoter_count = graph.promoters.len();
        let mut random = SplitMix64(SEED);
        let circle = promoter_count as f64 + 50.0;
        let mut positions: Vec<Point> = (0..promoter_count)
            .map(|_| {
                let direction = random.unit_vector();
                Point {
                    x: circle * direction.x,
                    y: circle * direction.y,
                }
            })
            .collect();
        let mut springs = Vec::with_capacity(graph.contacts.len());
        for (index, contact) in graph.contacts.iter().enumerate() {
            let (a, b) = (positions[contact.a], positions[contact.b]);
            positions.push(Point {
                x: 0.5 * (a.x + b.x),
                y: 0.5 * (a.y + b.y),
            });
            springs.push([contact.a, promoter_count + index, contact.b]);
        }
        let mut radii: Vec<f64> = graph
            .promoters
            .iter()
            .map(|promoter| promoter.radius)
            .collect();
        radii.resize(positions.len(), 0.0);
        let mut weights: Vec<f64> = graph
            .promoters
            .iter()
            .map(|promoter| promoter.degree as f64 + 1.0)
            .collect();
        weights.resize(positions.len(), 1.0);
        let bodies = positions.len();
        Layout {
            physics,
            promoter_count,
            springs,
            radii,
            weights,
            positions,
            velocities: vec![Point::default(); bodies],
            forces: vec![Point::default(); bodies],
            pinned: None,
            timestep: BASE_TIMESTEP,
            adaptive_counter: 0,
            adaptive_enabled: false,
            stable: bodies == 0,
            ticks: 0,
            random,
        }
    }

    /// Runs up to `ticks` stabilization ticks with adaptive timesteps.
    ///
    /// Returns `true` once stabilization is over: a step was stable, or 1,000 ticks have run.
    ///
    /// # Examples
    ///
    /// ```
    /// # use webb::{GeneTable, PromoterGraph};
    /// # let text = "P1\tP2\tgene_P1\tgene_P2\tRPKM_antisense_P1\tRPKM_sense_P1\tgene_name_P1\t\
    /// #             RPKM_antisense_P2\tRPKM_sense_P2\tgene_name_P2\tTPM_P1\tTPM_P2\n\
    /// #             EH38E1\tEH38E2\t\t\t\t\t\t\t\t\t\t\n";
    /// # let graph = PromoterGraph::parse(text, &GeneTable::default())?;
    /// use webb::{Layout, Physics};
    ///
    /// let mut layout = Layout::new(&graph, Physics::PROMOTER_DEFAULTS);
    /// let mut batches = 0;
    /// while !layout.stabilize(50) {
    ///     batches += 1;
    /// }
    /// assert!(batches <= 20);
    /// # Ok::<(), webb::LoadError>(())
    /// ```
    pub fn stabilize(&mut self, ticks: usize) -> bool {
        let mut count = 0;
        while !self.stable && count < ticks && self.ticks < STABILIZATION_TICKS {
            self.stabilization_tick();
            count += 1;
            self.ticks += 1;
        }
        self.stable || self.ticks >= STABILIZATION_TICKS
    }

    /// Returns how far stabilization has come, from 0 to 1.
    ///
    /// # Examples
    ///
    /// ```
    /// # use webb::{GeneTable, PromoterGraph};
    /// # let text = "P1\tP2\tgene_P1\tgene_P2\tRPKM_antisense_P1\tRPKM_sense_P1\tgene_name_P1\t\
    /// #             RPKM_antisense_P2\tRPKM_sense_P2\tgene_name_P2\tTPM_P1\tTPM_P2\n\
    /// #             EH38E1\tEH38E2\t\t\t\t\t\t\t\t\t\t\n";
    /// # let graph = PromoterGraph::parse(text, &GeneTable::default())?;
    /// use webb::{Layout, Physics};
    ///
    /// let mut layout = Layout::new(&graph, Physics::PROMOTER_DEFAULTS);
    /// assert_eq!(layout.progress(), 0.0);
    /// while !layout.stabilize(50) {}
    /// assert_eq!(layout.progress(), 1.0);
    /// # Ok::<(), webb::LoadError>(())
    /// ```
    pub fn progress(&self) -> f64 {
        if self.stable {
            1.0
        } else {
            self.ticks as f64 / STABILIZATION_TICKS as f64
        }
    }

    /// Runs one live tick at the base timestep, unless the layout is stable.
    ///
    /// # Examples
    ///
    /// ```
    /// # use webb::{GeneTable, PromoterGraph};
    /// # let text = "P1\tP2\tgene_P1\tgene_P2\tRPKM_antisense_P1\tRPKM_sense_P1\tgene_name_P1\t\
    /// #             RPKM_antisense_P2\tRPKM_sense_P2\tgene_name_P2\tTPM_P1\tTPM_P2\n\
    /// #             EH38E1\tEH38E2\t\t\t\t\t\t\t\t\t\t\n";
    /// # let graph = PromoterGraph::parse(text, &GeneTable::default())?;
    /// use webb::{Layout, Physics};
    ///
    /// let mut layout = Layout::new(&graph, Physics::PROMOTER_DEFAULTS);
    /// while !layout.is_stable() {
    ///     layout.tick();
    /// }
    /// # Ok::<(), webb::LoadError>(())
    /// ```
    pub fn tick(&mut self) {
        if !self.stable {
            self.timestep = BASE_TIMESTEP;
            self.step();
        }
    }

    /// Returns whether the last step left every body slower than 0.75.
    ///
    /// # Examples
    ///
    /// ```
    /// # use webb::{GeneTable, PromoterGraph};
    /// # let text = "P1\tP2\tgene_P1\tgene_P2\tRPKM_antisense_P1\tRPKM_sense_P1\tgene_name_P1\t\
    /// #             RPKM_antisense_P2\tRPKM_sense_P2\tgene_name_P2\tTPM_P1\tTPM_P2\n\
    /// #             EH38E1\tEH38E2\t\t\t\t\t\t\t\t\t\t\n";
    /// # let graph = PromoterGraph::parse(text, &GeneTable::default())?;
    /// use webb::{Layout, Physics};
    ///
    /// let layout = Layout::new(&graph, Physics::PROMOTER_DEFAULTS);
    /// assert!(!layout.is_stable());
    /// # Ok::<(), webb::LoadError>(())
    /// ```
    pub fn is_stable(&self) -> bool {
        self.stable
    }

    /// Returns the promoter positions, in the order of [`PromoterGraph::promoters`].
    ///
    /// # Examples
    ///
    /// ```
    /// # use webb::{GeneTable, PromoterGraph};
    /// # let text = "P1\tP2\tgene_P1\tgene_P2\tRPKM_antisense_P1\tRPKM_sense_P1\tgene_name_P1\t\
    /// #             RPKM_antisense_P2\tRPKM_sense_P2\tgene_name_P2\tTPM_P1\tTPM_P2\n\
    /// #             EH38E1\tEH38E2\t\t\t\t\t\t\t\t\t\t\n";
    /// # let graph = PromoterGraph::parse(text, &GeneTable::default())?;
    /// use webb::{Layout, Physics};
    ///
    /// let layout = Layout::new(&graph, Physics::PROMOTER_DEFAULTS);
    /// assert_eq!(layout.positions().len(), graph.promoters.len());
    /// # Ok::<(), webb::LoadError>(())
    /// ```
    pub fn positions(&self) -> &[Point] {
        &self.positions[..self.promoter_count]
    }

    /// Pins a promoter at `to` until [`Layout::release`], and wakes the simulation.
    ///
    /// # Panics
    ///
    /// Panics if `promoter` is not an index into the graph's promoters.
    ///
    /// # Examples
    ///
    /// ```
    /// # use webb::{GeneTable, PromoterGraph};
    /// # let text = "P1\tP2\tgene_P1\tgene_P2\tRPKM_antisense_P1\tRPKM_sense_P1\tgene_name_P1\t\
    /// #             RPKM_antisense_P2\tRPKM_sense_P2\tgene_name_P2\tTPM_P1\tTPM_P2\n\
    /// #             EH38E1\tEH38E2\t\t\t\t\t\t\t\t\t\t\n";
    /// # let graph = PromoterGraph::parse(text, &GeneTable::default())?;
    /// use webb::{Layout, Physics, Point};
    ///
    /// let mut layout = Layout::new(&graph, Physics::PROMOTER_DEFAULTS);
    /// let target = Point { x: 300.0, y: -40.0 };
    /// layout.drag(0, target);
    /// layout.tick();
    /// assert_eq!(layout.positions()[0], target);
    /// # Ok::<(), webb::LoadError>(())
    /// ```
    pub fn drag(&mut self, promoter: usize, to: Point) {
        assert!(
            promoter < self.promoter_count,
            "promoter {promoter} is out of range"
        );
        self.pinned = Some(promoter);
        self.positions[promoter] = to;
        self.velocities[promoter] = Point::default();
        self.stable = false;
    }

    /// Unpins the dragged promoter and wakes the simulation.
    ///
    /// # Examples
    ///
    /// ```
    /// # use webb::{GeneTable, PromoterGraph};
    /// # let text = "P1\tP2\tgene_P1\tgene_P2\tRPKM_antisense_P1\tRPKM_sense_P1\tgene_name_P1\t\
    /// #             RPKM_antisense_P2\tRPKM_sense_P2\tgene_name_P2\tTPM_P1\tTPM_P2\n\
    /// #             EH38E1\tEH38E2\t\t\t\t\t\t\t\t\t\t\n";
    /// # let graph = PromoterGraph::parse(text, &GeneTable::default())?;
    /// use webb::{Layout, Physics, Point};
    ///
    /// let mut layout = Layout::new(&graph, Physics::PROMOTER_DEFAULTS);
    /// let target = Point { x: 300.0, y: -40.0 };
    /// layout.drag(0, target);
    /// layout.release();
    /// layout.tick();
    /// assert_ne!(layout.positions()[0], target);
    /// # Ok::<(), webb::LoadError>(())
    /// ```
    pub fn release(&mut self) {
        self.pinned = None;
        self.stable = false;
    }

    /// Replaces the physics and wakes the simulation.
    ///
    /// # Examples
    ///
    /// ```
    /// # use webb::{GeneTable, PromoterGraph};
    /// # let text = "P1\tP2\tgene_P1\tgene_P2\tRPKM_antisense_P1\tRPKM_sense_P1\tgene_name_P1\t\
    /// #             RPKM_antisense_P2\tRPKM_sense_P2\tgene_name_P2\tTPM_P1\tTPM_P2\n\
    /// #             EH38E1\tEH38E2\t\t\t\t\t\t\t\t\t\t\n";
    /// # let graph = PromoterGraph::parse(text, &GeneTable::default())?;
    /// use webb::{Layout, Physics};
    ///
    /// let mut layout = Layout::new(&graph, Physics::PROMOTER_DEFAULTS);
    /// while !layout.stabilize(50) {}
    /// layout.set_physics(Physics { spring_length: 400.0, ..Physics::PROMOTER_DEFAULTS });
    /// assert!(!layout.is_stable());
    /// # Ok::<(), webb::LoadError>(())
    /// ```
    pub fn set_physics(&mut self, physics: Physics) {
        self.physics = physics;
        self.stable = false;
    }

    /// Wakes the simulation so that [`Layout::tick`] moves bodies again.
    ///
    /// # Examples
    ///
    /// ```
    /// # use webb::{GeneTable, PromoterGraph};
    /// # let text = "P1\tP2\tgene_P1\tgene_P2\tRPKM_antisense_P1\tRPKM_sense_P1\tgene_name_P1\t\
    /// #             RPKM_antisense_P2\tRPKM_sense_P2\tgene_name_P2\tTPM_P1\tTPM_P2\n\
    /// #             EH38E1\tEH38E2\t\t\t\t\t\t\t\t\t\t\n";
    /// # let graph = PromoterGraph::parse(text, &GeneTable::default())?;
    /// use webb::{Layout, Physics};
    ///
    /// let mut layout = Layout::new(&graph, Physics::PROMOTER_DEFAULTS);
    /// while !layout.stabilize(50) {}
    /// layout.restart();
    /// assert!(!layout.is_stable());
    /// # Ok::<(), webb::LoadError>(())
    /// ```
    pub fn restart(&mut self) {
        self.stable = self.positions.is_empty();
    }

    /// One tick of vis-network's `physicsTick` with adaptive timesteps.
    fn stabilization_tick(&mut self) {
        if !self.adaptive_enabled {
            self.timestep = BASE_TIMESTEP;
            self.step();
            return;
        }
        if self.adaptive_counter % ADAPTIVE_INTERVAL == 0 {
            let positions = self.positions.clone();
            let velocities = self.velocities.clone();
            self.timestep *= 2.0;
            self.step();
            let reference = std::mem::replace(&mut self.positions, positions);
            self.velocities = velocities;
            self.timestep *= 0.5;
            self.step();
            self.step();
            self.adjust_timestep(&reference);
        } else {
            self.step();
        }
        self.adaptive_counter += 1;
    }

    /// Grows the timestep while one double step matches two single steps, else shrinks it.
    fn adjust_timestep(&mut self, reference: &[Point]) {
        let accurate = self.positions.iter().zip(reference).all(|(now, then)| {
            let (dx, dy) = (now.x - then.x, now.y - then.y);
            (dx * dx + dy * dy).sqrt() <= STEP_TOLERANCE
        });
        if accurate {
            self.timestep *= TIMESTEP_GROWTH;
        } else if self.timestep / TIMESTEP_GROWTH < BASE_TIMESTEP {
            self.timestep = BASE_TIMESTEP;
        } else {
            self.adaptive_counter = -1;
            self.timestep = BASE_TIMESTEP.max(self.timestep / TIMESTEP_GROWTH);
        }
    }

    fn step(&mut self) {
        self.pull_to_center();
        self.repel();
        self.pull_along_springs();
        self.move_bodies();
    }

    fn pull_to_center(&mut self) {
        let strength = self.physics.central_gravity;
        let solver = self.physics.solver;
        let bodies = self
            .forces
            .iter_mut()
            .zip(&self.positions)
            .zip(&self.weights);
        for ((force, position), weight) in bodies {
            let distance = (position.x * position.x + position.y * position.y).sqrt();
            let pull = match solver {
                _ if distance == 0.0 => 0.0,
                Solver::BarnesHut => strength / distance,
                Solver::ForceAtlas2Based => strength * weight,
            };
            *force = Point {
                x: -position.x * pull,
                y: -position.y * pull,
            };
        }
    }

    /// Adds repulsion through the quadtree. Bodies are independent given the tree, so chunks
    /// of them run on rayon's pool without changing the result.
    fn repel(&mut self) {
        let tree = QuadTree::build(&mut self.positions, &mut self.random);
        let push = Push {
            constant: self.physics.gravitational_constant,
            overlap: 1.0 - self.physics.avoid_overlap.clamp(0.0, 1.0),
            solver: self.physics.solver,
        };
        let (positions, radii, weights) = (&self.positions, &self.radii, &self.weights);
        self.forces
            .par_chunks_mut(BODIES_PER_TASK)
            .enumerate()
            .for_each(|(index, forces)| {
                let mut stack = Vec::new();
                for (body, force) in (index * BODIES_PER_TASK..).zip(forces) {
                    let away = tree.repulsion(
                        body,
                        positions,
                        radii[body],
                        weights[body],
                        push,
                        &mut stack,
                    );
                    force.x += away.x;
                    force.y += away.y;
                }
            });
    }

    fn pull_along_springs(&mut self) {
        let rest = 0.5 * self.physics.spring_length;
        for index in 0..self.springs.len() {
            let [from, support, to] = self.springs[index];
            self.pull_spring(to, support, rest);
            self.pull_spring(support, from, rest);
        }
    }

    fn pull_spring(&mut self, p: usize, q: usize, rest: f64) {
        let (dx, dy) = (
            self.positions[p].x - self.positions[q].x,
            self.positions[p].y - self.positions[q].y,
        );
        let distance = (dx * dx + dy * dy).sqrt().max(0.01);
        let pull = self.physics.spring_constant * (rest - distance) / distance;
        self.forces[p].x += dx * pull;
        self.forces[p].y += dy * pull;
        self.forces[q].x -= dx * pull;
        self.forces[q].y -= dy * pull;
    }

    fn move_bodies(&mut self) {
        let mut fastest = 0.0_f64;
        let mut total = 0.0;
        for body in 0..self.positions.len() {
            if self.pinned == Some(body) {
                self.velocities[body] = Point::default();
                continue;
            }
            let force = self.forces[body];
            let velocity = Point {
                x: self.accelerate(self.velocities[body].x, force.x),
                y: self.accelerate(self.velocities[body].y, force.y),
            };
            self.velocities[body] = velocity;
            self.positions[body].x += velocity.x * self.timestep;
            self.positions[body].y += velocity.y * self.timestep;
            let speed = (velocity.x * velocity.x + velocity.y * velocity.y).sqrt();
            fastest = fastest.max(speed);
            total += speed;
        }
        self.adaptive_enabled = total / (self.positions.len() as f64) < ADAPTIVE_MEAN_SPEED;
        self.stable = fastest < MIN_VELOCITY;
    }

    /// One axis of vis-network's `calculateComponentVelocity`, for mass 1.
    fn accelerate(&self, velocity: f64, force: f64) -> f64 {
        let velocity = velocity + (force - self.physics.damping * velocity) * self.timestep;
        velocity.clamp(-MAX_VELOCITY, MAX_VELOCITY)
    }
}

/// A small seeded generator, so layouts repeat exactly.
#[derive(Clone, Debug)]
struct SplitMix64(u64);

impl SplitMix64 {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `[0, 1)`.
    fn next_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1_u64 << 53) as f64
    }

    /// A direction with uniform angle. Rejection sampling avoids `sin` and `cos`, whose
    /// results differ between platform math libraries.
    fn unit_vector(&mut self) -> Point {
        loop {
            let x = 2.0 * self.next_f64() - 1.0;
            let y = 2.0 * self.next_f64() - 1.0;
            let squared = x * x + y * y;
            if squared > 1e-12 && squared <= 1.0 {
                let length = squared.sqrt();
                return Point {
                    x: x / length,
                    y: y / length,
                };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::GeneTable;

    const HEADER: &str = "P1\tP2\tgene_P1\tgene_P2\tRPKM_antisense_P1\tRPKM_sense_P1\tgene_name_P1\t\
                          RPKM_antisense_P2\tRPKM_sense_P2\tgene_name_P2\tTPM_P1\tTPM_P2";

    /// A ring of `size` promoters with one chord.
    fn ring(size: usize) -> PromoterGraph {
        let mut text = format!("{HEADER}\n");
        for index in 0..size {
            text.push_str(&format!(
                "E{index:03}\tE{:03}{}\n",
                (index + 1) % size,
                "\t".repeat(10)
            ));
        }
        text.push_str(&format!("E000\tE{:03}{}\n", size / 2, "\t".repeat(10)));
        PromoterGraph::parse(&text, &GeneTable::default()).unwrap()
    }

    fn stabilized(graph: &PromoterGraph) -> Layout {
        let mut layout = Layout::new(graph, Physics::PROMOTER_DEFAULTS);
        while !layout.stabilize(50) {}
        layout
    }

    #[test]
    fn layouts_repeat_exactly() {
        let graph = ring(40);
        assert_eq!(
            stabilized(&graph).positions(),
            stabilized(&graph).positions()
        );
    }

    #[test]
    fn stabilization_ends_within_the_tick_budget() {
        let layout = stabilized(&ring(60));
        assert!(layout.ticks <= STABILIZATION_TICKS);
        assert!(
            layout
                .positions()
                .iter()
                .all(|p| p.x.is_finite() && p.y.is_finite())
        );
    }

    #[test]
    fn contacts_end_shorter_than_distant_pairs() {
        let graph = ring(30);
        let layout = stabilized(&graph);
        let distance = |a: usize, b: usize| {
            let (p, q) = (layout.positions()[a], layout.positions()[b]);
            ((p.x - q.x).powi(2) + (p.y - q.y).powi(2)).sqrt()
        };
        let contact = graph
            .contacts
            .iter()
            .map(|c| distance(c.a, c.b))
            .sum::<f64>()
            / graph.contacts.len() as f64;
        assert!(contact < distance(7, 22));
    }

    #[test]
    fn central_gravity_pulls_a_lone_body_inward() {
        let text = format!("{HEADER}\nE1\tE1{}\n", "\t".repeat(10));
        let graph = PromoterGraph::parse(&text, &GeneTable::default()).unwrap();
        let mut layout = Layout::new(&graph, Physics::PROMOTER_DEFAULTS);
        let before = layout.positions()[0];
        layout.tick();
        let after = layout.positions()[0];
        assert!(after.x.abs() < before.x.abs() && after.y.abs() < before.y.abs());
    }

    #[test]
    fn dragged_promoters_stay_pinned_while_others_move() {
        let graph = ring(12);
        let mut layout = stabilized(&graph);
        let target = Point { x: 900.0, y: 900.0 };
        let neighbor = layout.positions()[1];
        layout.drag(0, target);
        for _ in 0..20 {
            layout.tick();
        }
        assert_eq!(layout.positions()[0], target);
        assert_ne!(layout.positions()[1], neighbor);
    }
}
