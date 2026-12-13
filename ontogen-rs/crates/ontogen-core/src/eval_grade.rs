use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use chrono::{SecondsFormat, Utc};
use rusqlite::OptionalExtension;
use serde_json::{Map, Value, json};
use uuid::Uuid;

use crate::db::file_sha256;
use crate::error::{OntogenError, Result};
use crate::standalone_db::open_standalone_rw;
use crate::workspace::read_file_limited;

fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e3779b97f4a7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    z ^ (z >> 31)
}

pub fn mcnemar_exact_two_sided(b: usize, c: usize) -> f64 {
    let n = b + c;
    if n == 0 {
        return 1.0;
    }
    let k_max = b.min(c);
    let mut cdf = 0.0f64;
    let mut binom = 1.0f64;
    for k in 0..=k_max {
        if k > 0 {
            binom = binom * ((n - k + 1) as f64) / (k as f64);
        }
        cdf += binom * 0.5f64.powi(n as i32);
    }
    (2.0 * cdf).min(1.0)
}

pub fn cmd_eval_validate_dataset(held_out_path: &Path, retention_path: &Path) -> Result<Value> {
    let ho_raw = read_file_limited(held_out_path, 4 * 1024 * 1024)?;
    let ret_raw = read_file_limited(retention_path, 4 * 1024 * 1024)?;
    let ho_json: Value = serde_json::from_str(&ho_raw)?;
    let ret_json: Value = serde_json::from_str(&ret_raw)?;

    let ho_cases = ho_json
        .get("cases")
        .and_then(|x| x.as_array())
        .ok_or_else(|| OntogenError::new("held_out JSON missing 'cases' array."))?;
    let ret_cases = ret_json
        .get("cases")
        .and_then(|x| x.as_array())
        .ok_or_else(|| OntogenError::new("retention JSON missing 'cases' array."))?;

    if ho_cases.len() < 48 {
        return Err(OntogenError::new(format!(
            "v1.0 release gate requires >= 48 held-out cases, got {}.",
            ho_cases.len()
        )));
    }
    if ret_cases.len() < 30 {
        return Err(OntogenError::new(format!(
            "v1.0 release gate requires >= 30 retention cases, got {}.",
            ret_cases.len()
        )));
    }

    let mut seen_ids = BTreeSet::new();
    let mut ho_families = BTreeSet::new();
    let mut ret_families = BTreeSet::new();
    let mut ext_count = 0usize;

    for c in ho_cases {
        let id = c.get("id").and_then(|x| x.as_str()).unwrap_or("");
        let fam = c.get("incident_family_id").and_then(|x| x.as_str()).unwrap_or("");
        let origin = c.get("repo_origin").and_then(|x| x.as_str()).unwrap_or("");
        let exp = c.get("expected_verdict").and_then(|x| x.as_str()).unwrap_or("");
        if id.is_empty() || fam.is_empty() {
            return Err(OntogenError::new("Held-out case missing 'id' or 'incident_family_id'."));
        }
        if !seen_ids.insert(id.to_string()) {
            return Err(OntogenError::new(format!("Duplicate case ID: {id}")));
        }
        if !matches!(exp, "supported" | "insufficient_evidence" | "contradicted") {
            return Err(OntogenError::new(format!("Invalid expected_verdict '{exp}' on {id}.")));
        }
        if origin != "kiki-ai" {
            ext_count += 1;
        }
        ho_families.insert(fam.to_string());
    }

    for c in ret_cases {
        let id = c.get("id").and_then(|x| x.as_str()).unwrap_or("");
        let fam = c.get("incident_family_id").and_then(|x| x.as_str()).unwrap_or("");
        let exp = c.get("expected_verdict").and_then(|x| x.as_str()).unwrap_or("");
        if id.is_empty() || fam.is_empty() {
            return Err(OntogenError::new("Retention case missing 'id' or 'incident_family_id'."));
        }
        if !seen_ids.insert(id.to_string()) {
            return Err(OntogenError::new(format!("Duplicate case ID across splits: {id}")));
        }
        if !matches!(exp, "supported" | "insufficient_evidence" | "contradicted") {
            return Err(OntogenError::new(format!("Invalid expected_verdict '{exp}' on {id}.")));
        }
        if ho_families.contains(fam) {
            return Err(OntogenError::new(format!(
                "Incident family '{fam}' leaks across held-out and retention splits."
            )));
        }
        ret_families.insert(fam.to_string());
    }

    let ext_pct = (ext_count as f64) * 100.0 / (ho_cases.len() as f64);
    if ext_pct < 50.0 {
        return Err(OntogenError::new(format!(
            "Held-out external non-Kiki.ai share is {ext_pct:.1}%, below 50.0% minimum."
        )));
    }

    Ok(json!({
        "valid": true,
        "held_out_count": ho_cases.len(),
        "held_out_families": ho_families.len(),
        "held_out_external_count": ext_count,
        "held_out_external_pct": (ext_pct * 10.0).round() / 10.0,
        "held_out_sha256": file_sha256(held_out_path)?,
        "retention_count": ret_cases.len(),
        "retention_families": ret_families.len(),
        "retention_sha256": file_sha256(retention_path)?,
        "family_leakage": 0,
    }))
}

