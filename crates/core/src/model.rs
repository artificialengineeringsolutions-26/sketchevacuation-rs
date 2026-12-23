//! The project model. Field names and meanings match the SketchEvacuation web app's saved project
//! (`{"app":"sketchevacuation","v":3,"model":{...}}`), so files move between the web app and the Rust app.
//! Unknown fields are kept in `extra` maps so a round trip loses nothing the web app wrote.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub type Pt = [f64; 2];

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Floor {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub z: f64,
    #[serde(default = "d_ceiling")]
    pub h: f64,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}
fn d_ceiling() -> f64 {
    2.8
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Room {
    pub id: String,
    pub floor: String,
    #[serde(default)]
    pub name: String,
    pub pts: Vec<Pt>,
    #[serde(default)]
    pub usage: String,
    /// Floor area per person, m² (0 = nobody counted from area).
    #[serde(default)]
    pub factor: f64,
    /// A fixed head count that replaces the area count when set.
    #[serde(default)]
    pub over_ride: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seating: Option<Seating>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Stadium seating count for a room (same rules as the web app's `seatingLoad`).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Seating {
    #[serde(rename = "type", default)]
    pub kind: String,
    #[serde(flatten)]
    pub v: Map<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Opening {
    pub id: String,
    pub floor: String,
    #[serde(default)]
    pub name: String,
    pub a: Pt,
    pub b: Pt,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Link {
    pub id: String,
    #[serde(default = "d_stair")]
    pub kind: String,
    #[serde(default)]
    pub name: String,
    #[serde(rename = "floorA")]
    pub floor_a: String,
    #[serde(rename = "floorB")]
    pub floor_b: String,
    /// Bottom end (on floor A) and top end (on floor B) of the centre line.
    pub a: Pt,
    pub b: Pt,
    #[serde(default = "d_width")]
    pub width: f64,
    #[serde(default = "d_riser")]
    pub riser: f64,
    #[serde(default = "d_tread")]
    pub tread: f64,
    #[serde(default)]
    pub oneway: i32,
    #[serde(rename = "speedMod", default = "d_one")]
    pub speed_mod: f64,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}
fn d_stair() -> String {
    "stair".into()
}
fn d_width() -> f64 {
    1.2
}
fn d_riser() -> f64 {
    0.175
}
fn d_tread() -> f64 {
    0.25
}
fn d_one() -> f64 {
    1.0
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Obstacle {
    pub id: String,
    pub floor: String,
    pub pts: Vec<Pt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub h: Option<f64>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Profile {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "d_speed")]
    pub speed: f64,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}
fn d_speed() -> f64 {
    1.19
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Params {
    #[serde(default = "d_mode")]
    pub mode: String,
    #[serde(default = "d_speed")]
    pub speed: f64,
    /// Maximum specific flow through doors, p/s/m (SFPE).
    #[serde(default = "d_flow")]
    pub flow: f64,
    /// Boundary layer taken off each side of an opening, m.
    #[serde(default = "d_boundary")]
    pub boundary: f64,
    #[serde(rename = "refSpeed", default = "d_speed")]
    pub ref_speed: f64,
    #[serde(rename = "maxDensity", default = "d_dmax")]
    pub max_density: f64,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}
fn d_mode() -> String {
    "steering".into()
}
fn d_flow() -> f64 {
    1.32
}
fn d_boundary() -> f64 {
    0.15
}
fn d_dmax() -> f64 {
    1.88
}
impl Default for Params {
    fn default() -> Self {
        serde_json::from_str("{}").unwrap()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Model {
    #[serde(default)]
    pub name: String,
    pub floors: Vec<Floor>,
    #[serde(default)]
    pub rooms: Vec<Room>,
    #[serde(default)]
    pub doors: Vec<Opening>,
    #[serde(default)]
    pub exits: Vec<Opening>,
    #[serde(default)]
    pub links: Vec<Link>,
    #[serde(default)]
    pub obstacles: Vec<Obstacle>,
    #[serde(default)]
    pub profiles: Vec<Profile>,
    #[serde(default)]
    pub params: Params,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectFile {
    pub app: String,
    #[serde(default)]
    pub v: u32,
    #[serde(default)]
    pub name: Option<String>,
    pub model: Model,
}

impl Model {
    /// Read a saved project (the whole file) or a bare model object.
    pub fn from_json(text: &str) -> Result<Model, String> {
        let v: Value = serde_json::from_str(text).map_err(|e| format!("Not JSON: {e}"))?;
        let m = if v.get("model").is_some() {
            let app = v.get("app").and_then(|a| a.as_str());
            // "egress-studio": files saved before the rename to SketchEvacuation
            if app != Some("sketchevacuation") && app != Some("egress-studio") {
                return Err("That file is not a SketchEvacuation project.".into());
            }
            v["model"].clone()
        } else {
            v
        };
        let mut model: Model = serde_json::from_value(fix_override(m))
            .map_err(|e| format!("The project could not be read: {e}"))?;
        model
            .floors
            .sort_by(|a, b| a.z.partial_cmp(&b.z).unwrap_or(std::cmp::Ordering::Equal));
        if model.floors.is_empty() {
            return Err("That project has no floors.".into());
        }
        Ok(model)
    }
    pub fn to_project_json(&self, name: &str) -> String {
        let mut m = serde_json::to_value(self).unwrap_or(Value::Null);
        // the web app calls the field "override"
        if let Some(rooms) = m.get_mut("rooms").and_then(|r| r.as_array_mut()) {
            for r in rooms {
                if let Some(o) = r.as_object_mut() {
                    if let Some(v) = o.remove("over_ride") {
                        o.insert("override".into(), v);
                    }
                }
            }
        }
        serde_json::to_string(
            &serde_json::json!({"app": "sketchevacuation", "v": 3, "name": name, "model": m}),
        )
        .unwrap_or_default()
    }
    pub fn floor_index(&self, id: &str) -> Option<usize> {
        self.floors.iter().position(|f| f.id == id)
    }
    pub fn floor_z(&self, id: &str) -> f64 {
        self.floors
            .iter()
            .find(|f| f.id == id)
            .map(|f| f.z)
            .unwrap_or(0.0)
    }
}

/// `override` is a Rust keyword: rename it on the way in.
fn fix_override(mut m: Value) -> Value {
    if let Some(rooms) = m.get_mut("rooms").and_then(|r| r.as_array_mut()) {
        for r in rooms {
            if let Some(o) = r.as_object_mut() {
                if let Some(v) = o.remove("override") {
                    let n = v
                        .as_f64()
                        .or_else(|| v.as_str().and_then(|s| s.parse().ok()));
                    o.insert(
                        "over_ride".into(),
                        n.map(Value::from).unwrap_or(Value::Null),
                    );
                }
            }
        }
    }
    m
}

#[cfg(test)]
mod tests {
    /// New files are saved as SketchEvacuation projects; files saved under the old name (Egress Studio) still open.
    #[test]
    fn rename_keeps_old_files() {
        let old = r#"{"app":"egress-studio","v":3,"model":{"floors":[{"id":"a","name":"G","z":0}],"rooms":[],"exits":[]}}"#;
        let m = super::Model::from_json(old).expect("old file opens");
        let saved = m.to_project_json("t");
        assert!(saved.starts_with(r#"{"app":"sketchevacuation""#));
        assert!(super::Model::from_json(&saved).is_ok());
        assert!(super::Model::from_json(r#"{"app":"other","model":{}}"#).is_err());
    }
}
