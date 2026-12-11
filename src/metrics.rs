//! Monitoring: session counters and passive score distribution.
//!
//! Nothing personal: no image, no template, no person identifier. Devices
//! are tracked to spot a camera that scores badly (repeated false
//! rejections) or a burst of suspicious images.
//!
//! - `GET /metrics`: Prometheus text format, global counters;
//! - `GET /v1/stats`: JSON, with per-device detail and current lockouts.
//!
//! The passive score distribution of sessions **accepted by the head
//! turn** (`shadow` mode) is that of real faces on real phones:
//! it is what lets us choose the threshold without a reference tablet.

use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    fmt::Write as _,
    sync::Mutex,
    time::Instant,
};

use serde::Serialize;

/// Passive score bucket bounds (Prometheus format: "at most").
const SCORE_BUCKETS: [f64; 12] = [0.1, 0.3, 0.5, 0.7, 0.8, 0.85, 0.9, 0.93, 0.95, 0.97, 0.99, 1.0];
/// Sessions kept per device for its recent statistics.
const DEVICE_HISTORY: usize = 50;
const MAX_DEVICES: usize = 10_000;

#[derive(Debug, Clone, Default, Serialize)]
pub struct Histogram {
    /// Cumulative counts per bound of `SCORE_BUCKETS`.
    pub counts: Vec<u64>,
    pub sum: f64,
    pub count: u64,
}

impl Histogram {
    fn observe(&mut self, v: f64) {
        if self.counts.is_empty() {
            self.counts = vec![0; SCORE_BUCKETS.len()];
        }
        for (c, b) in self.counts.iter_mut().zip(SCORE_BUCKETS) {
            if v <= b {
                *c += 1;
            }
        }
        self.sum += v;
        self.count += 1;
    }
}

/// End of a session, as monitoring sees it.
#[derive(Debug, Clone)]
pub struct SessionEnd<'a> {
    pub mode: &'a str,
    pub liveness: &'a str,
    /// accepted, enrolled, interrupted, or the rejection reason.
    pub outcome: &'a str,
    pub site: &'a str,
    pub device: &'a str,
    /// Median passive score: front-facing images, head turn images.
    pub passive_front: Option<f32>,
    pub passive_turn: Option<f32>,
}

#[derive(Default)]
struct Device {
    sessions: u64,
    accepted: u64,
    spoof_suspected: u64,
    /// (front-facing passive score of accepted sessions), the most recent.
    accepted_passive: VecDeque<f32>,
    last_seen: Option<Instant>,
}

#[derive(Default)]
struct Inner {
    sessions: BTreeMap<(String, String, String), u64>,
    passive_front: BTreeMap<&'static str, Histogram>,
    passive_turn: BTreeMap<&'static str, Histogram>,
    security: BTreeMap<String, u64>,
    devices: HashMap<(String, String), Device>,
}

#[derive(Default)]
pub struct Metrics {
    inner: Mutex<Inner>,
}

#[derive(Debug, Serialize)]
pub struct DeviceStats {
    pub site: String,
    pub device: String,
    pub sessions: u64,
    pub accepted: u64,
    pub spoof_suspected: u64,
    /// Over the latest accepted sessions: median and 10th percentile of the passive score.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub passive_median: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub passive_p10: Option<f32>,
}

fn percentile(v: &[f32], p: f32) -> Option<f32> {
    let mut s = v.to_vec();
    s.sort_by(f32::total_cmp);
    (!s.is_empty()).then(|| s[((s.len() - 1) as f32 * p).round() as usize])
}

impl Metrics {
    pub fn session(&self, e: &SessionEnd) {
        let mut m = self.inner.lock().expect("verrou");
        *m.sessions.entry((e.mode.into(), e.liveness.into(), e.outcome.into())).or_default() += 1;
        if e.mode != "identify" {
            return;
        }
        // Only two groups: accepted sessions (in shadow mode, these are
        // real faces) and the others.
        let group = if e.outcome == "accepted" { "accepted" } else { "not_accepted" };
        if let Some(v) = e.passive_front {
            m.passive_front.entry(group).or_default().observe(v as f64);
        }
        if let Some(v) = e.passive_turn {
            m.passive_turn.entry(group).or_default().observe(v as f64);
        }
        if m.devices.len() > MAX_DEVICES {
            let oldest = m.devices.iter().min_by_key(|(_, d)| d.last_seen).map(|(k, _)| k.clone());
            if let Some(k) = oldest {
                m.devices.remove(&k);
            }
        }
        let d = m.devices.entry((e.site.into(), e.device.into())).or_default();
        d.sessions += 1;
        d.last_seen = Some(Instant::now());
        match e.outcome {
            "accepted" => {
                d.accepted += 1;
                if let Some(v) = e.passive_front {
                    d.accepted_passive.push_back(v);
                    if d.accepted_passive.len() > DEVICE_HISTORY {
                        d.accepted_passive.pop_front();
                    }
                }
            }
            "spoof_suspected" => d.spoof_suspected += 1,
            _ => {}
        }
    }

