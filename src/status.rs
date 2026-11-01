//! Printer state as reported over MQTT.
//!
//! P1-series printers send small deltas between full `pushall` reports, so we
//! deep-merge every `print` message into one document and derive the view
//! model from that.

use serde::Serialize;
use serde_json::{Map, Value};

#[derive(Debug, Clone, Serialize, Default)]
pub struct Temp {
    pub label: String,
    pub current: f64,
    pub target: f64,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct PrinterStatus {
    pub id: usize,
    pub name: String,
    pub model: String,
    /// "connecting", "online" or "offline".
    pub connection: String,
    pub connection_error: Option<String>,
    /// gcode_state: IDLE, PREPARE, RUNNING, PAUSE, FINISH, FAILED.
    pub state: Option<String>,
    pub stage: Option<String>,
    pub percent: Option<f64>,
    pub remaining_min: Option<i64>,
    pub layer: Option<i64>,
    pub total_layers: Option<i64>,
    pub task: Option<String>,
    pub nozzles: Vec<Temp>,
    pub bed: Option<Temp>,
    pub chamber: Option<Temp>,
    pub light: Option<bool>,
    pub speed_level: Option<i64>,
    pub print_error: Option<i64>,
    pub hms_count: usize,
}

pub fn merge(dst: &mut Value, src: Value) {
    match (dst, src) {
        (Value::Object(d), Value::Object(s)) => {
            for (k, v) in s {
                match d.get_mut(&k) {
                    Some(existing) if existing.is_object() && v.is_object() => merge(existing, v),
                    _ => {
                        d.insert(k, v);
                    }
                }
            }
        }
        (d, s) => *d = s,
    }
}

fn num(v: &Map<String, Value>, key: &str) -> Option<f64> {
    match v.get(key)? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }
}

fn int(v: &Map<String, Value>, key: &str) -> Option<i64> {
    num(v, key).map(|n| n as i64)
}

/// H2-series printers pack temperatures as `target << 16 | current`.
fn packed(v: &Value) -> Option<(f64, f64)> {
    let n = v.as_i64()?;
    Some(((n & 0xFFFF) as f64, (n >> 16) as f64))
}

fn stage_name(stage: i64) -> Option<&'static str> {
    Some(match stage {
        1 => "Auto bed leveling",
        2 => "Heatbed preheating",
        3 => "Vibration compensation",
        4 => "Changing filament",
        5 => "M400 pause",
        6 => "Paused: filament runout",
        7 => "Heating hotend",
        8 => "Calibrating extrusion",
        9 => "Scanning bed surface",
        10 => "Inspecting first layer",
        11 => "Identifying build plate",
        12 | 18 => "Calibrating micro lidar",
        13 => "Homing toolhead",
        14 => "Cleaning nozzle tip",
        15 => "Checking extruder temperature",
        16 => "Paused by user",
        17 => "Paused: front cover removed",
        19 => "Calibrating extrusion flow",
        20 => "Paused: nozzle temperature fault",
        21 => "Paused: bed temperature fault",
        22 => "Unloading filament",
        23 => "Paused: skipped step",
        24 => "Loading filament",
        25 => "Calibrating motor noise",
        26 => "Paused: AMS lost",
        27 => "Paused: heatbreak fan slow",
        28 => "Paused: chamber temperature fault",
        29 => "Cooling chamber",
        30 => "Paused by G-code",
        31 => "Motor noise showoff",
        32 => "Paused: nozzle clumping",
        33 => "Paused: cutter error",
        34 => "Paused: first layer error",
        35 => "Paused: nozzle clog",
        _ => return None,
    })
}

pub fn has_chamber_sensor(model: &str) -> bool {
    let m = model.to_ascii_lowercase();
    !(m.starts_with("p1") || m.starts_with("a1"))
}

