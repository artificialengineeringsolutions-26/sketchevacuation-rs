//! SketchEvacuation engines. Each engine takes the same project model and returns its own result type;
//! the app lists them through [`ENGINES`].
//!
//! - `network`   route network (openings joined through rooms), shared by the hand-calculation engines
//! - `hydraulic` SFPE hydraulic (hand calculation) movement over the route network
//! - agent engines (SFPE agents and steering), ported from the web app's engine.js, come next; until then the
//!   web app runs them.
pub mod agents;
pub mod exit_need;
pub mod hydraulic;
pub mod network;
pub mod parity;
pub mod seated;

pub struct EngineInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub note: &'static str,
    pub ready: bool,
}

pub const ENGINES: &[EngineInfo] = &[
    EngineInfo {
        id: "hydraulic",
        name: "SFPE hydraulic (hand calculation)",
        note: "Walk at the reference speed by the shortest route; queue at each opening at the SFPE maximum flow.",
        ready: true,
    },
    EngineInfo { id: "sfpe", name: "SFPE agents", note: "Each person moves; speed from room density; doors pass the SFPE flow; full rooms refuse entry (same engine as the web app).", ready: true },
    EngineInfo { id: "steering", name: "Steering agents", note: "Each person is a solid body that steers round others and walls (same engine as the web app).", ready: true },
];
