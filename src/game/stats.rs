use crate::metrics::Fps;
use std::collections::{HashMap, VecDeque};

const WINDOW_US: i64 = 5_000_000;

// One timeline per swap chain. Mixing two windows doubles the reported FPS.
#[derive(Default)]
pub(super) struct Frames {
    pub pid: u32,
    chains: HashMap<u64, VecDeque<i64>>,
}
impl Frames {
    pub fn target(&mut self, pid: u32) {
        if self.pid != pid {
            self.pid = pid;
            self.chains.clear();
        }
    }
    pub fn push(&mut self, chain: u64, time: i64) {
        if self.chains.len() >= 32 && !self.chains.contains_key(&chain) {
            return;
        }
        let q = self.chains.entry(chain).or_default();
        if let Some(&prev) = q.back() {
            if time <= prev {
                return;
            }
            if time - prev > 2_000_000 {
                q.clear()
            }
        }
        q.push_back(time);
        while q.len() > 240_000 || q[0] < time - WINDOW_US {
            q.pop_front();
        }
    }
    pub fn read(&mut self, now: i64) -> Option<Fps> {
        self.chains
            .retain(|_, v| v.back().is_some_and(|t| now - t < 2_500_000));
        let (count, q) = self
            .chains
            .values()
            .map(|q| {
                let start = q[q.len() - 1] - 1_000_000;
                let n = q.len() - 1 - q.partition_point(|t| *t < start);
                (n, q)
            })
            .max_by_key(|(n, q)| (*n, q.len()))?;
        let last = q.len() - 1;
        let span = q[last] - q[0];
        // Require sustained presents before replacing the clock.
        if count < 5 || span < 800_000 {
            return None;
        }
        let fps = |n: usize, us: i64| (1e6 * n as f64 / us as f64).round().min(9999.) as u16;
        let low = if last >= 100 {
            let mut times: Vec<_> = q.iter().skip(1).zip(q.iter()).map(|(b, a)| b - a).collect();
            let slow = last.div_ceil(100);
            times.select_nth_unstable_by(slow, |a, b| b.cmp(a));
            Some(fps(slow, times[..slow].iter().sum()))
        } else {
            None
        };
        Some(Fps {
            current: fps(count, q[last] - q[last - count]),
            average: fps(last, span),
            low,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn distinct_rates_and_slowest_percent() {
        let mut f = Frames::default();
        let mut t = 0;
        f.push(1, t);
        for i in 0..200 {
            t += match i {
                0 => 60_000,
                1 => 40_000,
                2..100 => 20_000,
                _ => 10_000,
            };
            f.push(1, t);
            if i % 4 == 0 {
                f.push(2, t);
            }
        }
        assert_eq!(
            f.read(t),
            Some(Fps {
                current: 100,
                average: 65,
                low: Some(20)
            })
        );
        f.target(15);
        assert_eq!(f.read(t), None);
    }
    #[test]
    fn slow_frame_expires_after_five_seconds() {
        let mut f = Frames::default();
        f.push(1, 0);
        for i in 0..=490 {
            f.push(1, 100_000 + i * 10_000);
        }
        assert_eq!(
            f.read(5_000_000),
            Some(Fps {
                current: 100,
                average: 98,
                low: Some(36)
            })
        );
        f.push(1, 5_010_000);
        assert_eq!(
            f.read(5_010_000),
            Some(Fps {
                current: 100,
                average: 100,
                low: Some(100)
            })
        );
    }
    #[test]
    fn warmup_expiry_and_window() {
        let mut f = Frames::default();
        for i in 0..51 {
            f.push(1, i * 20_000);
        }
        assert_eq!(f.read(1_000_000).unwrap().low, None);
        for i in 1..=500 {
            f.push(1, 1_000_000 + i * 10_000);
        }
        assert_eq!(
            f.read(6_000_000),
            Some(Fps {
                current: 100,
                average: 100,
                low: Some(100)
            })
        );
        assert_eq!(f.chains[&1].len(), 501);
        assert_eq!(f.read(9_000_000), None);
    }
}
