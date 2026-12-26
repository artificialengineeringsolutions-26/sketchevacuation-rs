//! Running the agent engines inside the app: the simulation steps a little every frame (so the window stays
//! responsive on the desktop and in the browser), people are drawn live, and when it ends the recorded frames
//! (one a second) play back with a time slider.
use egui::{Color32, RichText};
use es_core::Model;
use es_engines::agents::Sim;

pub struct RunState {
    pub sim: Sim,
    pub running: bool,
    pub playing: bool,
    pub play_t: f64,
    pub speed: f64,
    pub mode: &'static str,
    pub queue_names: Vec<String>,
    pub profile_names: Vec<String>,
    pub trigger_names: Vec<String>,
}

/// A person to draw: x, y, floor, speed as a fraction of free speed (None when not known), on a stair.
pub struct Dot {
    /// which person of the run this is
    pub ix: usize,
    pub x: f32,
    pub y: f32,
    pub floor: usize,
    pub frac: Option<f32>,
    #[allow(dead_code)]
    pub on_link: bool,
}

fn names(m: &Model, key: &str) -> Vec<String> {
    m.extra
        .get(key)
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .map(|q| {
                    q.get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string()
                })
                .collect()
        })
        .unwrap_or_default()
}
impl RunState {
    pub fn start(model: &Model, mode: &'static str) -> Result<RunState, String> {
        let mut m = model.clone();
        m.params.mode = mode.into();
        // a stadium starts with everyone at a seat, where that can be done (see es_engines::seated)
        let (sim, _seated) = es_engines::seated::start(&m)?;
        Ok(RunState {
            running: !sim.done,
            sim,
            playing: false,
            play_t: 0.0,
            speed: 10.0,
            mode,
            queue_names: names(model, "queues"),
            profile_names: model.profiles.iter().map(|p| p.name.clone()).collect(),
            trigger_names: names(model, "triggers"),
        })
    }
    /// Advance: simulate while running, otherwise play back. Returns true if a repaint is wanted.
    pub fn tick(&mut self, dt_frame: f64) -> bool {
        if self.running {
            let budget = if self.sim.g.sfpe { 300_000 } else { 40_000 };
            let steps = (budget / self.sim.n.max(1)).clamp(1, 400);
            for _ in 0..steps {
                if self.sim.done || self.sim.t >= 7200.0 {
                    break;
                }
                self.sim.step(0.05);
            }
            if self.sim.done || self.sim.t >= 7200.0 {
                self.running = false;
                self.play_t = 0.0;
                self.playing = true;
            }
            return true;
        }
        if self.playing {
            let end = self.end_t();
            self.play_t = (self.play_t + dt_frame * self.speed).min(end);
            if self.play_t >= end {
                self.playing = false;
            }
            return true;
        }
        false
    }
    pub fn end_t(&self) -> f64 {
        self.sim
            .history
            .last()
            .map(|h| h.0)
            .unwrap_or(0.0)
            .max(self.sim.t)
    }
    #[allow(dead_code)]
    pub fn now(&self) -> f64 {
        if self.running {
            self.sim.t
        } else {
            self.play_t
        }
    }
    /// The people at the current time (live while running, from the recording afterwards).
    pub fn dots(&self) -> Vec<Dot> {
        let s = &self.sim;
        if self.running {
            let mut out = Vec::with_capacity(s.n);
            for i in 0..s.n {
                if s.st[i] == 2 || s.place[i] == 3 || s.place[i] == 5 {
                    continue;
                }
                if s.place[i] == 1 {
                    let (x, y, f, _) = s.link_pos(i);
                    out.push(Dot {
                        ix: i,
                        x: x as f32,
                        y: y as f32,
                        floor: f,
                        frac: Some(s.sp[i]),
                        on_link: true,
                    });
                } else {
                    out.push(Dot {
                        ix: i,
                        x: s.x[i],
                        y: s.y[i],
                        floor: s.fl[i] as usize,
                        frac: if s.st[i] == 1 { Some(s.sp[i]) } else { None },
                        on_link: false,
                    });
                }
            }
            return out;
        }
        let h = &s.history;
        if h.is_empty() {
            return vec![];
        }
        let t = self.play_t;
        let k = h.partition_point(|f| f.0 <= t).saturating_sub(1);
        let (t0, f0) = (&h[k].0, &h[k].1);
        let next = h.get(k + 1);
        let a = next
            .map(|(t1, _)| ((t - t0) / (t1 - t0).max(1e-6)).clamp(0.0, 1.0) as f32)
            .unwrap_or(0.0);
        let mut out = Vec::with_capacity(f0.len());
        for (i, p) in f0.iter().enumerate() {
            let Some((x, y, fl, place, spd)) = *p else {
                continue;
            };
            if place == 3 {
                continue;
            }
            let (mut px, mut py) = (x, y);
            if let Some((x1, y1, fl1, _, _)) = next.and_then(|(_, f1)| f1[i]) {
                if fl1 == fl {
                    px = x + (x1 - x) * a;
                    py = y + (y1 - y) * a;
                }
            }
            let frac = if spd == 255 {
                None
            } else {
                Some(spd as f32 / 100.0)
            };
            out.push(Dot {
                ix: i,
                x: px,
                y: py,
                floor: fl as usize,
                frac,
                on_link: place == 1,
            });
        }
        out
    }
}