pub fn cmd_eval_prepare_blind(
    workspace: &Path,
    suite_path: &Path,
    arm_a_path: &Path,
    arm_b_path: &Path,
    seed: u64,
) -> Result<Value> {
    let suite_sha = file_sha256(suite_path)?;
    let suite: Value = serde_json::from_str(&read_file_limited(suite_path, 4 * 1024 * 1024)?)?;
    let arm_a: Value = serde_json::from_str(&read_file_limited(arm_a_path, 4 * 1024 * 1024)?)?;
    let arm_b: Value = serde_json::from_str(&read_file_limited(arm_b_path, 4 * 1024 * 1024)?)?;

    let cases = suite
        .get("cases")
        .and_then(|x| x.as_array())
        .ok_or_else(|| OntogenError::new("Suite JSON missing 'cases' array."))?;

    let mut rng = seed;
    let mut blind_map = Map::new();
    let mut blinded_cases = Vec::new();

    for c in cases {
        let cid = c
            .get("id")
            .and_then(|x| x.as_str())
            .ok_or_else(|| OntogenError::new("Case missing 'id'."))?;
        let res_a = arm_a
            .get(cid)
            .ok_or_else(|| OntogenError::new(format!("Arm A missing result for {cid}.")))?;
        let res_b = arm_b
            .get(cid)
            .ok_or_else(|| OntogenError::new(format!("Arm B missing result for {cid}.")))?;

        let flip = (splitmix64(&mut rng) & 1) == 1;
        let (left_val, right_val, left_arm, right_arm) = if flip {
            (res_b.clone(), res_a.clone(), "arm_b", "arm_a")
        } else {
            (res_a.clone(), res_b.clone(), "arm_a", "arm_b")
        };

        blind_map.insert(
            cid.to_string(),
            json!({
                "left": left_arm,
                "right": right_arm,
                "incident_family_id": c.get("incident_family_id").and_then(|x| x.as_str()).unwrap_or("default"),
                "expected_verdict": c.get("expected_verdict").and_then(|x| x.as_str()).unwrap_or(""),
            }),
        );

        blinded_cases.push(json!({
            "case_id": cid,
            "task": c.get("task").cloned().unwrap_or(Value::Null),
            "expected_verdict": c.get("expected_verdict").cloned().unwrap_or(Value::Null),
            "left": left_val,
            "right": right_val,
        }));
    }

    let session_id = format!("evalsess-{}", &Uuid::new_v4().simple().to_string()[..12]);
    let now = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, false);
    let packet = json!({
        "session_id": session_id,
        "total_cases": blinded_cases.len(),
        "blinded_cases": blinded_cases,
    });

    let db = open_standalone_rw(workspace)?;
    db.execute(
        "INSERT INTO eval_sessions (id, created_at, suite_sha256, arm_a_label, arm_b_label, seed, blind_map_json, packet_json)
         VALUES (?1, ?2, ?3, 'arm_a', 'arm_b', ?4, ?5, ?6)",
        rusqlite::params![
            session_id,
            now,
            suite_sha,
            seed as i64,
            serde_json::to_string(&Value::Object(blind_map))?,
            serde_json::to_string(&packet)?,
        ],
    )?;

    Ok(packet)
}

#[allow(clippy::too_many_arguments)]
pub fn cmd_eval_grade(
    workspace: &Path,
    session_id: &str,
    case_id: &str,
    left_pass: bool,
    right_pass: bool,
    left_false_sup: bool,
    right_false_sup: bool,
    notes: Option<&str>,
) -> Result<Value> {
    let db = open_standalone_rw(workspace)?;
    let blind_raw: Option<String> = db
        .query_row(
            "SELECT blind_map_json FROM eval_sessions WHERE id = ?1",
            [session_id],
            |r| r.get(0),
        )
        .optional()?;
    let Some(b_raw) = blind_raw else {
        return Err(OntogenError::new(format!("Unknown eval session {session_id}.")));
    };
    let blind_map: Value = serde_json::from_str(&b_raw)?;
    if blind_map.get(case_id).is_none() {
        return Err(OntogenError::new(format!(
            "Unknown case_id '{case_id}' in session {session_id}."
        )));
    }
    let now = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, false);
    db.execute(
        "INSERT OR REPLACE INTO eval_grades (
            session_id, case_id, graded_at, left_pass, right_pass,
            left_unsupported_supported, right_unsupported_supported, notes
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        rusqlite::params![
            session_id,
            case_id,
            now,
            if left_pass { 1 } else { 0 },
            if right_pass { 1 } else { 0 },
            if left_false_sup { 1 } else { 0 },
            if right_false_sup { 1 } else { 0 },
            notes,
        ],
    )?;
    Ok(json!({
        "session_id": session_id,
        "case_id": case_id,
        "graded_at": now,
        "left_pass": left_pass,
        "right_pass": right_pass,
    }))
}