    /// Security event: suspicious image, lockout, attempt on a locked-out person.
    pub fn security(&self, kind: &str) {
        *self.inner.lock().expect("verrou").security.entry(kind.into()).or_default() += 1;
    }

    pub fn devices(&self) -> Vec<DeviceStats> {
        let m = self.inner.lock().expect("verrou");
        let mut v: Vec<DeviceStats> = m
            .devices
            .iter()
            .map(|((site, device), d)| {
                let s: Vec<f32> = d.accepted_passive.iter().copied().collect();
                DeviceStats {
                    site: site.clone(), device: device.clone(), sessions: d.sessions, accepted: d.accepted,
                    spoof_suspected: d.spoof_suspected,
                    passive_median: percentile(&s, 0.5), passive_p10: percentile(&s, 0.1),
                }
            })
            .collect();
        v.sort_by(|a, b| (&a.site, &a.device).cmp(&(&b.site, &b.device)));
        v
    }

    pub fn histograms(&self) -> serde_json::Value {
        let m = self.inner.lock().expect("verrou");
        serde_json::json!({ "buckets": SCORE_BUCKETS, "front": m.passive_front, "turn": m.passive_turn })
    }

    /// Finished sessions, by mode, liveness mode and outcome.
    pub fn sessions(&self) -> Vec<serde_json::Value> {
        let m = self.inner.lock().expect("verrou");
        m.sessions
            .iter()
            .map(|((mode, liveness, outcome), n)| {
                serde_json::json!({ "mode": mode, "liveness": liveness, "outcome": outcome, "count": n })
            })
            .collect()
    }

    pub fn security_counts(&self) -> BTreeMap<String, u64> {
        self.inner.lock().expect("verrou").security.clone()
    }

    /// Prometheus text format.
    pub fn render(&self) -> String {
        let m = self.inner.lock().expect("verrou");
        let mut out = String::new();
        let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
        out.push_str("# HELP face_sessions_total Sessions terminées, par mode, mode de vivacité et résultat.\n");
        out.push_str("# TYPE face_sessions_total counter\n");
        for ((mode, liveness, outcome), n) in &m.sessions {
            let _ = writeln!(out, "face_sessions_total{{mode=\"{}\",liveness=\"{}\",outcome=\"{}\"}} {n}",
                             esc(mode), esc(liveness), esc(outcome));
        }
        out.push_str("# HELP face_security_events_total Images suspectes, blocages, essais sur une personne bloquée.\n");
        out.push_str("# TYPE face_security_events_total counter\n");
        for (kind, n) in &m.security {
            let _ = writeln!(out, "face_security_events_total{{kind=\"{}\"}} {n}", esc(kind));
        }
        for (name, hists, help) in [
            ("face_passive_front", &m.passive_front, "Médiane du score passif des images de face, par session."),
            ("face_passive_turn", &m.passive_turn, "Médiane du score passif pendant le mouvement de tête, par session."),
        ] {
            let _ = writeln!(out, "# HELP {name} {help}\n# TYPE {name} histogram");
            for (group, h) in hists {
                for (b, c) in SCORE_BUCKETS.iter().zip(&h.counts) {
                    let _ = writeln!(out, "{name}_bucket{{session=\"{group}\",le=\"{b}\"}} {c}");
                }
                let _ = writeln!(out, "{name}_bucket{{session=\"{group}\",le=\"+Inf\"}} {}", h.count);
                let _ = writeln!(out, "{name}_sum{{session=\"{group}\"}} {}", h.sum);
                let _ = writeln!(out, "{name}_count{{session=\"{group}\"}} {}", h.count);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn end<'a>(outcome: &'a str, device: &'a str, front: Option<f32>) -> SessionEnd<'a> {
        SessionEnd { mode: "identify", liveness: "shadow", outcome, site: "s", device, passive_front: front, passive_turn: None }
    }

    #[test]
    fn counts_sessions_and_score_distribution() {
        let m = Metrics::default();
        m.session(&end("accepted", "phone", Some(0.99)));
        m.session(&end("accepted", "phone", Some(0.60)));
        m.session(&end("spoof_suspected", "phone", Some(0.05)));
        m.session(&end("accepted", "other", None));
        m.security("spoof_suspected");
        let text = m.render();
        assert!(text.contains(r#"face_sessions_total{mode="identify",liveness="shadow",outcome="accepted"} 3"#), "{text}");
        assert!(text.contains(r#"face_passive_front_bucket{session="accepted",le="0.7"} 1"#), "{text}");
        assert!(text.contains(r#"face_passive_front_bucket{session="accepted",le="+Inf"} 2"#), "{text}");
        assert!(text.contains(r#"face_passive_front_bucket{session="not_accepted",le="0.1"} 1"#), "{text}");
        assert!(text.contains(r#"face_security_events_total{kind="spoof_suspected"} 1"#), "{text}");

        let d = m.devices();
        let phone = d.iter().find(|d| d.device == "phone").unwrap();
        assert_eq!((phone.sessions, phone.accepted, phone.spoof_suspected), (3, 2, 1));
        assert_eq!(phone.passive_p10, Some(0.60));
    }
}