pub fn dot_colour(frac: Option<f32>) -> Color32 {
    match frac {
        None => Color32::from_rgb(40, 110, 200),
        Some(f) if f >= 0.75 => Color32::from_rgb(30, 150, 80),
        Some(f) if f >= 0.25 => Color32::from_rgb(230, 160, 20),
        Some(_) => Color32::from_rgb(210, 50, 40),
    }
}

/// Play bar under the view: play / pause, time slider, speed.
pub fn timeline(r: &mut RunState, ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        if r.running {
            ui.spinner();
            ui.label(
                RichText::new(format!(
                    "Running {} · {:.0} s · {} of {} out",
                    r.mode, r.sim.t, r.sim.out, r.sim.n
                ))
                .strong(),
            );
            if ui.button("Stop").clicked() {
                r.running = false;
            }
            return;
        }
        let end = r.end_t().max(1.0);
        if ui
            .button(if r.playing { "Pause" } else { "Play" })
            .clicked()
        {
            if r.play_t >= end {
                r.play_t = 0.0;
            }
            r.playing = !r.playing;
        }
        ui.spacing_mut().slider_width = (ui.available_width() - 470.0).max(120.0);
        if ui
            .add(egui::Slider::new(&mut r.play_t, 0.0..=end).show_value(false))
            .dragged()
        {
            r.playing = false;
        }
        ui.label(RichText::new(format!("{:>6.1} s", r.play_t)).monospace());
        egui::ComboBox::from_id_salt("pspeed")
            .selected_text(format!("×{}", r.speed))
            .width(60.0)
            .show_ui(ui, |ui| {
                for s in [1.0, 2.0, 5.0, 10.0, 20.0, 50.0] {
                    ui.selectable_value(&mut r.speed, s, format!("×{s}"));
                }
            });
        ui.label(
            RichText::new(
                "blue: not moving off yet · green: walking · amber: slowed · red: queuing",
            )
            .weak(),
        );
    });
}

