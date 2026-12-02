//! Tetrahedral mesh core. Layers and what each one may know: docs/mimari/katmanlar.md.
//!
//! The core is pure: no I/O, clock, environment, threads or system randomness (docs/kod-kurallari.md
//! "Rust çekirdeği"). The same input and seed give a bit-identical mesh.

pub mod error;
pub mod rng;
pub mod predicates;
pub mod grid;
pub mod mesh;
pub mod audit;
pub mod ops;
pub mod walk;
pub mod surface;
pub mod intersect;
pub mod recover;
pub mod owner;
pub mod visibility;
pub mod unplace;
pub mod inplace;
pub mod world;
pub mod sectors;
pub mod scenes;
pub mod inspect;
pub mod reading;
