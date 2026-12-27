//! IFC import (Revit: File > Export > IFC). Reads the STEP text: storeys, rooms (IfcSpace), doors, stairs and
//! walls (as a background). Geometry is followed through local placements, extrusions, mapped items, faceted and
//! polygonal solids; everything comes out in metres. A port of the web app's ifc.js: the two give the same
//! result on the same file (tests/ifc.rs). Where the web reader relies on JavaScript's number rules
//! (an absent value counts as 0), this does the same, through `num` and `fin`.
//!
//! Unlike the web reader, this one refuses a file it cannot trust, and says why. The file must end properly (every
//! entity closed, `ENDSEC;` and `END-ISO-10303-21;` present), every entity it refers to must be in it, and
//! placements, curves and lists must stay within the limits below. Part of a building is never returned.
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Clone, Debug)]
enum V {
    Null,
    Num(f64),
    Str(String),
    Ref(usize),
    En(String),
    List(Vec<V>),
}
static NULL: V = V::Null;
/// JavaScript's Number(v): an absent value is 0, text and objects are NaN.
fn num(v: &V) -> f64 {
    match v {
        V::Null => 0.0,
        V::Num(n) => *n,
        V::Str(s) => s
            .trim()
            .parse()
            .unwrap_or(if s.trim().is_empty() { 0.0 } else { f64::NAN }),
        _ => f64::NAN,
    }
}
/// JavaScript's isFinite(a[i]); a missing argument is not finite.
fn fin(a: &[V], i: usize) -> bool {
    a.get(i).map(|v| num(v).is_finite()).unwrap_or(false)
}
fn truthy(v: &V) -> bool {
    match v {
        V::Null => false,
        V::Num(n) => *n != 0.0 && !n.is_nan(),
        V::Str(s) => !s.is_empty(),
        _ => true,
    }
}
fn text_of(v: &V) -> String {
    match v {
        V::Str(s) => s.clone(),
        V::Num(n) => format!("{n}"),
        _ => String::new(),
    }
}
struct Ent {
    id: usize,
    typ: String,
    a: Vec<V>,
}
fn arg(e: &Ent, i: usize) -> &V {
    e.a.get(i).unwrap_or(&NULL)
}
fn list(v: &V) -> &[V] {
    match v {
        V::List(l) => l,
        _ => &[],
    }
}

fn decode(s: &str) -> String {
    if !s.contains('\\') {
        return s.to_string();
    }
    let c: Vec<char> = s.chars().collect();
    let up = |i: usize, t: &str| {
        c.len() >= i + t.len()
            && c[i..i + t.len()]
                .iter()
                .collect::<String>()
                .eq_ignore_ascii_case(t)
    };
    let mut out = String::new();
    let mut i = 0;
    while i < c.len() {
        if up(i, "\\X2\\") {
            let mut j = i + 4;
            let mut hex = String::new();
            while j < c.len() && c[j].is_ascii_hexdigit() {
                hex.push(c[j]);
                j += 1;
            }
            if up(j, "\\X0\\") {
                let mut units = vec![];
                let h: Vec<char> = hex.chars().collect();
                let mut k = 0;
                while k + 4 <= h.len() {
                    units.push(
                        u16::from_str_radix(&h[k..k + 4].iter().collect::<String>(), 16)
                            .unwrap_or(0xFFFD),
                    );
                    k += 4;
                }
                out.push_str(&String::from_utf16_lossy(&units));
                i = j + 4;
                continue;
            }
        }
        if up(i, "\\X\\")
            && i + 5 <= c.len()
            && c[i + 3].is_ascii_hexdigit()
            && c[i + 4].is_ascii_hexdigit()
        {
            let v =
                u32::from_str_radix(&c[i + 3..i + 5].iter().collect::<String>(), 16).unwrap_or(63);
            out.push(char::from_u32(v).unwrap_or('?'));
            i += 5;
            continue;
        }
        if up(i, "\\S\\") && i + 3 < c.len() {
            out.push(char::from_u32(c[i + 3] as u32 + 128).unwrap_or('?'));
            i += 4;
            continue;
        }
        out.push(c[i]);
        i += 1;
    }
    out
}
/// Lists inside lists deeper than this are refused. The deepest list an IFC entity uses is a few levels, and the
/// reader calls itself once a level, so a damaged file could otherwise use up the stack.
const MAX_NEST: usize = 200;
/// Placements that each stand on another. A building needs about ten (site, building, storey, element, part).
const MAX_PLACEMENTS: usize = 1_000;
/// Curves made of other curves, one inside another.
const MAX_CURVE_NEST: usize = 50;
/// Points and pieces read for the shape of one room, door, flight or wall. Curves or shapes that each use the next
/// one twice double the work at every level, so a small damaged file could otherwise keep the reader busy for ever.
const MAX_SHAPE_STEPS: usize = 5_000_000;
/// A room, door, stair or wall longer than this, in metres, comes from a damaged coordinate, not from a building.
const MAX_PART_M: f64 = 5_000.0;
/// Parts further apart than this, in metres, are not on the Earth. (A wall left at the origin of a model drawn in map
/// coordinates can be thousands of kilometres from the building: that is read, with a warning.)
const MAX_EARTH_M: f64 = 2.0e7;
const DAMAGED: &str = "This is not a valid IFC file";
const INCOMPLETE: &str = "The file is incomplete";
const NOTHING: &str = "Nothing was loaded. Copy or export the file again.";