pub fn results(r: &RunState, ui: &mut egui::Ui) {
    let s = &r.sim;
    let sm = s.summary();
    ui.label(
        RichText::new(format!("{:.1} s", sm.time))
            .size(30.0)
            .monospace(),
    );
    if let Some(c) = es_engines::seated::caution(s) {
        ui.label(
            RichText::new(c)
                .strong()
                .color(Color32::from_rgb(198, 40, 40)),
        );
    }
    let state = if r.running {
        "running"
    } else if s.stalled {
        "stopped: nobody left for 240 s (check routes)"
    } else {
        "finished"
    };
    ui.label(format!(
        "{} of {} people out · {:.1} min · {} ({} mode)",
        sm.out,
        sm.total,
        sm.time / 60.0,
        state,
        r.mode
    ));
    egui::Grid::new("aggr").num_columns(2).show(ui, |ui| {
        for (a, b) in [
            ("Average time out", format!("{:.1} s", sm.avg_time)),
            ("Longest walk", format!("{:.1} m", sm.max_travel)),
            ("Average walk", format!("{:.1} m", sm.avg_travel)),
            ("Largest climb", format!("{:.1} m", sm.max_climb)),
            ("Average time queuing", format!("{:.1} s", sm.avg_queue)),
            ("Longest time queuing", format!("{:.1} s", sm.max_queue)),
        ] {
            ui.label(a);
            ui.label(RichText::new(b).monospace());
            ui.end_row();
        }
        // behaviours, assisted evacuation and smoke, when the project uses them (set up in the web app)
        let mut more: Vec<(&str, String)> = vec![];
        if sm.parked > 0 {
            more.push((
                "At a safe place",
                format!("{} (last {:.0} s)", sm.parked, sm.parked_time),
            ));
        }
        if sm.assisted > 0 {
            more.push(("Helped out", sm.assisted.to_string()));
        }
        if sm.stuck > 0 {
            more.push(("Waiting for help", sm.stuck.to_string()));
        }
        if let Some(f) = sm.fed_max {
            more.push(("Highest FED", format!("{f:.3}")));
            more.push(("FED 0.3 or more", sm.fed03.to_string()));
        }
        for (a, b) in more {
            ui.label(a);
            ui.label(RichText::new(b).monospace());
            ui.end_row();
        }
    });
    // people out by time
    let (resp, p) = ui.allocate_painter(
        egui::vec2(ui.available_width(), 130.0),
        egui::Sense::hover(),
    );
    let rr = resp.rect.shrink(6.0);
    p.rect_stroke(rr, 2.0, egui::Stroke::new(1.0_f32, Color32::from_gray(200)));
    let n = s.n.max(1) as f32;
    let tmax = (s.curve.len().max(2) - 1) as f32;
    let pts: Vec<egui::Pos2> = s
        .curve
        .iter()
        .enumerate()
        .map(|(t, o)| {
            egui::pos2(
                rr.left() + t as f32 / tmax * rr.width(),
                rr.bottom() - *o as f32 / n * rr.height(),
            )
        })
        .collect();
    p.add(egui::Shape::line(
        pts,
        egui::Stroke::new(2.0_f32, Color32::from_rgb(30, 90, 180)),
    ));
    if !r.running {
        let x = rr.left() + (r.play_t as f32 / tmax.max(1.0)).min(1.0) * rr.width();
        p.line_segment(
            [egui::pos2(x, rr.top()), egui::pos2(x, rr.bottom())],
            egui::Stroke::new(1.0_f32, Color32::from_rgb(210, 50, 40)),
        );
    }
    p.text(
        rr.left_top() + egui::vec2(4.0, 2.0),
        egui::Align2::LEFT_TOP,
        "People out over time",
        egui::FontId::proportional(11.0),
        Color32::from_gray(90),
    );
    for w in &s.warnings {
        ui.colored_label(Color32::from_rgb(180, 60, 30), w);
    }
    ui.separator();
    egui::ScrollArea::vertical().show(ui, |ui| {
        egui::Grid::new("exits")
            .striped(true)
            .num_columns(4)
            .show(ui, |ui| {
                for h in ["Exit", "People", "First", "Last"] {
                    ui.label(RichText::new(h).strong());
                }
                ui.end_row();
                for e in &s.g.exits {
                    ui.label(&e.name);
                    ui.label(e.count.to_string());
                    ui.label(if e.first >= 0.0 {
                        format!("{:.0} s", e.first)
                    } else {
                        "-".into()
                    });
                    ui.label(if e.count > 0 {
                        format!("{:.0} s", e.last)
                    } else {
                        "-".into()
                    });
                    ui.end_row();
                }
            });
        if !s.g.links.is_empty() {
            ui.separator();
            egui::Grid::new("links")
                .striped(true)
                .num_columns(4)
                .show(ui, |ui| {
                    for h in ["Stair or ramp", "Down", "Up", "Most on it"] {
                        ui.label(RichText::new(h).strong());
                    }
                    ui.end_row();
                    for l in s.g.links.iter().take(400) {
                        ui.label(&l.name);
                        ui.label(l.count_down.to_string());
                        ui.label(l.count_up.to_string());
                        ui.label(l.peak.to_string());
                        ui.end_row();
                    }
                });
        }
        if s.g.doors.iter().any(|d| d.count > 0) && s.g.doors.len() <= 400 {
            ui.separator();
            egui::Grid::new("doors")
                .striped(true)
                .num_columns(5)
                .show(ui, |ui| {
                    for h in ["Door", "People", "First", "Last", "Peak p/s"] {
                        ui.label(RichText::new(h).strong());
                    }
                    ui.end_row();
                    let w = 10.min(s.hist_doors.len().saturating_sub(1));
                    for (k, d) in s.g.doors.iter().enumerate() {
                        if d.count == 0 {
                            continue;
                        }
                        let mut best = 0u32;
                        if w > 0 {
                            for i in w..s.hist_doors.len() {
                                let v = s.hist_doors[i][k].saturating_sub(s.hist_doors[i - w][k]);
                                best = best.max(v);
                            }
                        }
                        ui.label(format!("Door {}", k + 1));
                        ui.label(d.count.to_string());
                        ui.label(format!("{:.0} s", d.first));
                        ui.label(format!("{:.0} s", d.last));
                        ui.label(if w > 0 {
                            format!("{:.2}", best as f64 / w as f64)
                        } else {
                            "-".into()
                        });
                        ui.end_row();
                    }
                });
            ui.label(
                RichText::new("Peak: the most people through in any 10 s, as people per second.")
                    .weak(),
            );
        }
        if !s.queues.is_empty() {
            ui.separator();
            egui::Grid::new("queues")
                .striped(true)
                .num_columns(5)
                .show(ui, |ui| {
                    for h in [
                        "Queue",
                        "Served",
                        "Longest line",
                        "Average wait",
                        "Longest wait",
                    ] {
                        ui.label(RichText::new(h).strong());
                    }
                    ui.end_row();
                    for (k, q) in s.queues.iter().enumerate() {
                        ui.label(
                            r.queue_names
                                .get(k)
                                .cloned()
                                .unwrap_or_else(|| format!("Queue {}", k + 1)),
                        );
                        ui.label(q.served.to_string());
                        ui.label(q.peak.to_string());
                        ui.label(if q.served > 0 {
                            format!("{:.1} s", q.wait_sum / q.served as f64)
                        } else {
                            "-".into()
                        });
                        ui.label(format!("{:.1} s", q.wait_max));
                        ui.end_row();
                    }
                });
        }
        let tu = s.trigger_use();
        if !tu.is_empty() {
            ui.separator();
            egui::Grid::new("trigs")
                .striped(true)
                .num_columns(2)
                .show(ui, |ui| {
                    ui.label(RichText::new("Trigger").strong());
                    ui.label(RichText::new("People who responded").strong());
                    ui.end_row();
                    for (k, u) in tu.iter().enumerate() {
                        ui.label(
                            r.trigger_names
                                .get(k)
                                .cloned()
                                .unwrap_or_else(|| format!("Trigger {}", k + 1)),
                        );
                        ui.label(u.to_string());
                        ui.end_row();
                    }
                });
        }
        let held = s.seat_of.iter().filter(|&&v| v >= 0).count();
        if held > 0 || s.no_seat > 0 {
            ui.separator();
            ui.label(format!(
                "Places held at the end: {held}. People who found none free: {}.",
                s.no_seat
            ));
        }
        if !s.g.lifts.is_empty() {
            ui.separator();
            for l in &s.g.lifts {
                ui.label(format!(
                    "{}: carried {} in {} trips",
                    l.name, l.count, l.trips
                ));
            }
        }
        if s.hist_exits.len() > 2 {
            ui.separator();
            let w = 10usize;
            let mut lines: Vec<(String, Vec<f64>)> = vec![];
            for (k, e) in s.g.exits.iter().enumerate().take(8) {
                let v: Vec<f64> = (0..s.hist_exits.len())
                    .map(|i| {
                        if i >= w {
                            (s.hist_exits[i][k] - s.hist_exits[i - w][k]) as f64 / w as f64
                        } else {
                            s.hist_exits[i][k] as f64 / i.max(1) as f64
                        }
                    })
                    .collect();
                if v.iter().any(|&x| x > 0.0) {
                    lines.push((e.name.clone(), v));
                }
            }
            line_chart(
                ui,
                "Flow at each exit (people per second, 10 s average)",
                &lines,
            );
            let mut peak: Vec<(usize, i32)> = (0..s.g.rooms.len())
                .map(|k| (k, s.hist_rooms.iter().map(|row| row[k]).max().unwrap_or(0)))
                .filter(|q| q.1 > 0)
                .collect();
            peak.sort_by(|a, b| b.1.cmp(&a.1));
            let lines: Vec<(String, Vec<f64>)> = peak
                .iter()
                .take(8)
                .map(|q| {
                    (
                        s.g.rooms[q.0].name.clone(),
                        s.hist_rooms.iter().map(|row| row[q.0] as f64).collect(),
                    )
                })
                .collect();
            line_chart(ui, "People in each room (the eight fullest)", &lines);
        }
        if !r.running && !s.hist_exits.is_empty() {
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                let (d, rm, p) = (
                    ui.button("Save door history (CSV)").clicked(),
                    ui.button("Save room history (CSV)").clicked(),
                    ui.button("Save a line per person (CSV)").clicked(),
                );
                if d || rm || p {
                    let (cd, cr, cp) = s.history_csv(&r.profile_names);
                    let (name, text) = if d {
                        ("sketchevacuation-doors.csv", cd)
                    } else if rm {
                        ("sketchevacuation-rooms.csv", cr)
                    } else {
                        ("sketchevacuation-people.csv", cp)
                    };
                    let text = es_engines::seated::export(s, text);
                    #[cfg(not(target_arch = "wasm32"))]
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("CSV", &["csv"])
                        .set_file_name(name)
                        .save_file()
                    {
                        let _ = std::fs::write(path, text);
                    }
                    #[cfg(target_arch = "wasm32")]
                    crate::app::web_download(name, &text);
                }
            });
        }
    });
}

