//! Batch edits without KiCad: a spreadsheet of changes applied to one board or many, written back so that
//! KiCad sees only the lines that changed.
//!
//! The edit list is CSV with a header row `action,target,field,value`:
//!
//! | action | target | field | value |
//! |---|---|---|---|
//! | `set` | parts (below) | a field, such as `LCSC` or `Value` | the new value |
//! | `remove` | parts | a field | (empty) |
//! | `rename-net` | the net's name | (empty) | the new name |
//! | `net-class` | nets: a name, or a pattern such as `/USB_*` | (empty) | the class |
//!
//! Parts are chosen by reference (`R12`), a reference pattern (`R*`, `C1?`), or field conditions joined by
//! `&`: `Value=100nF & Footprint=*0402*`. `Footprint` is the footprint's library name. `*` matches any text and
//! `?` one character. A row that matches nothing is an error, so a typo cannot pass silently.

use kicad_pcb::Board;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq)]
pub struct Edit {
    /// The row in the CSV file (the header is row 1), for messages.
    pub row: usize,
    pub action: String,
    pub target: String,
    pub field: String,
    pub value: String,
}

#[derive(Debug, Default, Serialize)]
pub struct Applied {
    pub file: String,
    /// Field values changed: (reference, field, old value, new value).
    pub fields: Vec<(String, String, Option<String>, Option<String>)>,
    pub nets_renamed: Vec<(String, String)>,
    pub net_classes: Vec<(String, String)>,
}

impl Applied {
    pub fn changes(&self) -> usize {
        self.fields.len() + self.nets_renamed.len() + self.net_classes.len()
    }
}

/// Reads the edit list. Quoted fields (`"a, b"`, `""` for a quote) work as in any spreadsheet's CSV export.
pub fn parse_csv(text: &str) -> Result<Vec<Edit>, String> {
    let rows = csv_rows(text)?;
    let mut it = rows.into_iter().enumerate();
    let Some((_, header)) = it.next() else {
        return Err("the edit list is empty".into());
    };
    let header: Vec<String> = header.iter().map(|h| h.trim().to_lowercase()).collect();
    let col = |name: &str| {
        header.iter().position(|h| h == name).ok_or_else(|| {
            format!("the header has no {name:?} column (want action,target,field,value)")
        })
    };
    let (a, t, f, v) = (col("action")?, col("target")?, col("field")?, col("value")?);
    let mut out = Vec::new();
    for (i, r) in it {
        if r.iter().all(|c| c.trim().is_empty()) {
            continue;
        }
        let get = |j: usize| r.get(j).map(|s| s.trim().to_string()).unwrap_or_default();
        out.push(Edit {
            row: i + 1,
            action: get(a).to_lowercase(),
            target: get(t),
            field: get(f),
            value: match r.get(v) {
                Some(x) => x.clone(),
                // A `set` row cut short would otherwise set the field to nothing.
                None if get(a).eq_ignore_ascii_case("set") => {
                    return Err(format!("row {}: no value column", i + 1))
                }
                None => String::new(),
            },
        });
    }
    Ok(out)
}

fn csv_rows(text: &str) -> Result<Vec<Vec<String>>, String> {
    let mut rows = Vec::new();
    let (mut row, mut cell) = (Vec::new(), String::new());
    let (mut quoted, mut chars) = (
        false,
        text.trim_start_matches('\u{feff}').chars().peekable(),
    );
    while let Some(c) = chars.next() {
        match (quoted, c) {
            (true, '"') if chars.peek() == Some(&'"') => {
                chars.next();
                cell.push('"');
            }
            (true, '"') => quoted = false,
            (true, c) => cell.push(c),
            (false, '"') if cell.trim().is_empty() => {
                cell.clear();
                quoted = true;
            }
            (false, ',') => row.push(std::mem::take(&mut cell)),
            // CRLF, LF and old Mac CR line ends.
            (false, '\r') if chars.peek() == Some(&'\n') => {}
            (false, '\r' | '\n') => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
            }
            (false, c) => cell.push(c),
        }
    }
    if quoted {
        return Err(format!("row {}: a quote is never closed", rows.len() + 1));
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    Ok(rows)
}

/// `*` matches any text, `?` one character; everything else matches itself.
pub fn glob(pattern: &str, text: &str) -> bool {
    let (p, t): (Vec<char>, Vec<char>) = (pattern.chars().collect(), text.chars().collect());
    let (mut i, mut j, mut star, mut mark) = (0, 0, None, 0);
    while j < t.len() {
        if i < p.len() && (p[i] == '?' || p[i] == t[j]) {
            i += 1;
            j += 1;
        } else if i < p.len() && p[i] == '*' {
            star = Some(i);
            mark = j;
            i += 1;
        } else if let Some(s) = star {
            i = s + 1;
            mark += 1;
            j = mark;
        } else {
            return false;
        }
    }
    p[i..].iter().all(|c| *c == '*')
}

