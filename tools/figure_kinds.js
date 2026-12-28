/* Writes the web app's figure kinds, heights and the kind it picks for a list of profile names (figures.js kindOf).
   Usage: node figure_kinds.js <webdir> <out.json> */
const path = require('path'), fs = require('fs');
global.window = { ES: {} };
require(path.resolve(process.argv[2], 'figures.js'));
const F = global.window.ES.figures, D = require(path.resolve(process.argv[2], 'data.js'));
const names = D.PROFILE_PRESETS.map(p => p.name).concat(['Adults', 'Wheelchair user', 'Patient in bed', 'Trolley', 'Patient (walking)', 'Child', 'School group', 'Teenagers', 'Older adults', 'Elderly', 'Senior', 'Walking aid', 'Uses a cane', 'Maintenance', 'Contractor', 'Staff', 'Fire warden', 'Employee', 'Visitors', '']);
const cases = [...new Set(names)].map(n => [n, null, F.kindOf({ name: n })]);
for (const k of F.KINDS) cases.push(['Anything', k[0], F.kindOf({ name: 'Anything', figure: k[0] })]);
cases.push(['Wheelchair user', 'nonsense', F.kindOf({ name: 'Wheelchair user', figure: 'nonsense' })]);
const presets = D.PROFILE_PRESETS.map(p => [p.name, p.figure || null, F.kindOf(p)]);
fs.writeFileSync(process.argv[3], JSON.stringify({ kinds: F.KINDS, height: F.HEIGHT, cases, presets }, null, 1));
console.log(cases.length, 'cases', presets.length, 'presets');
