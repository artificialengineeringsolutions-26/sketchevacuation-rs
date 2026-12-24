/* Writes the Pathfinder comparison cases as project files, with the web engine's own results for seeds 1 to 10.
   The case models, and the Pathfinder exit times (AES's own Pathfinder 2026.2 steering runs, 4-10 Dec 2026, numbers
   only), are read from the web app's features.js (PF_CASES); each project is completed exactly as the web app's
   Verification page completes it. Nothing of Pathfinder's is read or copied: outputs are compared, no more.
   Usage: node tools/pathfinder_cases.js <webdir> <outdir> */
const path = require('path'), fs = require('fs');
const web = path.resolve(process.argv[2]), out = path.resolve(process.argv[3]);
const D = require(path.join(web, 'data.js')), Engine = require(path.join(web, 'engine.js'));
const line = fs.readFileSync(path.join(web, 'features.js'), 'utf8').split('\n').find(l => l.includes('const PF_CASES'));
const C = JSON.parse(line.slice(line.indexOf('{'), line.lastIndexOf('}') + 1));
const r1 = x => Math.round(x * 1000) / 1000;
const index = {};
for (const key of Object.keys(C)) {
  const c = C[key], web_t = [], web_last10 = [];
  let project = null;
  for (let seed = 1; seed <= 10; seed++) {
    const p = D.defaultProfiles().slice(0, 1); p[0].vary = 0;
    const M = JSON.parse(JSON.stringify(c.model)); M.v = 2; M.code = 'NCC'; M.profiles = p;
    for (const kk of ['doors', 'exits', 'obstacles', 'links', 'elevators', 'regions']) M[kk] = M[kk] || [];
    M.rooms.forEach(r => Object.assign(r, { usage: '', factor: 0, speedMod: 1, capacity: 0, profile: 'p1' }, r));
    M.params = Object.assign(D.defaultParams(), { mode: 'steering', boundary: 0.15, seed }, c.params || {});
    if (seed === 1) project = JSON.parse(JSON.stringify(M));
    const model = Engine.buildModel(M), sim = Engine.createSim(model, M.profiles, model.rooms.map(r => r.load));
    const outs = []; let was = 0;
    while (!sim.done && sim.t < 1500) { sim.step(0.05); while (was < sim.out) { outs.push(sim.t); was++; } }
    web_t.push(sim.out < sim.n ? null : r1(sim.summary().time));
    web_last10.push(outs.length >= 11 ? r1(outs[outs.length - 1] - outs[outs.length - 11]) : null);
  }
  fs.writeFileSync(path.join(out, key + '.json'), JSON.stringify(project));
  index[key] = { name: c.name, pathfinder: c.pf, web: web_t, web_last10 };
  const m = a => a.reduce((x, y) => x + y, 0) / a.length;
  console.log(key, 'Pathfinder', m(c.pf).toFixed(1), 'web', m(web_t).toFixed(1), 'last ten', m(web_last10).toFixed(2));
}
fs.writeFileSync(path.join(out, 'cases.json'), JSON.stringify(index, null, 1));