const HUES: [Color32; 8] = [
    Color32::from_rgb(31, 119, 180),
    Color32::from_rgb(214, 96, 20),
    Color32::from_rgb(44, 140, 60),
    Color32::from_rgb(190, 40, 45),
    Color32::from_rgb(130, 90, 180),
    Color32::from_rgb(120, 80, 60),
    Color32::from_rgb(200, 100, 170),
    Color32::from_rgb(90, 90, 90),
];
/// A small line chart: one sample a second, a legend underneath.
fn line_chart(ui: &mut egui::Ui, title: &str, lines: &[(String, Vec<f64>)]) {
    if lines.is_empty() {
        return;
    }
    ui.label(RichText::new(title).strong());
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width().min(520.0), 150.0),
        egui::Sense::hover(),
    );
    let p = ui.painter_at(rect);
    let n = lines.iter().map(|l| l.1.len()).max().unwrap_or(0);
    let ymax = lines
        .iter()
        .flat_map(|l| l.1.iter().copied())
        .fold(0.0_f64, f64::max);
    if n < 2 || ymax <= 0.0 {
        return;
    }
    let (l, b) = (rect.left() + 34.0, rect.bottom() - 16.0);
    let (wd, ht) = (rect.right() - 6.0 - l, b - rect.top() - 6.0);
    let grid = egui::Stroke::new(1.0_f32, Color32::from_gray(215));
    let font = egui::FontId::proportional(10.0);
    for k in 0..=4 {
        let v = ymax * k as f64 / 4.0;
        let y = b - ht * k as f32 / 4.0;
        p.line_segment([egui::pos2(l, y), egui::pos2(l + wd, y)], grid);
        p.text(
            egui::pos2(rect.left() + 2.0, y),
            egui::Align2::LEFT_CENTER,
            if v >= 10.0 {
                format!("{v:.0}")
            } else {
                format!("{v:.1}")
            },
            font.clone(),
            Color32::from_gray(90),
        );
        let i = (n - 1) * k / 4;
        p.text(
            egui::pos2(l + wd * k as f32 / 4.0, rect.bottom() - 1.0),
            egui::Align2::CENTER_BOTTOM,
            format!("{i} s"),
            font.clone(),
            Color32::from_gray(90),
        );
    }
    for (k, line) in lines.iter().enumerate() {
        let pts: Vec<egui::Pos2> = line
            .1
            .iter()
            .enumerate()
            .map(|(i, &v)| {
                egui::pos2(
                    l + wd * i as f32 / (n - 1) as f32,
                    b - ht * (v / ymax) as f32,
                )
            })
            .collect();
        p.add(egui::Shape::line(
            pts,
            egui::Stroke::new(1.6_f32, HUES[k % 8]),
        ));
    }
    ui.horizontal_wrapped(|ui| {
        for (k, line) in lines.iter().enumerate() {
            ui.colored_label(HUES[k % 8], "■");
            ui.label(RichText::new(&line.0).small());
        }
    });
}