/// Fills `status` from the merged `print` document.
pub fn apply(status: &mut PrinterStatus, print: &Value) {
    let Some(p) = print.as_object() else { return };

    status.state = p.get("gcode_state").and_then(Value::as_str).map(str::to_owned);
    status.percent = num(p, "mc_percent");
    status.remaining_min = int(p, "mc_remaining_time");
    status.layer = int(p, "layer_num");
    status.total_layers = int(p, "total_layer_num");
    status.task = p
        .get("subtask_name")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(|s| s.trim_end_matches(".3mf").trim_end_matches(".gcode").to_owned());
    status.stage = int(p, "stg_cur").and_then(stage_name).map(str::to_owned);
    status.speed_level = int(p, "spd_lvl");
    status.print_error = int(p, "print_error").filter(|&e| e != 0);
    status.hms_count = p.get("hms").and_then(Value::as_array).map_or(0, Vec::len);

    let device = p.get("device").and_then(Value::as_object);

    // Nozzles: per-extruder info on multi-nozzle printers, else the legacy pair.
    status.nozzles.clear();
    if let Some(info) = device
        .and_then(|d| d.get("extruder"))
        .and_then(|e| e.get("info"))
        .and_then(Value::as_array)
        .filter(|i| !i.is_empty())
    {
        let many = info.len() > 1;
        for (i, ex) in info.iter().enumerate() {
            let Some((current, target)) = ex.get("temp").and_then(packed) else { continue };
            let id = ex.get("id").and_then(Value::as_i64).unwrap_or(i as i64);
            let label = match (many, id) {
                (false, _) => "Nozzle".into(),
                // The H2D's extruder 0 is the right nozzle.
                (true, 0) => "Right".into(),
                (true, 1) => "Left".into(),
                (true, n) => format!("Nozzle {}", n + 1),
            };
            status.nozzles.push(Temp { label, current, target });
        }
        status.nozzles.sort_by(|a, b| a.label.cmp(&b.label));
    }
    if status.nozzles.is_empty()
        && let Some(current) = num(p, "nozzle_temper")
    {
        status.nozzles.push(Temp {
            label: "Nozzle".into(),
            current,
            target: num(p, "nozzle_target_temper").unwrap_or(0.0),
        });
    }

    status.bed = num(p, "bed_temper")
        .map(|current| (current, num(p, "bed_target_temper").unwrap_or(0.0)))
        .or_else(|| device?.get("bed")?.get("info")?.get("temp").and_then(packed))
        .map(|(current, target)| Temp { label: "Bed".into(), current, target });

    status.chamber = if has_chamber_sensor(&status.model) {
        device
            .and_then(|d| d.get("ctc")?.get("info")?.get("temp"))
            .and_then(packed)
            .or_else(|| num(p, "chamber_temper").map(|c| (c, 0.0)))
            .map(|(current, target)| Temp { label: "Chamber".into(), current, target })
    } else {
        None
    };

    status.light = p.get("lights_report").and_then(Value::as_array).and_then(|lights| {
        let chamber: Vec<_> = lights
            .iter()
            .filter(|l| l.get("node").and_then(Value::as_str).is_some_and(|n| n.starts_with("chamber_light")))
            .collect();
        (!chamber.is_empty()).then(|| chamber.iter().any(|l| l.get("mode").and_then(Value::as_str) == Some("on")))
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn merges_deltas() {
        let mut doc = json!({"mc_percent": 10, "device": {"bed": {"info": {"temp": 1}}}});
        merge(&mut doc, json!({"mc_percent": 11, "device": {"ctc": {}}}));
        assert_eq!(doc["mc_percent"], 11);
        assert_eq!(doc["device"]["bed"]["info"]["temp"], 1);
    }

    #[test]
    fn decodes_h2d_temps() {
        let mut s = PrinterStatus { model: "h2d".into(), ..Default::default() };
        let print = json!({
            "gcode_state": "RUNNING",
            "device": {
                "extruder": {"info": [
                    {"id": 0, "temp": (220 << 16) | 219},
                    {"id": 1, "temp": 38}
                ]},
                "bed": {"info": {"temp": (65 << 16) | 64}},
                "ctc": {"info": {"temp": 35}}
            }
        });
        apply(&mut s, &print);
        assert_eq!(s.nozzles.len(), 2);
        assert_eq!(s.nozzles[0].label, "Left");
        assert_eq!(s.nozzles[1].current, 219.0);
        assert_eq!(s.nozzles[1].target, 220.0);
        assert_eq!(s.bed.unwrap().target, 65.0);
        assert_eq!(s.chamber.unwrap().current, 35.0);
    }

    #[test]
    fn reads_p1s_fields() {
        let mut s = PrinterStatus { model: "p1s".into(), ..Default::default() };
        let print = json!({
            "gcode_state": "RUNNING", "mc_percent": 42, "mc_remaining_time": 75,
            "nozzle_temper": 219.5, "nozzle_target_temper": 220, "bed_temper": 60,
            "chamber_temper": 5, "subtask_name": "benchy.3mf",
            "lights_report": [{"node": "chamber_light", "mode": "on"}]
        });
        apply(&mut s, &print);
        assert_eq!(s.percent, Some(42.0));
        assert_eq!(s.task.as_deref(), Some("benchy"));
        assert!(s.chamber.is_none());
        assert_eq!(s.light, Some(true));
    }
}
