/* Builds stadium fixtures with the web app's own code (stadium.js, data.js, engine.js), following the steps of
   app.js buildStadium / buildFromSketch / serialise / prepareRun. Usage: node gen.js <webdir> <outdir> */
const path = require('path'), fs = require('fs');
const web = path.resolve(process.argv[2]), out = path.resolve(process.argv[3]);
const D = require(path.join(web, 'data.js')), Stadium = require(path.join(web, 'stadium.js')), Engine = require(path.join(web, 'engine.js'));
function blank() {
  const S = D.sampleModel();
  S.floors = [S.floors[0]]; S.rooms = []; S.doors = []; S.exits = []; S.obstacles = []; S.links = []; S.regions = []; S.elevators = []; S.views = []; S.people = [];
  return S;
}
let next = 1; const uid = () => 'u' + (next++);
const wcProfile = (S, n) => { if (n > 0 && !S.profiles.some(q => q.figure === 'wheelchair' || /wheelchair/i.test(q.name))) { const w = D.PROFILE_PRESETS.find(q => q.name === 'Wheelchair user'); S.profiles.push(Object.assign({ id: 'p' + (S.profiles.length + 1) + 'w' }, w)); } };
function fromSketch(sk) {
  next = 1; const S = blank(), fid = S.floors[0].id;
  S.sketch = Stadium.cleanSketch(sk);
  wcProfile(S, S.sketch.stands.reduce((a, t) => a + (t.wc || 0), 0));
  const g = Stadium.sketchGeometry(S.sketch, uid, fid, S.profiles, { attend: 100 });
  S.rooms = g.rooms; S.doors = g.doors; S.exits = g.exits; S.obstacles = g.obstacles;
  S.params.mode = 'sfpe'; S.params.maxCells = 1200000; S.params.sfpeLine = true;
  S.name = 'Stadium sketch: ' + g.summary.seats.toLocaleString('en-US') + ' seats, ' + g.summary.stands.length + ' stand' + (g.summary.stands.length > 1 ? 's' : '');
  return { S, summary: g.summary };
}
function fromGen(o) {
  next = 1; const S = blank(), fid = S.floors[0].id, p = Stadium.plan(o);
  wcProfile(S, o.wc || 0);
  const g = Stadium.geometry(p, o, uid, fid, S.profiles);
  S.rooms = g.rooms; S.doors = g.doors; S.exits = g.exits; S.obstacles = g.obstacles;
  S.params.mode = o.mode === 'steering' ? 'steering' : 'sfpe'; S.params.maxCells = 1200000; S.params.sfpeLine = true;
  S.name = 'Stadium: ' + p.seats.toLocaleString('en-US') + ' seats, ' + p.S + ' stand' + (p.S > 1 ? 's' : '');
  return { S, plan: p, options: o };
}
const planOut = p => { const q = Object.assign({}, p); return q; };
function expected(S, x) {
  const loads = S.rooms.map(r => Engine.roomLoad(r).load);
  const fi = id => Math.max(0, S.floors.findIndex(f => f.id === id));
  const pos = Stadium.seatPositions(S.rooms, loads, fi);
  const e = { name: S.name, loads, total: loads.reduce((a, b) => a + b, 0), counts: { rooms: S.rooms.length, doors: S.doors.length, exits: S.exits.length, obstacles: S.obstacles.length } };
  e.seatCount = pos.length; e.seatNull = pos.filter(q => !q).length;
  const step = pos.length > 3000 ? 53 : 1;
  e.seatStep = step; e.seats = pos.filter((q, i) => i % step === 0);
  e.rakeZ = S.rooms.filter(r => r.rake).slice(0, 6).map(r => { const c = [(r.pts[0][0] + r.pts[2][0]) / 2, (r.pts[0][1] + r.pts[2][1]) / 2]; return [S.rooms.indexOf(r), c[0], c[1], Stadium.rakeZ(r, c[0], c[1]), Stadium.rakeZ(r, r.pts[2][0], r.pts[2][1])]; });
  if (x.summary) e.summary = { seats: x.summary.seats, wc: x.summary.wc, comp: x.summary.comp, exits: x.summary.exits, warn: x.summary.warn,
    stands: x.summary.stands.map(s => ({ name: s.st.name, p: planOut(s.p), F: s.F, voms: s.voms, tops: s.tops, exits: s.exits, poly: s.poly })) };
  if (x.plan) { e.plan = planOut(x.plan); e.options = x.options; }
  return e;
}
function run(S, seated) {
  const m = Engine.buildModel(S); if (m.error) throw new Error(m.error);
  const loads = m.rooms.map(r => r.load), fi = id => Math.max(0, S.floors.findIndex(f => f.id === id));
  const opts = seated ? { positions: Stadium.seatPositions(S.rooms, loads, fi) } : undefined;
  const sim = Engine.createSim(m, S.profiles, loads, opts);
  let n = 0; while (!sim.done && sim.t < 3000) { sim.step(0.05); n++; }
  const r = sim.summary();
  return { total: r.total, out: r.out, time: r.time, avgTime: r.avgTime, maxTravel: r.maxTravel };
}
const save = (name, S, e) => { fs.writeFileSync(path.join(out, name + '.json'), JSON.stringify({ app: 'sketchevacuation', v: 3, name, model: S })); fs.writeFileSync(path.join(out, name + '_expected.json'), JSON.stringify(e)); console.log(name, e.total, JSON.stringify(e.counts), e.run ? JSON.stringify(e.run) : ''); };

