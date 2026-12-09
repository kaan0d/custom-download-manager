//! Options → Speed → "Share the speed equally": while two or more downloads run, each file
//! download is held to an equal part of what the connection gives all of them together, so one
//! doesn't run at 4 while the rest crawl at 3, 2 and 1. A download that can't use its part (its
//! server is slower) leaves the rest to the others (water-filling).
//!
//! The connection's capacity isn't known: it is measured. Alone, downloads run free and the
//! best total seen is the estimate; with two or more it follows the total (a little above it,
//! and probing upward while the downloads fill their parts), so a faster connection is found
//! again. Pure functions and a small state, once a second.

/// The least a download is held to, bytes/s.
const FLOOR: f64 = 16.0 * 1024.0;

/// A download as the sharing sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flow {
    /// The speed it has now.
    pub rate: f64,
    /// The cap this sharing gave it last time (None: free), which says whether it was held.
    pub cap: Option<f64>,
    /// Its own limit, the user's.
    pub own: Option<f64>,
    /// Whether the sharing can hold it (a file download; not a torrent or a video).
    pub holdable: bool,
}

impl Flow {
    /// What it would take if given room: unbounded when it was held back (or free), a little more
    /// than it has when it fell short of its part (its server is the limit), at most its own limit.
    fn demand(&self) -> f64 {
        let want = match self.cap {
            Some(c) if self.rate < 0.85 * c => self.rate * 1.15 + FLOOR,
            _ if !self.holdable => self.rate * 1.1,
            _ => f64::INFINITY,
        };
        self.own.map_or(want, |o| want.min(o))
    }
}

/// The part each holdable download may take of `capacity`: the level `s` where the downloads'
/// demands, each at most `s`, add up to the capacity. None: everything fits, nobody is held.
pub fn level(capacity: f64, flows: &[Flow]) -> Option<f64> {
    if flows.iter().map(Flow::demand).sum::<f64>() <= capacity {
        return None;
    }
    // What can't be held takes its part first; the rest is shared by the downloads that can.
    let fixed: f64 = flows.iter().filter(|f| !f.holdable).map(Flow::demand).sum();
    let mut demands: Vec<f64> = flows
        .iter()
        .filter(|f| f.holdable)
        .map(Flow::demand)
        .collect();
    demands.sort_by(|a, b| a.total_cmp(b));
    let mut left = (capacity - fixed).max(0.0);
    let mut n = demands.len();
    for d in demands {
        let even = left / n as f64;
        if d <= even {
            left -= d;
            n -= 1;
        } else {
            return Some(even.max(FLOOR));
        }
    }
    None
}

/// The capacity estimate, looked at once a second.
#[derive(Clone, Copy, Debug, Default)]
pub struct Capacity {
    estimate: Option<f64>,
    best: f64,
    seen: u32,
}

impl Capacity {
    /// A look: the downloads together run at `total`, `n` of them. The estimate to share, once
    /// there is one (a few seconds of two or more running first).
    pub fn look(&mut self, total: f64, n: usize) -> Option<f64> {
        if n < 2 {
            self.estimate = None;
            self.seen = 0;
            // The best seen alone or in the first moments, slowly forgotten.
            self.best = (self.best * 0.995).max(total);
            return None;
        }
        match self.estimate {
            None => {
                self.seen += 1;
                self.best = self.best.max(total);
                if self.seen >= 4 && self.best > 0.0 {
                    self.estimate = Some(self.best);
                }
            }
            Some(e) if total >= 0.9 * e => self.estimate = Some(e * 1.05),
            Some(e) => self.estimate = Some((e * 0.97).max(total * 1.1)),
        }
        self.estimate
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(rate: f64, cap: Option<f64>) -> Flow {
        Flow {
            rate,
            cap,
            own: None,
            holdable: true,
        }
    }

    /// Four downloads on a 10 MB/s line each get 2.5 MB/s, whatever they run at now.
    #[test]
    fn equal_parts_of_the_capacity() {
        let flows = [
            file(4.0, None),
            file(3.0, None),
            file(2.0, None),
            file(1.0, None),
        ];
        assert_eq!(
            level(
                10.0 * 1024.0 * 1024.0,
                &flows.map(|f| Flow {
                    rate: f.rate * 1048576.0,
                    ..f
                })
            ),
            Some(2.5 * 1024.0 * 1024.0)
        );
    }

    /// A download that can't fill its part leaves the rest to the others.
    #[test]
    fn a_slow_server_leaves_its_part_to_the_others() {
        let m = 1024.0 * 1024.0;
        let flows = [
            file(1.0 * m, Some(2.5 * m)),
            file(2.5 * m, Some(2.5 * m)),
            file(2.5 * m, Some(2.5 * m)),
            file(2.5 * m, Some(2.5 * m)),
        ];
        let s = level(10.0 * m, &flows).unwrap();
        // 10 - (1 * 1.15 + 16 KB) shared by three: about 2.9 MB/s.
        assert!((2.8 * m..3.0 * m).contains(&s), "{s}");
    }

    /// Room for everyone: nobody is held. A torrent is a fixed part, never held.
    #[test]
    fn nobody_is_held_when_all_fit() {
        let m = 1024.0 * 1024.0;
        assert_eq!(level(10.0 * m, &[file(1.0 * m, Some(5.0 * m)); 2]), None);
        let torrent = Flow {
            rate: 6.0 * m,
            cap: None,
            own: None,
            holdable: false,
        };
        let s = level(
            10.0 * m,
            &[torrent, file(5.0 * m, None), file(5.0 * m, None)],
        )
        .unwrap();
        assert!((1.6 * m..1.8 * m).contains(&s), "{s}");
    }

    /// A download's own limit below its part is its demand.
    #[test]
    fn an_own_limit_below_the_part_leaves_the_rest() {
        let m = 1024.0 * 1024.0;
        let own = Flow {
            own: Some(1.0 * m),
            ..file(1.0 * m, Some(5.0 * m))
        };
        let s = level(10.0 * m, &[own, file(9.0 * m, None), file(9.0 * m, None)]).unwrap();
        assert!((4.4 * m..4.6 * m).contains(&s), "{s}");
    }

    /// The estimate: none alone; after a few seconds of two or more it follows the total, probes
    /// up while they fill their parts and settles just above what they do.
    #[test]
    fn the_capacity_is_measured() {
        let mut c = Capacity::default();
        assert_eq!(c.look(1000.0, 1), None);
        for _ in 0..3 {
            assert_eq!(c.look(1000.0, 2), None);
        }
        let first = c.look(1000.0, 2).expect("an estimate after four looks");
        assert!((999.0..1001.0).contains(&first), "{first}");
        // The line is 1000: the estimate climbs while the total keeps up, then comes back down.
        let mut e = first;
        for _ in 0..40 {
            e = c.look(1000.0f64.min(e), 2).unwrap();
        }
        assert!((900.0..1200.0).contains(&e), "{e}");
        // One download left: no estimate.
        assert_eq!(c.look(1000.0, 1), None);
    }
}