/// Why reading stopped.
enum Stop {
    /// The text ended first.
    Cut,
    Bad(String),
}
/// The entity number that starts at t[j], and where it ends. None when it is too long to hold.
fn entity_number(t: &[u8], mut j: usize) -> (Option<usize>, usize) {
    let mut v = Some(0usize);
    while j < t.len() && t[j].is_ascii_digit() {
        let d = (t[j] - b'0') as usize;
        v = v.and_then(|v| v.checked_mul(10)?.checked_add(d));
        j += 1;
    }
    (v, j)
}
fn number_at(t: &[u8], a: usize) -> Result<(usize, usize), Stop> {
    let (v, b) = entity_number(t, a);
    if b >= t.len() {
        return Err(Stop::Cut);
    }
    if a == b {
        return Err(Stop::Bad("has a # with no number after it".into()));
    }
    let v = v.ok_or_else(|| {
        let s = String::from_utf8_lossy(&t[a..b.min(a + 24)]).to_string();
        Stop::Bad(format!("has an entity number that is too long (#{s})"))
    })?;
    Ok((v, b))
}
/// Past spaces, line ends and comments.
fn skip(t: &[u8], mut i: usize) -> Result<usize, Stop> {
    loop {
        while i < t.len() && t[i].is_ascii_whitespace() {
            i += 1;
        }
        if !t[i..].starts_with(b"/*") {
            return Ok(i);
        }
        i = (i + 2..t.len())
            .find(|&k| t[k..].starts_with(b"*/"))
            .ok_or(Stop::Cut)?
            + 2;
    }
}
/// The text between quotes that opens at t[i], and where it ends. A quote inside it is written twice.
fn quoted(t: &[u8], i: usize) -> Result<(Vec<u8>, usize), Stop> {
    let (mut s, mut j) = (vec![], i + 1);
    loop {
        match t.get(j) {
            None => return Err(Stop::Cut),
            Some(b'\'') if t.get(j + 1) == Some(&b'\'') => {
                s.push(b'\'');
                j += 2;
            }
            Some(b'\'') => return Ok((s, j + 1)),
            Some(&c) => {
                s.push(c);
                j += 1;
            }
        }
    }
}
fn word_end(t: &[u8], mut j: usize) -> usize {
    while j < t.len() && (t[j].is_ascii_alphanumeric() || t[j] == b'_') {
        j += 1;
    }
    j
}
fn shown(t: &[u8], i: usize) -> String {
    String::from_utf8_lossy(&t[i..t.len().min(i + 12)])
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}
/// Read a parenthesised argument list starting at t[p] == '('.
fn args(t: &[u8], p: usize, depth: usize) -> Result<(Vec<V>, usize), Stop> {
    if depth > MAX_NEST {
        return Err(Stop::Bad(format!(
            "has lists nested more than {MAX_NEST} deep"
        )));
    }
    let mut out = vec![];
    let mut i = p + 1;
    loop {
        i = skip(t, i)?;
        let Some(&c) = t.get(i) else {
            return Err(Stop::Cut);
        };
        match c {
            b')' => return Ok((out, i + 1)),
            b',' => i += 1,
            b'(' => {
                let (v, e) = args(t, i, depth + 1)?;
                out.push(V::List(v));
                i = e;
            }
            b'\'' => {
                let (s, e) = quoted(t, i)?;
                out.push(V::Str(decode(&String::from_utf8_lossy(&s))));
                i = e;
            }
            b'#' => {
                let (v, e) = number_at(t, i + 1)?;
                out.push(V::Ref(v));
                i = e;
            }
            b'$' | b'*' => {
                out.push(V::Null);
                i += 1;
            }
            b'.' if !t.get(i + 1).is_some_and(|c| c.is_ascii_digit()) => {
                let j = word_end(t, i + 1);
                match t.get(j) {
                    None => return Err(Stop::Cut),
                    Some(b'.') => {}
                    _ => return Err(Stop::Bad(format!("has \"{}\" in it", shown(t, i)))),
                }
                out.push(V::En(String::from_utf8_lossy(&t[i + 1..j]).to_string()));
                i = j + 1;
            }
            b'"' => {
                let j = (i + 1..t.len()).find(|&k| t[k] == b'"').ok_or(Stop::Cut)?;
                out.push(V::Str(String::from_utf8_lossy(&t[i + 1..j]).to_string()));
                i = j + 1;
            }
            _ if c.is_ascii_alphabetic() => {
                // typed value, e.g. IFCLENGTHMEASURE(0.3048)
                let j = skip(t, word_end(t, i))?;
                match t.get(j) {
                    None => return Err(Stop::Cut),
                    Some(b'(') => {}
                    _ => return Err(Stop::Bad(format!("has \"{}\" in it", shown(t, i)))),
                }
                let (mut v, e) = args(t, j, depth + 1)?;
                out.push(if v.len() == 1 {
                    v.remove(0)
                } else {
                    V::List(v)
                });
                i = e;
            }
            _ => {
                let mut j = i;
                while j < t.len() && matches!(t[j], b'0'..=b'9' | b'+' | b'-' | b'.' | b'e' | b'E')
                {
                    j += 1;
                }
                if j >= t.len() {
                    return Err(Stop::Cut);
                }
                if t[i] == b';' {
                    return Err(Stop::Bad("is not closed: a \")\" is missing".into()));
                }
                let v = String::from_utf8_lossy(&t[i..j])
                    .parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .ok_or_else(|| {
                        Stop::Bad(format!("has \"{}\" where a number should be", shown(t, i)))
                    })?;
                out.push(V::Num(v));
                i = j;
            }
        }
    }
}
/// The word at t[i] (keywords of the file itself have hyphens), and where it ends.
fn keyword(t: &[u8], i: usize) -> (&[u8], usize) {
    let mut j = i;
    while j < t.len() && (t[j].is_ascii_alphanumeric() || matches!(t[j], b'_' | b'-')) {
        j += 1;
    }
    (&t[i..j], j)
}
/// `;` after a keyword or an entity.
fn semicolon(t: &[u8], i: usize) -> Result<usize, Stop> {
    let i = skip(t, i)?;
    match t.get(i) {
        None => Err(Stop::Cut),
        Some(b';') => Ok(i + 1),
        _ => Err(Stop::Bad(format!(
            "is followed by \"{}\" where \";\" should be",
            shown(t, i)
        ))),
    }
}
/// Past one statement that is not needed (header lines, sections other than DATA).
fn pass(t: &[u8], mut i: usize) -> Result<usize, Stop> {
    loop {
        i = skip(t, i)?;
        match t.get(i) {
            None => return Err(Stop::Cut),
            Some(b';') => return Ok(i + 1),
            Some(b'\'') => i = quoted(t, i)?.1,
            _ => i += 1,
        }
    }
}
/// One entity, `#1=TYPE(...);`, starting at t[i] == '#'.
fn entity(t: &[u8], i: usize) -> Result<(Ent, usize), Stop> {
    let (id, j) = number_at(t, i + 1)?;
    let j = skip(t, j)?;
    match t.get(j) {
        None => return Err(Stop::Cut),
        Some(b'=') => {}
        _ => return Err(Stop::Bad("has no \"=\" after its number".into())),
    }
    let j = skip(t, j + 1)?;
    let e = word_end(t, j);
    let typ = String::from_utf8_lossy(&t[j..e]).to_uppercase();
    let k = skip(t, e)?;
    match t.get(k) {
        None => return Err(Stop::Cut),
        Some(b'(') => {}
        _ => return Err(Stop::Bad("has no list of values after its type".into())),
    }
    let (a, end) = args(t, k, 0)?;
    Ok((Ent { id, typ, a }, semicolon(t, end)?))
}
/// Entities the others refer to that are not in the file: (missing, one that uses it), in number order.
fn missing_refs(ents: &[Ent]) -> Vec<(usize, usize)> {
    fn walk(v: &V, f: &mut dyn FnMut(usize)) {
        match v {
            V::Ref(r) => f(*r),
            V::List(l) => l.iter().for_each(|x| walk(x, f)),
            _ => {}
        }
    }
    let have: HashSet<usize> = ents.iter().map(|e| e.id).collect();
    let mut out: BTreeMap<usize, usize> = BTreeMap::new();
    for e in ents {
        for v in &e.a {
            walk(v, &mut |r| {
                if !have.contains(&r) {
                    out.entry(r).or_insert(e.id);
                }
            });
        }
    }
    out.into_iter().collect()
}
fn missing_text(m: &[(usize, usize)]) -> String {
    let names: Vec<String> = m
        .iter()
        .take(3)
        .map(|(r, by)| format!("#{r} (used by #{by})"))
        .collect();
    format!(
        "{} {} it uses {} not in it: {}{}",
        m.len(),
        if m.len() == 1 { "entity" } else { "entities" },
        if m.len() == 1 { "is" } else { "are" },
        names.join(", "),
        if m.len() > 3 { " and others" } else { "" }
    )
}
/// Read every entity, or say why the file cannot be used.
fn parse(text: &str) -> Result<Vec<Ent>, String> {
    let head = text.trim_start_matches(|c: char| {
        // a byte order mark, read as UTF-8 or byte by byte
        c.is_whitespace() || matches!(c, '\u{feff}' | '\u{ef}' | '\u{bb}' | '\u{bf}')
    });
    if head.starts_with("PK\u{3}\u{4}") {
        return Err("This is a zip file. Take the .ifc file out of it first.".into());
    }
    if head.chars().take(64).filter(|c| *c == '\0').count() > 8 {
        return Err("This file is saved as UTF-16 text. An IFC file is plain (8-bit) text: export it again, or save it as UTF-8.".into());
    }
    let t = head.as_bytes();
    let mut ents: Vec<Ent> = vec![];
    let line = |i: usize| t[..i].iter().filter(|&&c| c == b'\n').count() + 1;
    let mut have_data = false;
    // where the text stopped, for the message
    let mut at = String::new();
    let mut in_data = false;
    let mut start = 0;
    let r: Result<(), Stop> = (|| {
        let (w, e) = keyword(t, 0);
        if w != b"ISO-10303-21" {
            // a file cut inside its very first word is not told apart from any other text
            return Err(Stop::Bad(String::new()));
        }
        let mut i = semicolon(t, e)?;
        loop {
            i = skip(t, i)?;
            start = i;
            if i >= t.len() {
                return Err(Stop::Cut);
            }
            if in_data && t[i] == b'#' {
                let (e, end) = entity(t, i)?;
                ents.push(e);
                i = end;
                continue;
            }
            let (w, e) = keyword(t, i);
            if e >= t.len() {
                return Err(Stop::Cut);
            }
            match w {
                b"ENDSEC" => {
                    i = semicolon(t, e)?;
                    in_data = false;
                }
                _ if in_data => {
                    return Err(Stop::Bad(format!(
                        "has \"{}\" where an entity should start",
                        shown(t, i)
                    )))
                }
                b"END-ISO-10303-21" => {
                    semicolon(t, e)?;
                    return Ok(());
                }
                b"DATA" => {
                    i = pass(t, e)?;
                    in_data = true;
                    have_data = true;
                }
                _ => i = pass(t, i)?,
            }
        }
    })();
    match r {
        Ok(()) if !have_data => Err("This is not an IFC file (no DATA section).".into()),
        Ok(()) => {
            let m = missing_refs(&ents);
            if m.is_empty() {
                return Ok(ents);
            }
            Err(format!("{INCOMPLETE}: {}. {NOTHING}", missing_text(&m)))
        }
        Err(Stop::Bad(e)) if e.is_empty() => {
            Err("This is not an IFC file (it does not start with ISO-10303-21).".into())
        }
        Err(Stop::Bad(e)) => {
            let id = if in_data && t[start] == b'#' {
                match entity_number(t, start + 1) {
                    (Some(v), _) => format!("entity #{v} "),
                    _ => "it ".into(),
                }
            } else {
                "it ".into()
            };
            Err(format!(
                "{DAMAGED}: at line {}, {id}{e}. {NOTHING}",
                line(start)
            ))
        }
        Err(Stop::Cut) => {
            if !have_data {
                at.push_str("it stops before its building data");
            } else if in_data && t.get(start) == Some(&b'#') {
                let id = match entity_number(t, start + 1) {
                    (Some(v), end) if end < t.len() => format!("entity #{v}"),
                    // its number may be cut short too
                    _ => "an entity".into(),
                };
                at.push_str(&format!(
                    "it stops in the middle of {id} (line {})",
                    line(start)
                ));
            } else if in_data {
                at.push_str(&format!("it stops at line {}, after ", line(start)));
                match ents.last() {
                    Some(e) => at.push_str(&format!("entity #{}", e.id)),
                    None => at.push_str("the start of its building data"),
                }
            } else {
                at.push_str("the building data is closed but the file is not");
            }
            at.push_str(if in_data || !have_data {
                ". The end of the data (ENDSEC;) and the end marker (END-ISO-10303-21;) are missing"
            } else {
                ". The end marker (END-ISO-10303-21;) is missing"
            });
            let m = missing_refs(&ents);
            if !m.is_empty() {
                at.push_str(&format!(", and {}", missing_text(&m)));
            }
            Err(format!("{INCOMPLETE}: {at}. {NOTHING}"))
        }
    }
}
/// Every placement must reach one that stands on nothing, within the limit and without coming back to itself.
/// Checked for the whole file before any is used, one link at a time (no call inside a call).
fn check_placements(rd: &Rd) -> Result<(), String> {
    // links above each placement already followed, itself included
    let mut links: HashMap<usize, usize> = HashMap::new();
    for e in rd.ents.iter().filter(|e| e.typ == "IFCLOCALPLACEMENT") {
        let mut path: Vec<usize> = vec![];
        let mut on_path: HashSet<usize> = HashSet::new();
        let mut cur = Some(e);
        let mut above = 0;
        while let Some(p) = cur.filter(|p| p.typ == "IFCLOCALPLACEMENT") {
            if let Some(n) = links.get(&p.id) {
                above = *n;
                break;
            }
            if !on_path.insert(p.id) {
                return Err(format!(
                    "{DAMAGED}: placement #{} stands on itself, through {} placement(s). {NOTHING}",
                    p.id,
                    path.len() - path.iter().position(|&q| q == p.id).unwrap_or(0)
                ));
            }
            path.push(p.id);
            if path.len() > MAX_PLACEMENTS {
                break;
            }
            cur = rd.get(arg(p, 0));
        }
        if path.len() + above > MAX_PLACEMENTS {
            return Err(format!(
                "{DAMAGED}: more than {MAX_PLACEMENTS} placements stand one on another above #{}. {NOTHING}",
                e.id
            ));
        }
        for id in path.iter().rev() {
            above += 1;
            links.insert(*id, above);
        }
    }
    Ok(())
}