const d = Stadium.defaults('FIFA'), hl = d.fieldL / 2, hw = d.fieldW / 2;
/* 1: the sketch tab's worked example (sketch.js loadExample) */
{
  const sk = { rule: 'FIFA', field: { x0: -hl, y0: -hw, x1: hl, y1: hw }, stands: [] };
  const mk = (id, a, b, name, wc) => { const t = Stadium.newSketchStand(sk.rule, a, b, name); t.id = id; t.wc = wc; t.comp = wc; sk.stands.push(t); return t; };
  mk('s1', [-hl, -hw], [hl, -hw], 'North stand', 5); mk('s2', [hl, hw], [-hl, hw], 'South stand', 5);
  const e = mk('s3', [hl, -hw], [hl, hw], 'East stand', 0), w = mk('s4', [-hl, hw], [-hl, -hw], 'West stand', 0); e.rows = w.rows = 15;
  const x = fromSketch(sk); save('sketch_example', x.S, expected(x.S, x));
}
/* 2: a sketch with no field, a stand drawn at an angle, the NCC rule, gates switched by hand, a flipped stand and one that is too short */
{
  const sk = { rule: 'NCC', field: null, stands: [
    { id: 'a', name: 'Hill stand', a: [3, 2], b: [43.5, 19.25], flip: false, rows: 12, n: 18, w: 0.5, d: 0.85, clear: 0.35, riser: 0.42, aisle: 1.1, lateral: 1.5, wc: 3, comp: 2, vom: 2, top: true, ends: false, gates: { vom: { 0: false, 1: true }, top: { 2: false } } },
    { id: 'b', name: 'Away end', a: [60, 0], b: [60, 30], flip: true, rows: 8, n: 10, w: 0.55, d: 0.8, clear: 0.3, riser: 0.2, aisle: 1.0, lateral: 1.0, wc: 0, comp: 0, vom: 1, top: false, ends: true, gates: { vom: {}, top: {} } },
    { id: 'c', name: 'Short stand', a: [0, 40], b: [9, 40], flip: false, rows: 5, n: 28, w: 0.5, d: 0.8, clear: 0.4, riser: 0.5, aisle: 1.2, lateral: 1.2, wc: 0, comp: 0, vom: 0, top: false, ends: false, gates: { vom: {}, top: {} } } ] };
  const x = fromSketch(sk); save('sketch_oblique', x.S, expected(x.S, x));
}
/* 3: one small stand, run on the web engine as the web app runs it (people start at their seats) and without seat starts */
{
  const sk = { rule: 'FIFA', field: { x0: -20, y0: -10, x1: 20, y1: 10 }, stands: [] };
  const t = Stadium.newSketchStand('FIFA', [-20, -10], [20, -10], 'North stand'); t.id = 's1'; t.rows = 10; t.n = 20; t.wc = 2; t.comp = 2; sk.stands.push(t);
  const x = fromSketch(sk), e = expected(x.S, x);
  e.run = { seated: run(x.S, true), unseated: run(x.S, false) };
  save('sketch_small_run', x.S, e);
}
/* 4: the generator's worked example (app.js loadStadiumExample) */
{
  const x = fromGen(Object.assign(Stadium.defaults('FIFA'), { capacity: 10000, stands: 2, wc: 20, comp: 20, mode: 'sfpe' }));
  save('generated_10000', x.S, expected(x.S, x));
}
/* 5: four stands, NFPA, fixed rows, a vomitory every 2nd aisle, 96% attendance, odd wheelchair split */
{
  const x = fromGen(Object.assign(Stadium.defaults('NFPA'), { capacity: 6200, stands: 4, rows: 14, perAisle: 22, vomEvery: 2, wc: 7, comp: 5, attend: 96, flowMin: 6, riser: 0.45, clear: 0.3, mode: 'steering' }));
  save('generated_4stands', x.S, expected(x.S, x));
}
/* plan() over a spread of inputs */
{
  const cases = [];
  for (const rule of ['FIFA', 'NCC', 'NFPA', 'XX']) for (const cap of [1, 750, 10000, 43210]) for (const S of [1, 3, 4]) for (const sz of ['flow', 'min']) {
    const o = Object.assign(Stadium.defaults(rule), { capacity: cap, stands: S, sizeAisles: sz, riser: 0.2 + 0.07 * S, clear: 0.28 + 0.05 * S, rows: cap === 750 ? 9 : null, flowMin: sz === 'flow' ? 8 : 2.5 });
    cases.push({ o, p: Stadium.plan(o) });
  }
  fs.writeFileSync(path.join(out, 'plan_cases.json'), JSON.stringify(cases));
  console.log('plan cases', cases.length);
}
