//! Verification window: runs the projects saved by the web app that ship inside the program and compares the
//! result of this computer's engine with the web engine's recorded result (people out, time, people per exit).
use crate::app::App;
use eframe::egui::{self, RichText};
use std::sync::{Arc, Mutex};

macro_rules! cases {
    ($set:literal: $($n:literal),*) => {
        &[$(($n, include_str!(concat!("../../engines/tests/data/", $set, "/", $n, ".json")))),*]
    };
}
const SET1: &[(&str, &str)] = cases!("features": "behaviour_steering", "behaviour_sfpe", "assisted_steering",
    "assisted_refuge_sfpe", "groups_lognormal_sfpe", "groups_steering", "arrivals_steering", "smoke_steering", "scenario_sfpe");
const SET2: &[(&str, &str)] = cases!("features2": "steps_sfpe", "steps_steering", "queue_steering", "queue_sfpe",
    "seats_steering", "seats_stay_sfpe", "trigger_steering", "trigger_behaviour_sfpe", "doors_steering", "doors_sfpe",
    "staffdoor_steering", "staffdoor_sfpe", "lift_doors_steering", "lift_doors_sfpe", "place_priority_sfpe", "combo_steering");
const EXP1: &str = include_str!("../../engines/tests/data/features/expected.json");
const EXP2: &str = include_str!("../../engines/tests/data/features2/expected.json");

#[derive(Clone)]
pub struct Row {
    pub name: String,
    pub expected: f64,
    pub got: f64,
    pub ok: bool,
    pub note: String,
}
#[derive(Default)]
pub struct Verify {
    pub open: bool,
    pub rows: Arc<Mutex<Vec<Row>>>,
    pub running: Arc<Mutex<bool>>,
}
pub const TOTAL: usize = 25;

fn run_all(rows: Arc<Mutex<Vec<Row>>>, running: Arc<Mutex<bool>>) {
    for (set, exp) in [(SET1, EXP1), (SET2, EXP2)] {
        let exp: serde_json::Value = serde_json::from_str(exp).unwrap_or_default();
        for (name, text) in set {
            let e = &exp[*name];
            let et = e["time"].as_f64().unwrap_or(f64::NAN);
            let row = match es_core::Model::from_json(text)
                .map_err(|e| e.to_string())
                .and_then(|m| es_engines::agents::run(&m, 3000.0))
            {
                Ok(s) => {
                    let r = s.summary();
                    let exits: Vec<u64> = s.g.exits.iter().map(|o| o.count as u64).collect();
                    let want: Vec<u64> = e["exits"]
                        .as_array()
                        .map(|a| a.iter().filter_map(|v| v.as_u64()).collect())
                        .unwrap_or_default();
                    let ok = (r.time - et).abs() < 0.05
                        && r.out as u64 == e["out"].as_u64().unwrap_or(u64::MAX)
                        && exits == want;
                    Row {
                        name: name.replace('_', " "),
                        expected: et,
                        got: r.time,
                        ok,
                        note: format!("{} out; exits {:?}", r.out, exits),
                    }
                }
                Err(err) => Row {
                    name: name.replace('_', " "),
                    expected: et,
                    got: f64::NAN,
                    ok: false,
                    note: err,
                },
            };
            rows.lock().unwrap().push(row);
        }
    }
    *running.lock().unwrap() = false;
}

pub fn window(app: &mut App, ctx: &egui::Context) {
    if !app.verify.open {
        return;
    }
    let mut open = true;
    egui::Window::new("Verification").open(&mut open).default_width(560.0).show(ctx, |ui| {
        ui.label(RichText::new("Runs 25 projects saved by the web app and compares this computer's result with the web engine's recorded result: people out, evacuation time (within 0.05 s) and people per exit. They cover behaviours, assisted evacuation, groups, arrivals, smoke, scenarios, queues, places, triggers, timed and restricted doors, and lifts.").weak());
        let running = *app.verify.running.lock().unwrap();
        let rows = app.verify.rows.lock().unwrap().clone();
        ui.horizontal(|ui| {
            #[cfg(not(target_arch = "wasm32"))]
            if ui.add_enabled(!running, egui::Button::new("Run the checks")).clicked() {
                app.verify.rows.lock().unwrap().clear();
                *app.verify.running.lock().unwrap() = true;
                let (r, f) = (app.verify.rows.clone(), app.verify.running.clone());
                std::thread::spawn(move || run_all(r, f));
            }
            #[cfg(target_arch = "wasm32")]
            ui.label("The checks run in the Windows program.");
            if running {
                ui.spinner();
                ui.label(format!("{} of {TOTAL} done", rows.len()));
                ctx.request_repaint_after(std::time::Duration::from_millis(300));
            } else if !rows.is_empty() {
                let pass = rows.iter().filter(|r| r.ok).count();
                ui.label(RichText::new(format!("{pass} of {} pass.", rows.len())).strong());
            }
        });
        egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
            egui::Grid::new("verify").striped(true).num_columns(5).show(ui, |ui| {
                for h in ["Project", "Web", "Here", "", "Detail"] {
                    ui.label(RichText::new(h).strong());
                }
                ui.end_row();
                for r in &rows {
                    ui.label(&r.name);
                    ui.label(format!("{:.1} s", r.expected));
                    ui.label(if r.got.is_finite() { format!("{:.1} s", r.got) } else { "-".into() });
                    if r.ok {
                        ui.colored_label(egui::Color32::from_rgb(20, 130, 60), "Pass");
                    } else {
                        ui.colored_label(egui::Color32::from_rgb(190, 40, 40), "Differs");
                    }
                    ui.label(RichText::new(&r.note).small());
                    ui.end_row();
                }
            });
        });
        ui.label(RichText::new("A pass shows the two engines agree. It does not show that either is right: that needs review by a fire engineer.").weak());
    });
    app.verify.open = open;
}
