//! What changed between two versions of a board, by part reference and net: parts moved, rotated, flipped,
//! added, removed or given another footprint; nets added, removed or renamed (same pads, new name); and the
//! track and via totals. A CI job can fail a pull request on any of these.

use crate::{mm, BoardDump};
use kicad_pcb::dump::Footprint;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Default, Serialize)]
pub struct Changes {
    pub parts_added: Vec<String>,
    pub parts_removed: Vec<String>,
    /// Reference, and how far it moved in mm.
    pub parts_moved: Vec<(String, f64)>,
    /// Reference, old and new rotation in degrees.
    pub parts_rotated: Vec<(String, f64, f64)>,
    pub parts_flipped: Vec<String>,
    /// Reference, old and new library footprint.
    pub footprints_changed: Vec<(String, String, String)>,
    pub values_changed: Vec<(String, String, String)>,
    pub nets_added: Vec<String>,
    pub nets_removed: Vec<String>,
    /// Old name, new name: the same set of pads under another name.
    pub nets_renamed: Vec<(String, String)>,
    /// Reference.pad, old net, new net.
    pub pads_reconnected: Vec<(String, String, String)>,
    pub tracks: (usize, usize),
    pub vias: (usize, usize),
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        self.parts_added.is_empty()
            && self.parts_removed.is_empty()
            && self.parts_moved.is_empty()
            && self.parts_rotated.is_empty()
            && self.parts_flipped.is_empty()
            && self.footprints_changed.is_empty()
            && self.values_changed.is_empty()
            && self.nets_added.is_empty()
            && self.nets_removed.is_empty()
            && self.nets_renamed.is_empty()
            && self.pads_reconnected.is_empty()
            && self.tracks.0 == self.tracks.1
            && self.vias.0 == self.vias.1
    }
}

fn by_ref(d: &BoardDump) -> BTreeMap<&str, &Footprint> {
    d.footprints
        .iter()
        .filter(|f| !f.reference.is_empty())
        .map(|f| (f.reference.as_str(), f))
        .collect()
}

/// Net name → the pads on it ("R1.2").
fn pads_by_net(d: &BoardDump) -> BTreeMap<String, BTreeSet<String>> {
    let mut m: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for f in &d.footprints {
        for p in &f.pads {
            if let Some(n) = &p.net {
                m.entry(n.clone())
                    .or_default()
                    .insert(format!("{}.{}", f.reference, p.number));
            }
        }
    }
    m
}

pub fn diff(old: &BoardDump, new: &BoardDump) -> Changes {
    let mut c = Changes {
        tracks: (
            old.tracks.len() + old.arcs.len(),
            new.tracks.len() + new.arcs.len(),
        ),
        vias: (old.vias.len(), new.vias.len()),
        ..Changes::default()
    };
    let (a, b) = (by_ref(old), by_ref(new));
    for (r, fa) in &a {
        let Some(fb) = b.get(r) else {
            c.parts_removed.push(r.to_string());
            continue;
        };
        let dist = ((fa.position[0] - fb.position[0]) as f64)
            .hypot((fa.position[1] - fb.position[1]) as f64);
        if dist > 0.0 {
            c.parts_moved
                .push((r.to_string(), (mm(dist as i64) * 1000.0).round() / 1000.0));
        }
        if fa.rotation != fb.rotation {
            c.parts_rotated.push((
                r.to_string(),
                fa.rotation as f64 / 10.0,
                fb.rotation as f64 / 10.0,
            ));
        }
        if fa.side != fb.side {
            c.parts_flipped.push(r.to_string());
        }
        if fa.lib_id != fb.lib_id {
            c.footprints_changed
                .push((r.to_string(), fa.lib_id.clone(), fb.lib_id.clone()));
        }
        let (va, vb) = (
            fa.value.clone().unwrap_or_default(),
            fb.value.clone().unwrap_or_default(),
        );
        if va != vb {
            c.values_changed.push((r.to_string(), va, vb));
        }
        let pads_b: BTreeMap<&str, &Option<String>> = fb
            .pads
            .iter()
            .map(|p| (p.number.as_str(), &p.net))
            .collect();
        for p in &fa.pads {
            if let Some(nb) = pads_b.get(p.number.as_str()) {
                if &p.net != *nb {
                    c.pads_reconnected.push((
                        format!("{r}.{}", p.number),
                        p.net.clone().unwrap_or_default(),
                        (*nb).clone().unwrap_or_default(),
                    ));
                }
            }
        }
    }
    c.parts_added = b
        .keys()
        .filter(|r| !a.contains_key(*r))
        .map(|r| r.to_string())
        .collect();
    let (na, nb) = (pads_by_net(old), pads_by_net(new));
    let names_a: BTreeSet<&String> = old.nets.iter().map(|n| &n.name).collect();
    let names_b: BTreeSet<&String> = new.nets.iter().map(|n| &n.name).collect();
    let gone: Vec<&String> = names_a.difference(&names_b).copied().collect();
    let mut fresh: BTreeSet<&String> = names_b.difference(&names_a).copied().collect();
    for g in gone {
        let pads = na.get(g);
        let renamed = fresh
            .iter()
            .find(|n| pads.is_some() && nb.get(**n) == pads)
            .copied();
        match renamed {
            Some(n) => {
                c.nets_renamed.push((g.clone(), n.clone()));
                fresh.remove(n);
            }
            None => c.nets_removed.push(g.clone()),
        }
    }
    c.nets_added = fresh.into_iter().cloned().collect();
    // A pad on a renamed net is not "reconnected".
    let ren: BTreeMap<&str, &str> = c
        .nets_renamed
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    c.pads_reconnected
        .retain(|(_, a, b)| ren.get(a.as_str()) != Some(&b.as_str()));
    c
}
