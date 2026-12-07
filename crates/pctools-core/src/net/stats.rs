//! Latency statistics, and working out where packet loss starts.

use serde::Serialize;

#[derive(Debug, Clone, Default, Serialize)]
pub struct PingStats {
    pub sent: usize,
    pub received: usize,
    pub loss_percent: f64,
    pub min_ms: Option<f64>,
    pub avg_ms: Option<f64>,
    pub max_ms: Option<f64>,
    /// Mean difference between consecutive replies (RFC 3550 style, simple).
    pub jitter_ms: Option<f64>,
    /// Every sample, `None` for a lost one: for graphs.
    pub samples: Vec<Option<f64>>,
}

impl PingStats {
    pub fn from_samples(samples: &[Option<f64>]) -> Self {
        let got: Vec<f64> = samples.iter().flatten().copied().collect();
        let sent = samples.len();
        let received = got.len();
        let jitter = (got.len() >= 2).then(|| got.windows(2).map(|w| (w[1] - w[0]).abs()).sum::<f64>() / (got.len() - 1) as f64);
        Self {
            sent,
            received,
            loss_percent: if sent == 0 {
                0.0
            } else {
                (sent - received) as f64 * 100.0 / sent as f64
            },
            min_ms: got.iter().copied().reduce(f64::min),
            avg_ms: (!got.is_empty()).then(|| got.iter().sum::<f64>() / got.len() as f64),
            max_ms: got.iter().copied().reduce(f64::max),
            jitter_ms: jitter,
            samples: samples.to_vec(),
        }
    }

    pub fn median_ms(&self) -> Option<f64> {
        median(self.samples.iter().flatten().copied().collect())
    }
}

pub fn median(mut values: Vec<f64>) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(|a, b| a.total_cmp(b));
    let mid = values.len() / 2;
    Some(if values.len().is_multiple_of(2) {
        (values[mid - 1] + values[mid]) / 2.0
    } else {
        values[mid]
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum LossWhere {
    None,
    /// Between this PC and the router: Wi-Fi, cable, or the router itself.
    Local,
    /// Past the router: the line or the provider.
    Upstream,
}

#[derive(Debug, Clone, Serialize)]
pub struct LossReport {
    pub place: LossWhere,
    pub text: String,
}

/// Compares the router and the internet. Loss or jitter that already shows
/// up at the router is a local problem; loss that only appears beyond it is
/// the line or the provider. This is the question people actually have:
/// "is it my Wi-Fi or my internet?"
pub fn locate_loss(router: &PingStats, internet: &PingStats) -> LossReport {
    let local_loss = router.loss_percent >= 2.0;
    let upstream_loss = internet.loss_percent >= 2.0 && internet.loss_percent > router.loss_percent + 1.0;
    let local_jitter = router.jitter_ms.is_some_and(|j| j > 10.0);
    let (place, text) = if local_loss || (local_jitter && !upstream_loss) {
        (
            LossWhere::Local,
            format!(
                "The problem starts before your router: {:.0}% loss and {:.0} ms jitter to it. Move closer to the router, try a cable, or restart the router.",
                router.loss_percent,
                router.jitter_ms.unwrap_or(0.0)
            ),
        )
    } else if upstream_loss {
        (
            LossWhere::Upstream,
            format!(
                "Your local network is clean ({:.0}% loss to the router) but {:.0}% of packets are lost beyond it. That is the line or the provider.",
                router.loss_percent, internet.loss_percent
            ),
        )
    } else {
        (
            LossWhere::None,
            "No packet loss worth mentioning, locally or beyond the router.".into(),
        )
    };
    LossReport { place, text }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statistics() {
        let s = PingStats::from_samples(&[Some(10.0), None, Some(20.0), Some(12.0)]);
        assert_eq!((s.sent, s.received), (4, 3));
        assert_eq!(s.loss_percent, 25.0);
        assert_eq!(s.min_ms, Some(10.0));
        assert_eq!(s.max_ms, Some(20.0));
        assert_eq!(s.avg_ms, Some(14.0));
        assert_eq!(s.jitter_ms, Some((10.0 + 8.0) / 2.0));
        assert_eq!(s.median_ms(), Some(12.0));
        let empty = PingStats::from_samples(&[None, None]);
        assert_eq!((empty.loss_percent, empty.avg_ms, empty.jitter_ms), (100.0, None, None));
        assert_eq!(PingStats::from_samples(&[]).loss_percent, 0.0);
        assert_eq!(median(vec![1.0, 4.0, 2.0, 3.0]), Some(2.5));
    }

    fn stats(loss: usize, of: usize, ms: &[f64]) -> PingStats {
        let mut samples: Vec<Option<f64>> = ms.iter().map(|m| Some(*m)).cycle().take(of - loss).collect();
        samples.extend(std::iter::repeat_n(None, loss));
        PingStats::from_samples(&samples)
    }

    #[test]
    fn loss_location() {
        let clean = stats(0, 50, &[2.0, 3.0]);
        let lossy = stats(5, 50, &[20.0, 22.0]);
        assert_eq!(locate_loss(&clean, &stats(0, 50, &[20.0])).place, LossWhere::None);
        assert_eq!(locate_loss(&clean, &lossy).place, LossWhere::Upstream);
        assert_eq!(
            locate_loss(&lossy, &lossy).place,
            LossWhere::Local,
            "loss already at the router is local"
        );
        let jittery_wifi = stats(0, 50, &[2.0, 40.0]);
        assert_eq!(locate_loss(&jittery_wifi, &stats(0, 50, &[20.0, 60.0])).place, LossWhere::Local);
    }
}
