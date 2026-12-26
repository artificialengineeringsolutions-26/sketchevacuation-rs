//! SketchEvacuation core (no UI, no engines): the project model shared with the web app, plane geometry,
//! occupant loads and the SFPE relations the engines use.
pub mod dxf;
pub mod geom;
pub mod highrise;
pub mod ifc;
pub mod loads;
pub mod model;
pub mod people;
pub mod sfpe;
pub mod stadium;
pub mod usage;

pub use model::{Floor, Link, Model, Obstacle, Opening, Params, Profile, Pt, Room};