pub fn cmd_eval_grade_file(workspace: &Path, session_id: &Path, grades_file: &Path) -> Result<Value> {
    let sid = session_id.to_string_lossy();
    let raw = read_file_limited(grades_file, 2 * 1024 * 1024)?;
    let arr: Vec<Value> = serde_json::from_str(&raw)?;
    let mut count = 0usize;
    for item in arr {
        let cid = item
            .get("case_id")
            .and_then(|x| x.as_str())
            .ok_or_else(|| OntogenError::new("Grade entry missing 'case_id'."))?;
        let lp = item.get("left_pass").and_then(|x| x.as_bool()).unwrap_or(false);
        let rp = item.get("right_pass").and_then(|x| x.as_bool()).unwrap_or(false);
        let lfs = item.get("left_false_supported").and_then(|x| x.as_bool()).unwrap_or(false);
        let rfs = item.get("right_false_supported").and_then(|x| x.as_bool()).unwrap_or(false);
        let notes = item.get("notes").and_then(|x| x.as_str());
        cmd_eval_grade(workspace, &sid, cid, lp, rp, lfs, rfs, notes)?;
        count += 1;
    }
    Ok(json!({ "session_id": sid.as_ref(), "graded_count": count }))
}

pub fn cmd_eval_unblind(workspace: &Path, session_id: &str) -> Result<Value> {
    let db = open_standalone_rw(workspace)?;
    let blind_raw: Option<String> = db
        .query_row(
            "SELECT blind_map_json FROM eval_sessions WHERE id = ?1",
            [session_id],
            |r| r.get(0),
        )
        .optional()?;
    let Some(b_raw) = blind_raw else {
        return Err(OntogenError::new(format!("Unknown eval session {session_id}.")));
    };
    let blind_map: Map<String, Value> = serde_json::from_str(&b_raw)?;

    let mut stmt = db.prepare(
        "SELECT case_id, left_pass, right_pass, left_unsupported_supported, right_unsupported_supported
         FROM eval_grades WHERE session_id = ?1",
    )?;
    let mut rows = stmt.query([session_id])?;

    let mut graded = 0usize;
    let mut arm_a_pass = 0usize;
    let mut arm_b_pass = 0usize;
    let mut b_improve = 0usize;
    let mut c_regress = 0usize;
    let mut arm_b_false_sup = 0usize;
    let mut by_family: BTreeMap<String, (usize, usize, usize)> = BTreeMap::new();

    while let Some(r) = rows.next()? {
        let cid: String = r.get(0)?;
        let lp: i64 = r.get(1)?;
        let rp: i64 = r.get(2)?;
        let lfs: i64 = r.get(3)?;
        let rfs: i64 = r.get(4)?;
        let Some(meta) = blind_map.get(&cid) else {
            continue;
        };
        let left_is_a = meta.get("left").and_then(|x| x.as_str()) == Some("arm_a");
        let (a_ok, b_ok, b_fs) = if left_is_a {
            (lp != 0, rp != 0, rfs != 0)
        } else {
            (rp != 0, lp != 0, lfs != 0)
        };
        graded += 1;
        if a_ok {
            arm_a_pass += 1;
        }
        if b_ok {
            arm_b_pass += 1;
        }
        if !a_ok && b_ok {
            b_improve += 1;
        }
        if a_ok && !b_ok {
            c_regress += 1;
        }
        if b_fs {
            arm_b_false_sup += 1;
        }
        let fam = meta
            .get("incident_family_id")
            .and_then(|x| x.as_str())
            .unwrap_or("default")
            .to_string();
        let entry = by_family.entry(fam).or_insert((0, 0, 0));
        entry.0 += 1;
        if a_ok {
            entry.1 += 1;
        }
        if b_ok {
            entry.2 += 1;
        }
    }

    let p_val = mcnemar_exact_two_sided(b_improve, c_regress);
    let fam_summary: Map<String, Value> = by_family
        .into_iter()
        .map(|(fam, (tot, a_p, b_p))| {
            (
                fam,
                json!({ "total": tot, "arm_a_pass": a_p, "arm_b_pass": b_p }),
            )
        })
        .collect();

    let smoke_pass = graded >= 3 && b_improve >= 1 && c_regress == 0;
    let pilot_pass = graded >= 24 && (b_improve as isize - c_regress as isize) >= 2 && c_regress == 0;
    let v1_release_pass =
        graded >= 48 && b_improve >= 6 && c_regress == 0 && p_val < 0.05 && arm_b_false_sup == 0;

    Ok(json!({
        "session_id": session_id,
        "total_cases": blind_map.len(),
        "graded_cases": graded,
        "arm_a_pass": arm_a_pass,
        "arm_b_pass": arm_b_pass,
        "b_improvements": b_improve,
        "c_regressions": c_regress,
        "arm_b_false_supported": arm_b_false_sup,
        "mcnemar_p_two_sided": p_val,
        "by_family": Value::Object(fam_summary),
        "gates": {
            "smoke_pass": smoke_pass,
            "pilot_pass": pilot_pass,
            "v1_release_pass": v1_release_pass,
        },
    }))
}