/// The references of the parts a target names, in board order.
fn select(b: &Board, target: &str) -> Result<Vec<String>, String> {
    let mut conds: Vec<(&str, &str)> = Vec::new();
    if target.contains('=') || target.contains('&') {
        for c in target.split('&') {
            let (k, v) = c.split_once('=').ok_or_else(|| {
                format!(
                    "{:?} is not a condition (want Field=value, joined by &)",
                    c.trim()
                )
            })?;
            conds.push((k.trim(), v.trim()));
        }
    }
    let mut count = std::collections::HashMap::new();
    for f in &b.footprints {
        *count.entry(f.reference.as_str()).or_insert(0) += 1;
    }
    let mut out = Vec::new();
    for f in &b.footprints {
        let unique = count[f.reference.as_str()] == 1;
        let ok = if conds.is_empty() {
            glob(target.trim(), &f.reference)
        } else {
            let mut all = true;
            for (k, v) in &conds {
                let have = match *k {
                    "Reference" => Some(f.reference.clone()),
                    "Footprint" => Some(f.lib_id.clone()),
                    "Value" => f.value.clone(),
                    // A field is found by reference, so parts that share one (logos are often all
                    // `G***`) cannot be told apart; they match only on Reference, Footprint and Value.
                    _ if !unique => None,
                    _ => b.property(&f.reference, k).map_err(|e| e.to_string())?,
                };
                if !have.is_some_and(|h| glob(v, &h)) {
                    all = false;
                    break;
                }
            }
            all
        };
        if ok && !unique {
            return Err(format!(
                "{} parts share the reference {:?}; give them their own references first",
                count[f.reference.as_str()],
                f.reference
            ));
        }
        if ok {
            out.push(f.reference.clone());
        }
    }
    Ok(out)
}

/// Applies the edits in order. Nothing is written; the caller writes the board (and its project) when every
/// row applied.
pub fn apply(b: &mut Board, edits: &[Edit]) -> Result<Applied, String> {
    let mut done = Applied {
        file: String::new(),
        ..Default::default()
    };
    for e in edits {
        let at = |m: String| format!("row {}: {m}", e.row);
        match e.action.as_str() {
            "set" | "remove" => {
                if e.field.is_empty() {
                    return Err(at("no field".into()));
                }
                let refs = select(b, &e.target).map_err(at)?;
                if refs.is_empty() {
                    return Err(at(format!("no part matches {:?}", e.target)));
                }
                let mut batch = Vec::new();
                for r in &refs {
                    let old = b.property(r, &e.field).map_err(|x| at(x.to_string()))?;
                    if e.action == "remove" {
                        if old.is_some()
                            && b.remove_property(r, &e.field)
                                .map_err(|x| at(x.to_string()))?
                        {
                            done.fields.push((r.clone(), e.field.clone(), old, None));
                        }
                    } else if old.as_deref() != Some(e.value.as_str()) {
                        batch.push(r.clone());
                        done.fields
                            .push((r.clone(), e.field.clone(), old, Some(e.value.clone())));
                    }
                }
                if !batch.is_empty() {
                    if e.field == "Reference" && batch.len() > 1 {
                        return Err(at(format!(
                            "{} parts would all get the reference {:?}",
                            batch.len(),
                            e.value
                        )));
                    }
                    let list: Vec<(&str, &str, &str)> = batch
                        .iter()
                        .map(|r| (r.as_str(), e.field.as_str(), e.value.as_str()))
                        .collect();
                    b.set_properties(&list).map_err(|x| at(x.to_string()))?;
                }
            }
            "rename-net" => {
                let new = e.value.trim();
                // Already renamed (the list was run before): nothing to do, so a list can be run twice.
                if new == e.target || (!b.has_net(&e.target) && b.has_net(new)) {
                    continue;
                }
                b.rename_net(&e.target, new)
                    .map_err(|x| at(x.to_string()))?;
                done.nets_renamed.push((e.target.clone(), new.to_string()));
            }
            "net-class" => {
                let class = e.value.trim();
                let names: Vec<String> = b
                    .nets
                    .keys()
                    .filter(|n| !n.is_empty() && glob(&e.target, n))
                    .cloned()
                    .collect();
                if names.is_empty() {
                    return Err(at(format!("no net matches {:?}", e.target)));
                }
                for n in names {
                    if b.nets.get(&n).map(String::as_str) == Some(class) {
                        continue;
                    }
                    b.set_net_class(&n, class).map_err(|x| at(x.to_string()))?;
                    done.net_classes.push((n, class.to_string()));
                }
            }
            other => {
                return Err(at(format!(
                    "unknown action {other:?} (set, remove, rename-net, net-class)"
                )))
            }
        }
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs() {
        assert!(glob("R*", "R12"));
        assert!(glob("C1?", "C12") && !glob("C1?", "C123"));
        assert!(glob("*0402*", "Resistor_SMD:R_0402_1005Metric"));
        assert!(!glob("R*", "C1"));
        assert!(glob("*", ""));
    }

    #[test]
    fn a_target_part_without_equals_is_an_error() {
        let b = kicad_pcb::read_board_str("(kicad_pcb (version 20240108))", "t.kicad_pcb", None)
            .unwrap();
        assert!(select(&b, "R* & Value=1k")
            .unwrap_err()
            .contains("not a condition"));
        assert!(select(&b, "R*").unwrap().is_empty());
    }

    #[test]
    fn csv_quotes_and_blank_rows() {
        let e = parse_csv("action,target,field,value\r\nset,\"Value=1k, 1%\",LCSC,C11702\n\nrename-net,/A,,\"say \"\"hi\"\"\"\n")
            .unwrap();
        assert_eq!(e.len(), 2);
        assert_eq!(e[0].target, "Value=1k, 1%");
        assert_eq!((e[1].row, e[1].value.as_str()), (4, "say \"hi\""));
        assert!(parse_csv("action,target,field,value\nset,R1,LCSC,\"C1\n").is_err());
        assert!(parse_csv("action,target,field,value\nset,R1,LCSC\n").is_err());
        assert_eq!(
            parse_csv("action,target,field,value\rset,R1,A,1\rset,R2,A,2\r")
                .unwrap()
                .len(),
            2
        );
    }
}