type M4 = [f64; 16];
type P3 = [f64; 3];
const I4: M4 = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];
fn mul(a: &M4, b: &M4) -> M4 {
    let mut o = [0.0; 16];
    for c in 0..4 {
        for r in 0..4 {
            for k in 0..4 {
                o[c * 4 + r] += a[k * 4 + r] * b[c * 4 + k];
            }
        }
    }
    o
}
fn app(m: &M4, p: P3) -> P3 {
    [
        m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12],
        m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13],
        m[2] * p[0] + m[6] * p[1] + m[10] * p[2] + m[14],
    ]
}
fn hyp3(v: P3) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}
fn norm(v: P3) -> P3 {
    let l = hyp3(v);
    let l = if l == 0.0 || l.is_nan() { 1.0 } else { l };
    [v[0] / l, v[1] / l, v[2] / l]
}
fn cross(a: P3, b: P3) -> P3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn dot(a: P3, b: P3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn frame(o: P3, z: P3, x: P3) -> M4 {
    let z = norm(z);
    let x = norm(x);
    let d = dot(x, z);
    let x = norm([x[0] - z[0] * d, x[1] - z[1] * d, x[2] - z[2] * d]);
    let y = cross(z, x);
    [
        x[0], x[1], x[2], 0.0, y[0], y[1], y[2], 0.0, z[0], z[1], z[2], 0.0, o[0], o[1], o[2], 1.0,
    ]
}
fn poly_area(p: &[P3]) -> f64 {
    let mut s = 0.0;
    for k in 0..p.len() {
        let (a, b) = (p[k], p[(k + 1) % p.len()]);
        s += a[0] * b[1] - b[0] * a[1];
    }
    s.abs() / 2.0
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Storey {
    pub id: usize,
    pub name: String,
    pub z: f64,
    pub zw: f64,
}
#[derive(Clone, Debug, Default)]
pub struct Space {
    pub name: String,
    /// index into `storeys`
    pub storey: usize,
    pub pts: Vec<[f64; 2]>,
}
#[derive(Clone, Debug, Default)]
pub struct Door {
    pub name: String,
    pub storey: usize,
    pub a: [f64; 2],
    pub b: [f64; 2],
    pub thick: f64,
    pub width: f64,
}
#[derive(Clone, Debug, Default)]
pub struct Stair {
    pub name: String,
    pub a: [f64; 2],
    pub b: [f64; 2],
    pub from: usize,
    pub to: usize,
    pub width: f64,
    pub riser: Option<f64>,
    pub tread: Option<f64>,
    pub flights: usize,
    pub speed_mod: f64,
}
#[derive(Clone, Debug, Default)]
pub struct Wall {
    pub storey: usize,
    pub pts: Vec<[f64; 2]>,
    pub column: bool,
}
#[derive(Clone, Debug, Default)]
pub struct IfcData {
    pub storeys: Vec<Storey>,
    pub spaces: Vec<Space>,
    pub doors: Vec<Door>,
    pub stairs: Vec<Stair>,
    pub walls: Vec<Wall>,
    pub lifts: usize,
    pub unit: f64,
    pub unit_name: String,
    pub schema: String,
    pub warnings: Vec<String>,
    pub entities: usize,
}

#[derive(Default)]
struct Acc {
    pts: Vec<P3>,
    foot: Vec<Vec<P3>>,
    faces: Vec<Vec<P3>>,
}
struct Rd {
    ents: Vec<Ent>,
    ix: HashMap<usize, usize>,
    plc: HashMap<usize, M4>,
    unit: f64,
    /// points and pieces read for the shape in hand (see MAX_SHAPE_STEPS)
    steps: Cell<usize>,
    /// a curve in the shape in hand is nested deeper than MAX_CURVE_NEST
    deep: Cell<bool>,
}
impl Rd {
    /// Count `n` more points or pieces; false when the shape in hand has had its share.
    fn spend(&self, n: usize) -> bool {
        self.steps.set(self.steps.get().saturating_add(n));
        self.steps.get() <= MAX_SHAPE_STEPS && !self.deep.get()
    }
    fn get(&self, v: &V) -> Option<&Ent> {
        match v {
            V::Ref(r) => self.ix.get(r).map(|&k| &self.ents[k]),
            _ => None,
        }
    }
    fn by_id(&self, id: usize) -> Option<&Ent> {
        self.ix.get(&id).map(|&k| &self.ents[k])
    }
    fn coords(v: &V) -> P3 {
        let c = list(v);
        let g = |k: usize| {
            let x = c.get(k).map(num).unwrap_or(0.0);
            if x.is_nan() {
                0.0
            } else {
                x
            }
        };
        [g(0), g(1), g(2)]
    }
    fn pt(&self, v: &V) -> P3 {
        match self.get(v) {
            Some(e) => Self::coords(arg(e, 0)),
            None => [0.0, 0.0, 0.0],
        }
    }
    fn dir(&self, v: &V, d: P3) -> P3 {
        match self.get(v) {
            Some(e) => Self::coords(arg(e, 0)),
            None => d,
        }
    }
    fn axis3(&self, v: &V) -> M4 {
        let Some(e) = self.get(v) else { return I4 };
        if e.typ == "IFCAXIS2PLACEMENT2D" {
            return frame(
                self.pt(arg(e, 0)),
                [0.0, 0.0, 1.0],
                self.dir(arg(e, 1), [1.0, 0.0, 0.0]),
            );
        }
        frame(
            self.pt(arg(e, 0)),
            self.dir(arg(e, 1), [0.0, 0.0, 1.0]),
            self.dir(arg(e, 2), [1.0, 0.0, 0.0]),
        )
    }
    /// Where a placement puts things. The chain it stands on is followed one link at a time; `check_placements` has
    /// already refused a chain that is too long or comes back to itself.
    fn placement(&mut self, v: &V) -> M4 {
        let mut chain: Vec<usize> = vec![];
        let mut cur = v;
        let mut m = I4;
        while let V::Ref(id) = cur {
            if let Some(known) = self.plc.get(id) {
                m = *known;
                break;
            }
            match self.get(cur) {
                Some(e) if e.typ == "IFCLOCALPLACEMENT" && chain.len() < MAX_PLACEMENTS => {
                    chain.push(*id);
                    cur = arg(e, 0);
                }
                _ => break,
            }
        }
        for id in chain.into_iter().rev() {
            if let Some(e) = self.by_id(id) {
                m = mul(&m, &self.axis3(arg(e, 1)));
            }
            self.plc.insert(id, m);
        }
        m
    }
    fn cto(&self, e: Option<&Ent>) -> M4 {
        let Some(e) = e else { return I4 };
        let s = if fin(&e.a, 3) { num(arg(e, 3)) } else { 1.0 };
        let (x, z) = (
            self.dir(arg(e, 0), [1.0, 0.0, 0.0]),
            self.dir(arg(e, 4), [0.0, 0.0, 1.0]),
        );
        let mut f = frame(self.pt(arg(e, 2)), z, x);
        for v in f.iter_mut().take(12) {
            *v *= s;
        }
        f
    }
    fn curve(&self, v: &V) -> Vec<P3> {
        self.curve_in(v, &mut vec![])
    }
    /// `open` holds the curves being read, so a curve that is made of itself (a damaged file) ends there.
    fn curve_in(&self, v: &V, open: &mut Vec<usize>) -> Vec<P3> {
        let Some(e) = self.get(v) else { return vec![] };
        if open.contains(&e.id) {
            return vec![];
        }
        if open.len() >= MAX_CURVE_NEST {
            self.deep.set(true);
        }
        if !self.spend(1) {
            return vec![];
        }
        open.push(e.id);
        let pts = self.curve_pts(e, open);
        self.spend(pts.len());
        open.pop();
        pts
    }
    fn curve_pts(&self, e: &Ent, open: &mut Vec<usize>) -> Vec<P3> {
        match e.typ.as_str() {
            "IFCPOLYLINE" => list(arg(e, 0)).iter().map(|q| self.pt(q)).collect(),
            "IFCINDEXEDPOLYCURVE" => {
                let l = self
                    .get(arg(e, 0))
                    .map(|p| list(arg(p, 0)).to_vec())
                    .unwrap_or_default();
                let mut idx: Vec<usize> = vec![];
                let segs = list(arg(e, 1));
                if !segs.is_empty() {
                    for s in segs {
                        let s = list(s);
                        let ii = match s.first() {
                            Some(V::List(inner)) => inner.as_slice(),
                            _ => s,
                        };
                        idx.extend(ii.iter().map(|x| num(x) as usize));
                    }
                } else {
                    idx = (1..=l.len()).collect();
                }
                let mut out: Vec<usize> = vec![];
                for k in idx {
                    if k >= 1 && k <= l.len() && out.last() != Some(&k) {
                        out.push(k);
                    }
                }
                out.iter().map(|&k| Self::coords(&l[k - 1])).collect()
            }
            "IFCCOMPOSITECURVE" => {
                let mut out = vec![];
                for s in list(arg(e, 0)) {
                    let Some(seg) = self.get(s) else { continue };
                    let mut p = self.curve_in(arg(seg, 2), open);
                    if matches!(arg(seg, 1), V::En(x) if x == "F") {
                        p.reverse();
                    }
                    out.extend(p);
                }
                out
            }
            "IFCTRIMMEDCURVE" => self.curve_in(arg(e, 0), open),
            _ => vec![],
        }
    }
    fn profile(&self, v: &V) -> Vec<P3> {
        let Some(e) = self.get(v) else { return vec![] };
        match e.typ.as_str() {
            "IFCARBITRARYCLOSEDPROFILEDEF" | "IFCARBITRARYPROFILEDEFWITHVOIDS" => {
                self.curve(arg(e, 2))
            }
            "IFCRECTANGLEPROFILEDEF" | "IFCROUNDEDRECTANGLEPROFILEDEF" => {
                let m = self.axis3(arg(e, 2));
                let (hx, hy) = (num(arg(e, 3)) / 2.0, num(arg(e, 4)) / 2.0);
                [
                    [-hx, -hy, 0.0],
                    [hx, -hy, 0.0],
                    [hx, hy, 0.0],
                    [-hx, hy, 0.0],
                ]
                .iter()
                .map(|p| app(&m, *p))
                .collect()
            }
            "IFCCIRCLEPROFILEDEF" => {
                let m = self.axis3(arg(e, 2));
                let r = num(arg(e, 3));
                (0..16)
                    .map(|k| {
                        let a = k as f64 * std::f64::consts::PI / 8.0;
                        app(&m, [r * a.cos(), r * a.sin(), 0.0])
                    })
                    .collect()
            }
            _ => vec![],
        }
    }
    fn item(&self, v: &V, m0: &M4, acc: &mut Acc, depth: usize) {
        let Some(e) = self.get(v) else { return };
        if depth > 24 || !self.spend(1) {
            return;
        }
        match e.typ.as_str() {
            "IFCEXTRUDEDAREASOLID" | "IFCEXTRUDEDAREASOLIDTAPERED" => {
                let m = mul(m0, &self.axis3(arg(e, 1)));
                let d = self.dir(arg(e, 2), [0.0, 0.0, 1.0]);
                let depth_v = if truthy(arg(e, 3)) {
                    num(arg(e, 3))
                } else {
                    0.0
                };
                let pr = self.profile(arg(e, 0));
                if pr.len() < 2 {
                    return;
                }
                let bot: Vec<P3> = pr.iter().map(|p| app(&m, *p)).collect();
                let top: Vec<P3> = pr
                    .iter()
                    .map(|p| {
                        app(
                            &m,
                            [
                                p[0] + d[0] * depth_v,
                                p[1] + d[1] * depth_v,
                                p[2] + d[2] * depth_v,
                            ],
                        )
                    })
                    .collect();
                acc.pts.extend(bot.iter().copied());
                acc.pts.extend(top);
                let z_axis = norm([m[8], m[9], m[10]]);
                let ext = norm([
                    m[0] * d[0] + m[4] * d[1] + m[8] * d[2],
                    m[1] * d[0] + m[5] * d[1] + m[9] * d[2],
                    m[2] * d[0] + m[6] * d[1] + m[10] * d[2],
                ]);
                if ext[2].abs() > 0.9 && z_axis[2].abs() > 0.9 {
                    acc.foot.push(bot);
                }
            }
            "IFCMAPPEDITEM" => {
                let Some(src) = self.get(arg(e, 0)) else {
                    return;
                };
                let m = mul(
                    &mul(m0, &self.cto(self.get(arg(e, 1)))),
                    &self.axis3(arg(src, 0)),
                );
                self.rep(self.get(arg(src, 1)), &m, acc, depth + 1);
            }
            "IFCBOOLEANCLIPPINGRESULT" | "IFCBOOLEANRESULT" => {
                self.item(arg(e, 1), m0, acc, depth + 1)
            }
            "IFCFACETEDBREP" | "IFCFACETEDBREPWITHVOIDS" => {
                self.shell(self.get(arg(e, 0)), m0, acc)
            }
            "IFCSHELLBASEDSURFACEMODEL" | "IFCFACEBASEDSURFACEMODEL" => {
                for s in list(arg(e, 0)) {
                    self.shell(self.get(s), m0, acc);
                }
            }
            "IFCPOLYGONALFACESET" => {
                let l = self
                    .get(arg(e, 0))
                    .map(|p| list(arg(p, 0)).to_vec())
                    .unwrap_or_default();
                for f in list(arg(e, 2)) {
                    let Some(fe) = self.get(f) else { continue };
                    let face: Vec<P3> = list(arg(fe, 0))
                        .iter()
                        .filter_map(|k| {
                            l.get((num(k) as usize).wrapping_sub(1))
                                .map(|c| app(m0, Self::coords(c)))
                        })
                        .collect();
                    if !self.spend(face.len()) {
                        return;
                    }
                    acc.pts.extend(face.iter().copied());
                    acc.faces.push(face);
                }
            }
            "IFCTRIANGULATEDFACESET" => {
                let l = self
                    .get(arg(e, 0))
                    .map(|p| list(arg(p, 0)).to_vec())
                    .unwrap_or_default();
                if !self.spend(l.len() + list(arg(e, 3)).len()) {
                    return;
                }
                let w: Vec<P3> = l.iter().map(|c| app(m0, Self::coords(c))).collect();
                acc.pts.extend(w.iter().copied());
                for t in list(arg(e, 3)) {
                    acc.faces.push(
                        list(t)
                            .iter()
                            .filter_map(|k| w.get((num(k) as usize).wrapping_sub(1)).copied())
                            .collect(),
                    );
                }
            }
            "IFCGEOMETRICCURVESET" | "IFCGEOMETRICSET" => {
                for c in list(arg(e, 0)) {
                    let p: Vec<P3> = self.curve(c).iter().map(|q| app(m0, *q)).collect();
                    if p.len() > 2 {
                        acc.pts.extend(p.iter().copied());
                        acc.foot.push(p);
                    }
                }
            }
            "IFCPOLYLINE" | "IFCINDEXEDPOLYCURVE" | "IFCCOMPOSITECURVE" => {
                let p: Vec<P3> = self.curve(v).iter().map(|q| app(m0, *q)).collect();
                if p.len() > 2 {
                    acc.pts.extend(p.iter().copied());
                    acc.foot.push(p);
                }
            }
            _ => {}
        }
    }
    fn shell(&self, sh: Option<&Ent>, m: &M4, acc: &mut Acc) {
        let Some(sh) = sh else { return };
        for fr in list(arg(sh, 0)) {
            let Some(f) = self.get(fr) else { continue };
            let bounds = list(arg(f, 0));
            for br in bounds {
                let Some(b) = self.get(br) else { continue };
                if b.typ != "IFCFACEOUTERBOUND" && bounds.len() > 1 {
                    continue;
                }
                let Some(lp) = self.get(arg(b, 0)) else {
                    continue;
                };
                if lp.typ != "IFCPOLYLOOP" {
                    continue;
                }
                if !self.spend(list(arg(lp, 0)).len()) {
                    return;
                }
                let ps: Vec<P3> = list(arg(lp, 0))
                    .iter()
                    .map(|q| app(m, self.pt(q)))
                    .collect();
                acc.pts.extend(ps.iter().copied());
                acc.faces.push(ps);
            }
        }
    }
    fn rep(&self, sr: Option<&Ent>, m: &M4, acc: &mut Acc, depth: usize) {
        let Some(sr) = sr else { return };
        for it in list(arg(sr, 3)) {
            self.item(it, m, acc, depth);
        }
    }
    /// All geometry of a product, its plan outline and its placement.
    fn geom(&mut self, id: usize) -> Result<(Acc, Option<Vec<P3>>, M4), String> {
        self.steps.set(0);
        self.deep.set(false);
        let (pl, pds) = {
            let p = self.by_id(id).unwrap();
            (arg(p, 5).clone(), arg(p, 6).clone())
        };
        let m = self.placement(&pl);
        let (mut acc, mut fp) = (Acc::default(), Acc::default());
        if let Some(pds) = self.get(&pds) {
            for r in list(arg(pds, 2)) {
                let Some(sr) = self.get(r) else { continue };
                let idn = text_of(arg(sr, 1)).to_lowercase();
                if idn == "footprint" {
                    self.rep(Some(sr), &m, &mut fp, 0);
                } else if idn == "body" || idn.is_empty() || idn == "facetation" || idn == "box" {
                    self.rep(Some(sr), &m, &mut acc, 0);
                }
            }
        }
        if !self.spend(0) {
            let e = self.by_id(id).unwrap();
            return Err(format!(
                "{DAMAGED}: the shape of #{id} ({}) {}. {NOTHING}",
                e.typ,
                if self.deep.get() {
                    format!("has curves nested more than {MAX_CURVE_NEST} deep")
                } else {
                    format!("needs more than {MAX_SHAPE_STEPS} points and pieces")
                }
            ));
        }
        if acc.pts.is_empty() && !fp.pts.is_empty() {
            acc.pts = fp.pts.clone();
        }
        let foot = self.outline(if !fp.foot.is_empty() { &fp } else { &acc });
        Ok((acc, foot, m))
    }
    fn outline(&self, acc: &Acc) -> Option<Vec<P3>> {
        let (mut best, mut ba) = (None, 0.0);
        for f in &acc.foot {
            let a = poly_area(f);
            if a > ba {
                ba = a;
                best = Some(f.clone());
            }
        }
        if best.is_some() {
            return best;
        }
        if acc.faces.is_empty() {
            return None;
        }
        let zmin = acc.pts.iter().fold(f64::INFINITY, |m, p| m.min(p[2]));
        let tol = 0.02 / self.unit;
        for f in &acc.faces {
            if f.len() < 3 || f.iter().any(|p| (p[2] - zmin).abs() > tol) {
                continue;
            }
            let a = poly_area(f);
            if a > ba {
                ba = a;
                best = Some(f.clone());
            }
        }
        best
    }
}
/// Extent of points in an element's own axes: (x0, x1, y0, y1).
fn span(pts: &[P3], o: P3, ox: P3, oy: P3) -> (f64, f64, f64, f64) {
    let (mut x0, mut x1, mut y0, mut y1) = (
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
    );
    for p in pts {
        let v = [p[0] - o[0], p[1] - o[1], p[2] - o[2]];
        let (lx, ly) = (dot(v, ox), dot(v, oy));
        x0 = x0.min(lx);
        x1 = x1.max(lx);
        y0 = y0.min(ly);
        y1 = y1.max(ly);
    }
    (x0, x1, y0, y1)
}

/// Longest side of the box round some points, in plan.
fn extent(pts: &[[f64; 2]]) -> f64 {
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for p in pts {
        for k in 0..2 {
            // f64::min and max pass over NaN, and a NaN must not
            if p[k].is_nan() {
                return f64::INFINITY;
            }
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    if pts.is_empty() {
        return 0.0;
    }
    (hi[0] - lo[0]).max(hi[1] - lo[1])
}

/// Read an IFC file: all of it, or an error that says what is wrong.
pub fn read(text: &str) -> Result<IfcData, String> {
    let ents = parse(text)?;
    let ix: HashMap<usize, usize> = ents.iter().enumerate().map(|(k, e)| (e.id, k)).collect();
    let mut rd = Rd {
        ents,
        ix,
        plc: HashMap::new(),
        unit: 1.0,
        steps: Cell::new(0),
        deep: Cell::new(false),
    };
    check_placements(&rd)?;
    let all = |rd: &Rd, ts: &[&str]| -> Vec<usize> {
        ts.iter()
            .flat_map(|t| rd.ents.iter().filter(move |e| e.typ == *t).map(|e| e.id))
            .collect()
    };
    let mut warnings = vec![];

    // length unit -> metres; only the units the project assigns count
    let (mut unit, mut unit_name) = (1.0, "metres".to_string());
    let assigned: Option<Vec<usize>> = all(&rd, &["IFCPROJECT"])
        .first()
        .and_then(|&p| rd.get(arg(rd.by_id(p).unwrap(), 8)))
        .map(|ua| {
            list(arg(ua, 0))
                .iter()
                .filter_map(|u| rd.get(u).map(|e| e.id))
                .collect()
        });
    let units = |rd: &Rd, t: &str| -> Vec<usize> {
        match &assigned {
            Some(a) => a
                .iter()
                .copied()
                .filter(|&u| rd.by_id(u).unwrap().typ == t)
                .collect(),
            None => all(rd, &[t]),
        }
    };
    let pre_of = |v: &V| match v {
        V::En(s) => Some(s.clone()),
        _ => None,
    };
    for u in units(&rd, "IFCSIUNIT") {
        let e = rd.by_id(u).unwrap();
        if !matches!(arg(e, 1), V::En(s) if s == "LENGTHUNIT") {
            continue;
        }
        let pre = pre_of(arg(e, 2));
        unit = match pre.as_deref() {
            Some("MILLI") => 0.001,
            Some("CENTI") => 0.01,
            Some("DECI") => 0.1,
            Some("KILO") => 1000.0,
            _ => 1.0,
        };
        unit_name = match pre {
            Some(p) => p.to_lowercase() + "metres",
            None => "metres".into(),
        };
    }
    for u in units(&rd, "IFCCONVERSIONBASEDUNIT") {
        let e = rd.by_id(u).unwrap();
        if !matches!(arg(e, 1), V::En(s) if s == "LENGTHUNIT") {
            continue;
        }
        let Some(mw) = rd.get(arg(e, 3)) else {
            continue;
        };
        let v = match arg(mw, 0) {
            V::List(l) => l.first().map(num).unwrap_or(f64::NAN),
            x => num(x),
        };
        if v.is_finite() && v > 0.0 {
            let pre = rd
                .get(arg(mw, 1))
                .filter(|b| b.typ == "IFCSIUNIT")
                .and_then(|b| pre_of(arg(b, 2)));
            unit = v * match pre.as_deref() {
                Some("MILLI") => 0.001,
                Some("CENTI") => 0.01,
                _ => 1.0,
            };
            unit_name = if truthy(arg(e, 2)) {
                text_of(arg(e, 2)).to_lowercase()
            } else {
                "converted".into()
            };
        }
    }
    rd.unit = unit;

    // storeys and what belongs to them
    let (mut storey_of, mut parent_of): (HashMap<usize, usize>, HashMap<usize, usize>) =
        (HashMap::new(), HashMap::new());
    for r in all(&rd, &["IFCRELCONTAINEDINSPATIALSTRUCTURE"]) {
        let e = rd.by_id(r).unwrap();
        if let V::Ref(s) = arg(e, 5) {
            for x in list(arg(e, 4)) {
                if let V::Ref(x) = x {
                    storey_of.insert(*x, *s);
                }
            }
        }
    }
    for r in all(&rd, &["IFCRELAGGREGATES"]) {
        let e = rd.by_id(r).unwrap();
        if let V::Ref(s) = arg(e, 4) {
            for x in list(arg(e, 5)) {
                if let V::Ref(x) = x {
                    parent_of.insert(*x, *s);
                }
            }
        }
    }
    let mut storeys: Vec<Storey> = vec![];
    for s in all(&rd, &["IFCBUILDINGSTOREY"]) {
        let pl = arg(rd.by_id(s).unwrap(), 5).clone();
        let m = rd.placement(&pl);
        let e = rd.by_id(s).unwrap();
        let el = if fin(&e.a, 9) { num(arg(e, 9)) } else { m[14] };
        let name = [2, 7]
            .iter()
            .map(|&k| arg(e, k))
            .find(|v| truthy(v))
            .map(text_of)
            .unwrap_or_else(|| "Level".into());
        storeys.push(Storey {
            id: s,
            name,
            z: el * unit,
            zw: m[14] * unit,
        });
    }
    storeys.sort_by(|a, b| a.z.partial_cmp(&b.z).unwrap_or(std::cmp::Ordering::Equal));
    if storeys.is_empty() {
        storeys.push(Storey {
            id: 0,
            name: "Level 1".into(),
            z: 0.0,
            zw: 0.0,
        });
    }
    let storey_for = |id: usize, zmin: f64| -> usize {
        let mut cur = Some(id);
        for _ in 0..8 {
            let Some(c) = cur else { break };
            if let Some(k) = storeys.iter().position(|s| s.id == c) {
                return k;
            }
            cur = storey_of.get(&c).or_else(|| parent_of.get(&c)).copied();
        }
        let mut best = 0;
        for (k, s) in storeys.iter().enumerate() {
            if s.zw <= zmin + 0.3 {
                best = k;
            }
        }
        best
    };
    let zmin_of = |pts: &[P3]| pts.iter().fold(f64::INFINITY, |m, p| m.min(p[2])) * unit;
    let label = |rd: &Rd, id: usize| {
        let e = rd.by_id(id).unwrap();
        if truthy(arg(e, 2)) {
            text_of(arg(e, 2))
        } else {
            format!("#{id}")
        }
    };

    // rooms
    let mut spaces = vec![];
    for s in all(&rd, &["IFCSPACE"]) {
        let (g, foot, _) = rd.geom(s)?;
        let Some(foot) = foot.filter(|f| f.len() >= 3) else {
            warnings.push(format!(
                "Room {} has no plan outline that SketchEvacuation can read; left out.",
                label(&rd, s)
            ));
            continue;
        };
        let e = rd.by_id(s).unwrap();
        let (numb, long) = (
            if truthy(arg(e, 2)) {
                text_of(arg(e, 2))
            } else {
                String::new()
            },
            if truthy(arg(e, 7)) {
                text_of(arg(e, 7))
            } else {
                String::new()
            },
        );
        let name = if !long.is_empty() && !numb.is_empty() && long != numb {
            format!("{numb} {long}")
        } else if !long.is_empty() {
            long
        } else if !numb.is_empty() {
            numb
        } else {
            "Room".into()
        };
        spaces.push(Space {
            name: name.trim().to_string(),
            storey: storey_for(s, zmin_of(&g.pts)),
            pts: foot.iter().map(|p| [p[0] * unit, p[1] * unit]).collect(),
        });
    }
    // doors: the span of the door's own geometry along its wall, else its OverallWidth about its origin
    let mut doors = vec![];
    for d in all(&rd, &["IFCDOOR", "IFCDOORSTANDARDCASE"]) {
        let (g, _, m) = rd.geom(d)?;
        let (ox, oy, o) = (
            [m[0], m[1], m[2]],
            [m[4], m[5], m[6]],
            [m[12], m[13], m[14]],
        );
        let e = rd.by_id(d).unwrap();
        let width = if fin(&e.a, 9) && num(arg(e, 9)) > 0.0 {
            Some(num(arg(e, 9)))
        } else {
            None
        };
        let (a, b);
        let mut thick = 0.3 / unit;
        if !g.pts.is_empty() {
            let (x0, x1, y0, y1) = span(&g.pts, o, ox, oy);
            let (mut ax, mut ay, mut s0, mut s1, mut c) = (ox, oy, x0, x1, (y0 + y1) / 2.0);
            if y1 - y0 > x1 - x0 {
                ax = oy;
                ay = ox;
                s0 = y0;
                s1 = y1;
                c = (x0 + x1) / 2.0;
            }
            thick = (x1 - x0).min(y1 - y0).max(0.1 / unit);
            if let Some(w) = width {
                if w < s1 - s0 {
                    let mid = (s0 + s1) / 2.0;
                    s0 = mid - w / 2.0;
                    s1 = mid + w / 2.0;
                }
            }
            let at = |s: f64| [o[0] + ax[0] * s + ay[0] * c, o[1] + ax[1] * s + ay[1] * c];
            a = at(s0);
            b = at(s1);
        } else if let Some(w) = width {
            a = [o[0] - ox[0] * w / 2.0, o[1] - ox[1] * w / 2.0];
            b = [o[0] + ox[0] * w / 2.0, o[1] + ox[1] * w / 2.0];
        } else {
            continue;
        }
        let name = if truthy(arg(e, 2)) {
            text_of(arg(e, 2))
        } else {
            "Door".into()
        };
        doors.push(Door {
            name,
            storey: storey_for(d, o[2] * unit),
            a: [a[0] * unit, a[1] * unit],
            b: [b[0] * unit, b[1] * unit],
            thick: thick * unit,
            width: (b[0] - a[0]).hypot(b[1] - a[1]) * unit,
        });
    }
    // stairs: each IfcStair (or loose flight) becomes one stair between the storeys at its bottom and top
    let mut stairs = vec![];
    let mut flights_of: Vec<(usize, Vec<usize>)> = vec![];
    for f in all(&rd, &["IFCSTAIRFLIGHT"]) {
        let mut p = parent_of.get(&f).copied();
        // parents already passed: in a damaged file two of them can refer to each other
        let mut seen = vec![f];
        while let Some(q) = p {
            if seen.contains(&q) {
                break;
            }
            seen.push(q);
            match rd.by_id(q) {
                Some(e) if e.typ != "IFCSTAIR" && parent_of.contains_key(&q) => {
                    p = parent_of.get(&q).copied()
                }
                _ => break,
            }
        }
        let key = match p {
            Some(q) if rd.by_id(q).is_some_and(|e| e.typ == "IFCSTAIR") => q,
            _ => f,
        };
        match flights_of.iter_mut().find(|x| x.0 == key) {
            Some(x) => x.1.push(f),
            None => flights_of.push((key, vec![f])),
        }
    }
    for s in all(&rd, &["IFCSTAIR"]) {
        if !flights_of.iter().any(|x| x.0 == s) {
            flights_of.push((s, vec![s]));
        }
    }
    struct Run {
        a: [f64; 2],
        b: [f64; 2],
        run: f64,
        width: f64,
        rise: f64,
    }
    for (key, fl) in flights_of {
        let mut runs: Vec<Run> = vec![];
        let (mut zlo, mut zhi, mut n_r) = (f64::INFINITY, f64::NEG_INFINITY, 0.0);
        let (mut riser, mut tread): (Option<f64>, Option<f64>) = (None, None);
        for f in fl {
            let (g, _, m) = rd.geom(f)?;
            if g.pts.is_empty() {
                continue;
            }
            let (ox, oy, o) = (
                [m[0], m[1], m[2]],
                [m[4], m[5], m[6]],
                [m[12], m[13], m[14]],
            );
            let (x0, x1, y0, y1) = span(&g.pts, o, ox, oy);
            let (fz0, fz1) = g
                .pts
                .iter()
                .fold((f64::INFINITY, f64::NEG_INFINITY), |m, p| {
                    (m.0.min(p[2]), m.1.max(p[2]))
                });
            let (mut ax, mut ay, mut s0, mut s1, mut c0, mut c1) = (ox, oy, x0, x1, y0, y1);
            if y1 - y0 > x1 - x0 {
                ax = oy;
                ay = ox;
                s0 = y0;
                s1 = y1;
                c0 = x0;
                c1 = x1;
            }
            let c = (c0 + c1) / 2.0;
            let at = |s: f64| [o[0] + ax[0] * s + ay[0] * c, o[1] + ax[1] * s + ay[1] * c];
            // which end is low: mean height of the points near each end
            let (mut lo0, mut n0, mut lo1, mut n1) = (0.0, 0.0, 0.0, 0.0);
            for p in &g.pts {
                let s = dot([p[0] - o[0], p[1] - o[1], p[2] - o[2]], ax);
                if s < s0 + (s1 - s0) * 0.15 {
                    lo0 += p[2];
                    n0 += 1.0;
                } else if s > s1 - (s1 - s0) * 0.15 {
                    lo1 += p[2];
                    n1 += 1.0;
                }
            }
            let up =
                (if n0 > 0.0 { lo0 / n0 } else { 0.0 }) <= (if n1 > 0.0 { lo1 / n1 } else { 0.0 });
            runs.push(Run {
                a: if up { at(s0) } else { at(s1) },
                b: if up { at(s1) } else { at(s0) },
                run: (s1 - s0) * unit,
                width: (c1 - c0) * unit,
                rise: (fz1 - fz0) * unit,
            });
            zlo = zlo.min(fz0);
            zhi = zhi.max(fz1);
            let e = rd.by_id(f).unwrap();
            if e.typ == "IFCSTAIRFLIGHT" {
                // riser and going from the flight's own size and step counts first, else the attributes
                let n_ri = if fin(&e.a, 8) { num(arg(e, 8)) } else { 0.0 };
                let n_tr = if fin(&e.a, 9) { num(arg(e, 9)) } else { 0.0 };
                n_r += n_ri;
                let (fr, flen) = ((fz1 - fz0) * unit, (s1 - s0) * unit);
                let (a10, a11) = (num(arg(e, 10)) * unit, num(arg(e, 11)) * unit);
                if n_ri > 1.0 && fr / n_ri > 0.08 && fr / n_ri < 0.3 {
                    riser = Some(fr / n_ri);
                } else if fin(&e.a, 10) && a10 > 0.08 && a10 < 0.3 {
                    riser = Some(a10);
                }
                if n_tr > 1.0 && flen / n_tr > 0.15 && flen / n_tr < 0.6 {
                    tread = Some(flen / n_tr);
                } else if fin(&e.a, 11) && a11 > 0.15 && a11 < 0.6 {
                    tread = Some(a11);
                }
            }
        }
        if runs.is_empty() {
            continue;
        }
        let (zlo, zhi) = (zlo * unit, zhi * unit);
        let near = |z: f64| {
            let mut b = 0;
            for (k, s) in storeys.iter().enumerate() {
                if (s.z - z).abs() < (storeys[b].z - z).abs() {
                    b = k;
                }
            }
            b
        };
        let (sa, sb) = (near(zlo), near(zhi));
        if sa == sb {
            warnings.push(format!(
                "Stair {} does not reach another storey; left out.",
                label(&rd, key)
            ));
            continue;
        }
        let mut l = 0;
        for (k, r) in runs.iter().enumerate() {
            if r.run > runs[l].run {
                l = k;
            }
        }
        let rise = storeys[sb].z - storeys[sa].z;
        if riser.is_none() && n_r > 0.0 && rise / n_r > 0.08 && rise / n_r < 0.3 {
            riser = Some(rise / n_r);
        }
        let total: f64 = runs.iter().map(|r| r.run.hypot(r.rise)).sum();
        let modelled = runs[l].run.hypot(rise);
        let e = rd.by_id(key).unwrap();
        stairs.push(Stair {
            name: if truthy(arg(e, 2)) {
                text_of(arg(e, 2))
            } else {
                "Stair".into()
            },
            a: [runs[l].a[0] * unit, runs[l].a[1] * unit],
            b: [runs[l].b[0] * unit, runs[l].b[1] * unit],
            from: sa,
            to: sb,
            width: runs[l].width,
            riser,
            tread,
            flights: runs.len(),
            speed_mod: if total > modelled * 1.05 {
                modelled / total
            } else {
                1.0
            },
        });
    }
    // walls, for a background picture
    let mut walls = vec![];
    for w in all(
        &rd,
        &[
            "IFCWALL",
            "IFCWALLSTANDARDCASE",
            "IFCCURTAINWALL",
            "IFCCOLUMN",
        ],
    ) {
        let (g, foot, m) = rd.geom(w)?;
        let mut out: Option<Vec<[f64; 2]>> = foot.map(|f| f.iter().map(|p| [p[0], p[1]]).collect());
        if out.is_none() && !g.pts.is_empty() {
            let (ox, oy, o) = (
                [m[0], m[1], m[2]],
                [m[4], m[5], m[6]],
                [m[12], m[13], m[14]],
            );
            let (x0, x1, y0, y1) = span(&g.pts, o, ox, oy);
            out = Some(
                [[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
                    .iter()
                    .map(|q| {
                        [
                            o[0] + ox[0] * q[0] + oy[0] * q[1],
                            o[1] + ox[1] * q[0] + oy[1] * q[1],
                        ]
                    })
                    .collect(),
            );
        }
        let Some(out) = out else { continue };
        walls.push(Wall {
            storey: storey_for(w, zmin_of(&g.pts)),
            pts: out.iter().map(|p| [p[0] * unit, p[1] * unit]).collect(),
            column: rd.by_id(w).unwrap().typ == "IFCCOLUMN",
        });
    }
    // a damaged coordinate makes a room of kilometres, and people by the million
    let two = |a: [f64; 2], b: [f64; 2]| vec![a, b];
    let parts = (spaces.iter())
        .map(|s| ("room", s.name.as_str(), s.pts.clone()))
        .chain(doors.iter().map(|d| ("door", &*d.name, two(d.a, d.b))))
        .chain(stairs.iter().map(|s| ("stair", &*s.name, two(s.a, s.b))))
        .chain((walls.iter()).map(|w| ("a wall or column", "", w.pts.clone())));
    let mut all_pts: Vec<[f64; 2]> = vec![];
    for (what, name, pts) in parts {
        let l = extent(&pts);
        if l > MAX_PART_M {
            return Err(format!(
                "{DAMAGED}: {} is {:.0} km across, so a coordinate or the length unit is wrong. {NOTHING}",
                format!("{what} {name}").trim(),
                l / 1000.0
            ));
        }
        all_pts.extend(pts);
    }
    let l = extent(&all_pts);
    if l > MAX_EARTH_M {
        return Err(format!(
            "{DAMAGED}: its parts are {:.0} km apart, so a coordinate or the length unit is wrong. {NOTHING}",
            l / 1000.0
        ));
    }
    if l > MAX_PART_M {
        warnings.insert(
            0,
            format!(
                "The parts of this model are spread over {:.0} km. Something is drawn far from the building, or a coordinate is damaged: check the plan.",
                l / 1000.0
            ),
        );
    }
    fn has_lift(v: &V) -> bool {
        match v {
            V::Str(s) | V::En(s) => s.to_uppercase().contains("ELEVATOR"),
            V::List(l) => l.iter().any(has_lift),
            _ => false,
        }
    }
    let lifts = all(&rd, &["IFCTRANSPORTELEMENT"])
        .iter()
        .filter(|&&t| rd.by_id(t).unwrap().a.iter().any(has_lift))
        .count();
    let schema = text.find("FILE_SCHEMA").and_then(|k| {
        let rest = &text[k..];
        let a = rest.find('\'')?;
        let b = rest[a + 1..].find('\'')?;
        Some(rest[a + 1..a + 1 + b].to_string())
    });
    Ok(IfcData {
        storeys,
        spaces,
        doors,
        stairs,
        walls,
        lifts,
        unit,
        unit_name,
        schema: schema.unwrap_or_else(|| "IFC".into()),
        warnings,
        entities: rd.ents.len(),
    })
}

// ---------------------------------------------------------------- IFC -> a building model

/// Room names and the use they suggest: (words to find in the name, uses to look for in the table, in order).
/// A use written `^text` must start the entry, `^text$` must be the whole entry, anything else may sit anywhere.
/// Same list and order as the web app's USE_GUESS.
const USE_GUESS: &[(&[&str], &[&str])] = &[
    (
        &[
            "corridor",
            "lobby",
            "hall",
            "passage",
            "circulation",
            "stair",
            "lift",
            "elevator",
            "landing",
            "vestibule",
            "airlock",
            "foyer",
            "ramp",
            "riser",
            "shaft",
            "void",
        ],
        &["^Circulation only"],
    ),
    (
        &[
            "toilet", "wc", "amenit", "bathroom", "shower", "change", "locker", "cleaner",
            "janitor",
        ],
        &["Circulation only"],
    ),
    (&["board"], &["^Board room", "Business: concentrated"]),
    (
        &["meeting", "conference", "interview"],
        &["^Board room", "Business: concentrated"],
    ),
    (
        &[
            "office",
            "workspace",
            "work space",
            "admin",
            "reception",
            "open plan",
        ],
        &["^Office$", "^Business area$"],
    ),
    (
        &[
            "class", "lecture", "teaching", "seminar", "training", "tutorial",
        ],
        &["general classroom", "Educational: classroom"],
    ),
    (
        &["retail", "shop", "store front", "showroom", "sales"],
        &["Shop: sales floor at street", "^Mercantile$"],
    ),
    (
        &[
            "cafe",
            "café",
            "dining",
            "canteen",
            "restaurant",
            "bistro",
            "food court",
            "bar",
        ],
        &["^Cafe, church|^Restaurant", "Assembly: tables and chairs"],
    ),
    (
        &["kitchen", "lab", "laundry", "servery"],
        &["^Kitchen", "Kitchen, commercial"],
    ),
    (
        &["store", "storage", "archive", "stock"],
        &["^Storage space", "Accessory storage"],
    ),
    (
        &[
            "plant",
            "mech",
            "electrical",
            "comms",
            "server",
            "switch",
            "tele",
            "pump",
            "tank",
            "services",
        ],
        &["^Plant room: ventilation", "Accessory storage, mechanical"],
    ),
    (
        &["ward", "patient", "bed", "treatment", "consult", "exam"],
        &["^Patient care", "Institutional: inpatient"],
    ),
    (
        &["gym", "fitness", "exercise"],
        &["^Gymnasium", "Exercise room"],
    ),
    (
        &["library", "reading"],
        &["^Library: reading", "Library: reading"],
    ),
    (
        &[
            "auditorium",
            "theatre",
            "theater",
            "cinema",
            "chapel",
            "church",
            "function",
            "hall",
        ],
        &["^Theatre and public hall", "Assembly: chairs only"],
    ),
    (
        &["carpark", "car park", "parking", "garage"],
        &["^Carpark", "Parking garage"],
    ),
    (
        &[
            "bedroom",
            "apartment",
            "unit",
            "dwelling",
            "hotel",
            "room #",
        ],
        &["^Boarding house", "^Residential"],
    ),
];
fn want(pat: &str, s: &str) -> bool {
    pat.split('|')
        .any(|p| match (p.strip_prefix('^'), p.strip_suffix('$')) {
            (Some(q), Some(_)) => s == &q[..q.len() - 1],
            (Some(q), None) => s.starts_with(q),
            _ => s.contains(p),
        })
}
/// The use and area per person a room name suggests, from the table for the design code.
pub fn guess_use(name: &str, code: &str) -> (&'static str, f64) {
    let items = crate::usage::items(code);
    let n = name.to_lowercase();
    let has = |w: &str| match w.strip_suffix('#') {
        // "room " followed by a digit
        Some(pre) => n.match_indices(pre).any(|(k, _)| {
            n[k + pre.len()..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_digit())
        }),
        None => n.contains(w),
    };
    for (words, wants) in USE_GUESS {
        if words.iter().any(|w| has(w)) {
            for w in *wants {
                if let Some(it) = items.iter().find(|i| want(w, i.0)) {
                    return *it;
                }
            }
        }
    }
    default_use(code)
}
/// Office (or the code's equivalent), as for a newly drawn room in the web app.
pub fn default_use(code: &str) -> (&'static str, f64) {
    let items = crate::usage::items(code);
    *items
        .iter()
        .find(|i| i.0 == "Office" || i.0 == "Business area")
        .unwrap_or(&items[0])
}

/// What an IFC file becomes in a project.
#[derive(Clone, Debug, Default)]
pub struct Built {
    pub floors: Vec<crate::model::Floor>,
    pub rooms: Vec<crate::model::Room>,
    pub doors: Vec<crate::model::Opening>,
    pub exits: Vec<crate::model::Opening>,
    pub links: Vec<crate::model::Link>,
    /// degrees the plan was turned by so the walls run square to the screen
    pub rot_deg: f64,
    pub skipped_doors: usize,
    /// guessed uses and how many rooms got each, in the order first met
    pub uses: Vec<(String, usize)>,
}
/// JavaScript's +x.toFixed(n).
fn fix(x: f64, n: usize) -> f64 {
    let v: f64 = format!("{x:.n$}").parse().unwrap_or(x);
    if v == 0.0 {
        0.0
    } else {
        v
    }
}
fn cut(s: &str, n: usize) -> String {
    // the web app cuts at UTF-16 units; names are short, so characters serve
    s.chars().take(n).collect()
}
/// Turn what was read into floors, rooms, doors, final exits and stairs, the way the web app's import does:
/// the plan is turned so the most common wall direction is horizontal and flipped so north stays up; a door with
/// a room on both sides is a door, on one side a final exit, on neither it is left out.
pub fn build(
    r: &IfcData,
    file_name: &str,
    code: &str,
    profile: &str,
    riser: f64,
    tread: f64,
) -> Built {
    use serde_json::{json, Map, Value};
    use std::f64::consts::PI;
    let mut votes: Vec<(i64, f64)> = vec![];
    let mut vote = |poly: &[[f64; 2]]| {
        for k in 0..poly.len() {
            let (a, b) = (poly[k], poly[(k + 1) % poly.len()]);
            let l = (b[0] - a[0]).hypot(b[1] - a[1]);
            if l < 0.5 {
                continue;
            }
            let t = (b[1] - a[1]).atan2(b[0] - a[0]);
            let t = ((t % (PI / 2.0)) + PI / 2.0) % (PI / 2.0);
            let key = ((t * 180.0 / PI + 0.5).floor() as i64) % 90;
            match votes.iter_mut().find(|v| v.0 == key) {
                Some(v) => v.1 += l,
                None => votes.push((key, l)),
            }
        }
    };
    r.spaces.iter().for_each(|s| vote(&s.pts));
    r.walls.iter().for_each(|w| vote(&w.pts));
    let (mut rot_deg, mut best) = (0.0, 0.0);
    for (k, v) in &votes {
        if *v > best {
            best = *v;
            rot_deg = *k as f64;
        }
    }
    if rot_deg > 45.0 {
        rot_deg -= 90.0;
    }
    let (ca, sa) = ((-rot_deg * PI / 180.0).cos(), (-rot_deg * PI / 180.0).sin());
    let rot = |p: [f64; 2]| [p[0] * ca - p[1] * sa, p[0] * sa + p[1] * ca];
    let (mut x0, mut y1) = (f64::INFINITY, f64::NEG_INFINITY);
    for p in r
        .spaces
        .iter()
        .flat_map(|s| s.pts.iter())
        .chain(r.walls.iter().flat_map(|w| w.pts.iter()))
    {
        let q = rot(*p);
        x0 = x0.min(q[0]);
        y1 = y1.max(q[1]);
    }
    // plan y runs down the screen: flip so north stays up
    let t = |p: [f64; 2]| {
        let q = rot(p);
        [fix(q[0] - x0 + 1.0, 3), fix(y1 - q[1] + 1.0, 3)]
    };
    let mut n_id = 0;
    let mut uid = |pre: &str| {
        n_id += 1;
        format!("{pre}{n_id}")
    };
    let base = r.storeys[0].z;
    let mut floors: Vec<crate::model::Floor> = r
        .storeys
        .iter()
        .enumerate()
        .map(|(i, st)| {
            let h = match r.storeys.get(i + 1) {
                Some(next) => (next.z - st.z - 0.3).max(2.1).min(3.0),
                None => 3.0,
            };
            crate::model::Floor {
                id: uid("ifcF"),
                name: st.name.clone(),
                z: fix(st.z - base, 3),
                h: fix(h, 2),
                extra: Map::new(),
            }
        })
        .collect();
    let f_of = |k: usize| floors.get(k).unwrap_or(&floors[0]).id.clone();
    let mut out = Built {
        rot_deg,
        ..Default::default()
    };
    for sp in &r.spaces {
        let mut pts: Vec<[f64; 2]> = sp.pts.iter().map(|p| t(*p)).collect();
        if pts.len() > 3 {
            let (a, z) = (pts[0], pts[pts.len() - 1]);
            if (a[0] - z[0]).hypot(a[1] - z[1]) < 1e-3 {
                pts.pop();
            }
        }
        if crate::dxf::area(&pts).abs() < 0.5 {
            continue;
        }
        let (usage, factor) = guess_use(&sp.name, code);
        match out.uses.iter_mut().find(|u| u.0 == usage) {
            Some(u) => u.1 += 1,
            None => out.uses.push((usage.to_string(), 1)),
        }
        pts.reverse();
        let mut extra = Map::new();
        extra.insert("speedMod".into(), json!(1));
        extra.insert("capacity".into(), json!(0));
        extra.insert("profile".into(), json!(profile));
        extra.insert("mix".into(), Value::Null);
        out.rooms.push(crate::model::Room {
            id: uid("ifcR"),
            floor: f_of(sp.storey),
            name: cut(&sp.name, 60),
            pts,
            usage: usage.into(),
            factor,
            over_ride: None,
            seating: None,
            extra,
        });
    }
    for d in &r.doors {
        let (a, b, fid) = (t(d.a), t(d.b), f_of(d.storey));
        let l = (b[0] - a[0]).hypot(b[1] - a[1]);
        if l < 0.3 {
            continue;
        }
        let (nx, ny, m) = (
            -(b[1] - a[1]) / l,
            (b[0] - a[0]) / l,
            [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0],
        );
        let in_room = |p: [f64; 2]| {
            out.rooms
                .iter()
                .any(|rm| rm.floor == fid && crate::geom::point_in_poly(p[0], p[1], &rm.pts))
        };
        let (mut s1, mut s2) = (false, false);
        for off in [
            d.thick / 2.0 + 0.25,
            d.thick / 2.0 + 0.5,
            d.thick / 2.0 + 0.8,
        ] {
            s1 = s1 || in_room([m[0] + nx * off, m[1] + ny * off]);
            s2 = s2 || in_room([m[0] - nx * off, m[1] - ny * off]);
        }
        let mut extra = Map::new();
        extra.insert("flow".into(), json!(0));
        if s1 && s2 {
            extra.insert("oneway".into(), json!(0));
            extra.insert("wait".into(), json!(0));
            out.doors.push(crate::model::Opening {
                id: uid("ifcD"),
                floor: fid,
                name: String::new(),
                a,
                b,
                extra,
            });
        } else if s1 || s2 {
            let name = if !d.name.is_empty() && !d.name.eq_ignore_ascii_case("door") {
                cut(&d.name, 40)
            } else {
                format!("Exit {}", out.exits.len() + 1)
            };
            out.exits.push(crate::model::Opening {
                id: uid("ifcE"),
                floor: fid,
                name,
                a,
                b,
                extra,
            });
        } else {
            out.skipped_doors += 1;
        }
    }
    for s in &r.stairs {
        let mut extra = Map::new();
        extra.insert("speedConst".into(), json!(0));
        extra.insert("capacity".into(), json!(0));
        extra.insert("fromIfc".into(), json!({ "flights": s.flights, "riserFound": s.riser.is_some(), "treadFound": s.tread.is_some() }));
        out.links.push(crate::model::Link {
            id: uid("ifcS"),
            kind: "stair".into(),
            name: format!(
                "{} {} to {}",
                s.name, r.storeys[s.from].name, r.storeys[s.to].name
            ),
            floor_a: f_of(s.from),
            floor_b: f_of(s.to),
            a: t(s.a),
            b: t(s.b),
            width: fix(s.width.max(0.6), 2),
            riser: fix(s.riser.unwrap_or(riser), 3),
            tread: fix(s.tread.unwrap_or(tread), 3),
            oneway: 0,
            speed_mod: fix(s.speed_mod, 3),
            extra,
        });
    }
    // walls behind each floor, drawn like an imported DXF
    for (k, f) in floors.iter_mut().enumerate() {
        let paths: Vec<Value> = r
            .walls
            .iter()
            .filter(|w| w.storey == k)
            .map(|w| json!({ "layer": if w.column { "Columns" } else { "Walls" }, "closed": true, "pts": w.pts.iter().map(|p| t(*p)).collect::<Vec<_>>() }))
            .collect();
        if paths.is_empty() {
            continue;
        }
        f.extra.insert(
            "drawings".into(),
            json!([{ "id": uid("ifcW"), "kind": "dxf", "name": format!("{file_name} · walls"), "page": 1, "x": 0, "y": 0, "scale": 1, "opacity": 1, "tone": 0,
                "hidden": false, "w": 1, "h": 1, "ptsPerPx": 0, "pages": 1, "paths": paths, "k": 1, "unit": 1, "unitName": "from IFC", "off": [] }]),
        );
    }
    out.floors = floors;
    out
}
