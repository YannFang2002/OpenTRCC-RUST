use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use crate::PresentMonFrame;

const MAX_CHAINS: usize = 128;
const MAX_SAMPLES: usize = 36_000;
const STALE_SECONDS: i64 = 2;
const LOW_HISTORY_SECONDS: i64 = 30;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct FrameRateReading {
    pub application: Option<String>,
    pub process_id: i32,
    pub swap_chain: Option<String>,
    pub current: Option<f64>,
    pub low_1: Option<f64>,
    pub displays: BTreeMap<i32, f64>,
    pub unavailable_reason: Option<String>,
}

#[derive(Debug, Clone, Copy)]
struct Sample {
    qpc: i64,
    displayed: bool,
    display: Option<i32>,
    ambiguous: bool,
}

#[derive(Debug)]
struct Chain {
    application: String,
    samples: Vec<Sample>,
}
impl Chain {
    fn latest(&self) -> i64 {
        self.samples.last().map_or(0, |sample| sample.qpc)
    }
}

/// Measures one application's main swap chain on the ETW/QPC clock.
#[derive(Debug)]
pub struct FrameRateTracker {
    frequency: i64,
    chains: HashMap<(i32, String), Chain>,
    selected: Option<(i32, String)>,
    selected_since: i64,
}

impl FrameRateTracker {
    pub fn new(frequency: i64) -> Self {
        Self {
            frequency: frequency.max(1),
            chains: HashMap::new(),
            selected: None,
            selected_since: 0,
        }
    }

    pub fn add(&mut self, frame: &PresentMonFrame) {
        if frame.present_qpc <= 0 || frame.generated || frame.process_id <= 0 {
            return;
        }
        let key = (frame.process_id, frame.swap_chain_address.clone());
        if !self.chains.contains_key(&key) {
            if self.chains.len() >= MAX_CHAINS {
                let oldest = self
                    .chains
                    .iter()
                    .filter(|(key, _)| Some(*key) != self.selected.as_ref())
                    .min_by_key(|(_, chain)| chain.latest())
                    .map(|(key, _)| key.clone());
                if let Some(oldest) = oldest {
                    self.chains.remove(&oldest);
                }
            }
            self.chains.insert(
                key.clone(),
                Chain {
                    application: frame.application.clone(),
                    samples: Vec::new(),
                },
            );
        }
        let Some(chain) = self.chains.get_mut(&key) else {
            return;
        };
        let sample = Sample {
            qpc: frame.present_qpc,
            displayed: frame.displayed,
            display: frame.displayed.then_some(frame.vid_pn_source_id).flatten(),
            ambiguous: false,
        };
        let index = if frame.present_qpc <= chain.latest() {
            lower_bound(&chain.samples, frame.present_qpc)
        } else {
            chain.samples.len()
        };
        if index < chain.samples.len() && chain.samples[index].qpc == frame.present_qpc {
            let existing = chain.samples[index];
            let ambiguous = existing.ambiguous
                || (existing.display.is_some()
                    && sample.display.is_some()
                    && existing.display != sample.display);
            chain.samples[index] = Sample {
                qpc: sample.qpc,
                displayed: existing.displayed || sample.displayed,
                display: if ambiguous {
                    None
                } else {
                    existing.display.or(sample.display)
                },
                ambiguous,
            };
            return;
        }
        chain.samples.insert(index, sample);
        let capacity = if Some(&key) == self.selected.as_ref() {
            MAX_SAMPLES
        } else {
            4096
        };
        if chain.samples.len() > capacity {
            chain.samples.drain(..capacity / 8);
        }
    }

    pub fn measure(
        &mut self,
        now: i64,
        foreground_pid: i32,
        pinned_application: Option<&str>,
    ) -> FrameRateReading {
        let stale = now - STALE_SECONDS * self.frequency;
        let mut expired = Vec::new();
        for (key, chain) in &mut self.chains {
            if chain.latest() <= stale {
                expired.push(key.clone());
                continue;
            }
            let history_seconds = if Some(key) == self.selected.as_ref() {
                LOW_HISTORY_SECONDS
            } else {
                1
            };
            let cutoff = stale - history_seconds * self.frequency;
            let remove = lower_bound(&chain.samples, cutoff);
            if remove > 0 {
                chain.samples.drain(..remove);
            }
        }
        for key in expired {
            self.chains.remove(&key);
        }

        let pid = self.choose_process(foreground_pid, pinned_application);
        if pid == 0 {
            let reason = if pinned_application.is_some_and(|s| !s.trim().is_empty()) {
                "等待固定的应用提交画面"
            } else {
                "等待前台应用提交画面"
            };
            return self.missing(pinned_application.map(str::to_string), 0, reason);
        }

        let mut keys: Vec<(i32, String)> = self
            .chains
            .keys()
            .filter(|(chain_pid, _)| *chain_pid == pid)
            .cloned()
            .collect();
        if keys.is_empty() {
            return self.missing(None, pid, "前台应用暂无新帧");
        }
        let end = keys
            .iter()
            .filter_map(|key| self.chains.get(key))
            .map(Chain::latest)
            .max()
            .unwrap_or(now)
            .min(now);
        let window = end - self.frequency;
        keys.retain(|key| self.chains.get(key).is_some_and(|chain| chain.latest() >= window));
        if keys.is_empty() {
            return self.missing(None, pid, "前台应用暂无新帧");
        }
        keys.sort_by(|a, b| {
            let visible_a = self
                .chains
                .get(a)
                .map_or(0, |chain| count_displayed(chain, window, end));
            let visible_b = self
                .chains
                .get(b)
                .map_or(0, |chain| count_displayed(chain, window, end));
            visible_b
                .cmp(&visible_a)
                .then_with(|| (Some(b) == self.selected.as_ref()).cmp(&(Some(a) == self.selected.as_ref())))
        });
        let main_key = keys[0].clone();
        let main_visible = self
            .chains
            .get(&main_key)
            .map_or(0, |chain| count_displayed(chain, window, end));
        let main_application = self.chains.get(&main_key).map(|chain| chain.application.clone());
        if main_visible == 0 && keys.len() > 1 {
            return self.missing(main_application, pid, "无法确定应用的主交换链");
        }
        if self.selected.as_ref() != Some(&main_key) {
            self.selected = Some(main_key.clone());
            self.selected_since = now;
        }
        let current = self
            .chains
            .get(&main_key)
            .and_then(|chain| self.rate(&chain.samples, window, end));
        let mut intervals = Vec::new();
        if let Some(chain) = self.chains.get(&main_key) {
            let begin_qpc = self
                .selected_since
                .max(end - LOW_HISTORY_SECONDS * self.frequency);
            let begin = lower_bound(&chain.samples, begin_qpc);
            for pair in chain.samples[begin..].windows(2) {
                if pair[1].qpc > end {
                    break;
                }
                let ticks = pair[1].qpc - pair[0].qpc;
                if ticks > 0 {
                    intervals.push(1000.0 * ticks as f64 / self.frequency as f64);
                }
            }
        }
        let low_1 = if current.is_some() && intervals.len() >= 100 {
            Some(percentile_fps(intervals.iter().copied(), 0.99))
        } else {
            None
        };
        let mut displays = BTreeMap::new();
        let mut ambiguous = HashSet::new();
        for key in &keys {
            let Some(chain) = self.chains.get(key) else {
                continue;
            };
            let source = unique_display(&chain.samples, window, end);
            if let (Some(source), Some(rate)) = (source, self.rate(&chain.samples, window, end))
                && displays.insert(source, rate).is_some()
            {
                ambiguous.insert(source);
            }
        }
        for source in ambiguous {
            displays.remove(&source);
        }
        FrameRateReading {
            application: main_application,
            process_id: pid,
            swap_chain: Some(main_key.1),
            current,
            low_1,
            displays,
            unavailable_reason: current.is_none().then(|| "等待足够的帧间隔".into()),
        }
    }

    fn missing(&mut self, application: Option<String>, pid: i32, reason: &str) -> FrameRateReading {
        self.selected = None;
        FrameRateReading {
            application,
            process_id: pid,
            swap_chain: None,
            current: None,
            low_1: None,
            displays: BTreeMap::new(),
            unavailable_reason: Some(reason.into()),
        }
    }

    fn choose_process(&self, foreground: i32, pinned: Option<&str>) -> i32 {
        let Some(pinned) = pinned.map(str::trim).filter(|s| !s.is_empty()) else {
            return foreground;
        };
        let wanted = Path::new(pinned)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(pinned);
        let matches: HashSet<i32> = self
            .chains
            .iter()
            .filter(|(_, chain)| {
                Path::new(&chain.application)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .is_some_and(|name| name.eq_ignore_ascii_case(wanted))
            })
            .map(|((pid, _), _)| *pid)
            .collect();
        if matches.contains(&foreground) {
            return foreground;
        }
        if let Some((pid, _)) = &self.selected
            && matches.contains(pid)
        {
            return *pid;
        }
        if matches.len() == 1 {
            return *matches.iter().next().unwrap();
        }
        0
    }

    fn rate(&self, samples: &[Sample], start: i64, end: i64) -> Option<f64> {
        let first = lower_bound(samples, start);
        let last_index = lower_bound(samples, end.saturating_add(1));
        if last_index == 0 {
            return None;
        }
        let last = last_index - 1;
        if last <= first || samples[last].qpc == samples[first].qpc {
            return None;
        }
        Some((last - first) as f64 * self.frequency as f64 / (samples[last].qpc - samples[first].qpc) as f64)
    }
}

pub fn percentile_fps(values: impl IntoIterator<Item = f64>, percentile: f64) -> f64 {
    let mut positive: Vec<f64> = values.into_iter().filter(|v| *v > 0.0 && v.is_finite()).collect();
    if positive.is_empty() {
        return f64::NAN;
    }
    positive.sort_by(f64::total_cmp);
    let index = ((positive.len() as f64 * percentile).ceil() as isize - 1)
        .clamp(0, positive.len() as isize - 1) as usize;
    1000.0 / positive[index]
}

fn count_displayed(chain: &Chain, start: i64, end: i64) -> usize {
    let begin = lower_bound(&chain.samples, start);
    chain.samples[begin..]
        .iter()
        .take_while(|sample| sample.qpc <= end)
        .filter(|sample| sample.displayed)
        .count()
}

fn unique_display(samples: &[Sample], start: i64, end: i64) -> Option<i32> {
    let begin = lower_bound(samples, start);
    let mut source = None;
    for sample in samples[begin..].iter().take_while(|sample| sample.qpc <= end) {
        if sample.displayed {
            if sample.ambiguous
                || sample.display.is_none()
                || source.is_some_and(|s| Some(s) != sample.display)
            {
                return None;
            }
            source = sample.display;
        }
    }
    source
}

fn lower_bound(samples: &[Sample], qpc: i64) -> usize {
    samples.partition_point(|sample| sample.qpc < qpc)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(pid: i32, chain: &str, qpc: i64, display: Option<i32>) -> PresentMonFrame {
        PresentMonFrame {
            application: "game.exe".into(),
            process_id: pid,
            swap_chain_address: chain.into(),
            ms_between_presents: 10.0,
            vid_pn_source_id: display,
            present_qpc: qpc,
            displayed: display.is_some(),
            generated: false,
        }
    }

    #[test]
    fn measures_one_second_rate_and_ignores_generated_frames() {
        let mut tracker = FrameRateTracker::new(10_000_000);
        for i in 0..=120 {
            tracker.add(&frame(42, "A", 1_000_000_000 + i * 83_333, Some(1)));
        }
        let mut generated = frame(42, "A", 1_000_000_000 + 121 * 83_333, Some(1));
        generated.generated = true;
        tracker.add(&generated);
        let reading = tracker.measure(1_000_000_000 + 120 * 83_333 + 10_000_000, 42, None);
        let fps = reading.current.unwrap();
        assert!((fps - 120.0).abs() < 1.0, "fps={fps}");
        assert_eq!(reading.displays.get(&1).copied().map(round), Some(120));
        assert_eq!(reading.application.as_deref(), Some("game.exe"));
    }

    #[test]
    fn low_one_requires_history_and_pinned_process_wins() {
        let mut tracker = FrameRateTracker::new(1000);
        let mut qpc = 1000i64;
        for i in 0..=1500 {
            tracker.add(&frame(7, "A", qpc, Some(2)));
            qpc += if i % 10 == 0 { 20 } else { 10 };
        }
        let latest = qpc - 10;
        assert_eq!(tracker.measure(3000, 99, Some("game.exe")).process_id, 7);
        let reading = tracker.measure(latest + 10, 99, Some("game.exe"));
        assert_eq!(reading.process_id, 7);
        assert!(reading.low_1.is_some());
        assert!(reading.current.unwrap() > 50.0, "current={:?}", reading.current);
    }

    #[test]
    fn stale_chains_are_dropped() {
        let mut tracker = FrameRateTracker::new(1000);
        tracker.add(&frame(1, "A", 1000, None));
        let reading = tracker.measure(1000 + 3000, 1, None);
        assert!(reading.current.is_none());
        assert!(reading.unavailable_reason.is_some());
    }

    fn round(value: f64) -> i64 {
        value.round() as i64
    }
}
