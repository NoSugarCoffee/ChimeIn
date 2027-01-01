#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Phase {
    Loading,
    Missing,
    Downloading,
    Ready,
    Starting,
    Listening,
    Processing,
    Denied,
    LostFocus,
    Background,
    Interrupted,
    RouteChanged,
    SessionReset,
    TimedOut,
    InputFailed,
    Failed,
    Quiet,
}

impl Phase {
    pub(crate) fn busy(self) -> bool {
        matches!(
            self,
            Self::Starting | Self::Listening | Self::Processing | Self::Loading | Self::Downloading
        )
    }

    pub(crate) fn action(self) -> Action {
        match self {
            Self::Missing => Action::Load,
            Self::Listening => Action::Stop,
            Self::Starting | Self::Processing | Self::Loading | Self::Downloading => Action::Wait,
            _ => Action::Start,
        }
    }
}

#[derive(Debug, PartialEq)]
pub(crate) enum Action {
    Load,
    Start,
    Stop,
    Wait,
}

/// A setup retry must re-run deployment and reload model state without starting
/// a download or requesting the microphone.
pub(crate) fn setup_retry_blocks_action(phase: Phase, deploy_failed: bool) -> bool {
    deploy_failed && !phase.busy()
}

pub(crate) fn has_signal(samples: &[f32]) -> bool {
    (4000..=480000).contains(&samples.len())
        && samples.iter().all(|s| s.is_finite())
        && samples
            .as_chunks::<320>()
            .0
            .iter()
            .filter(|frame| frame.iter().map(|v| v * v).sum::<f32>() > 320.0 * 0.002_f32.powi(2))
            .take(4)
            .count()
            == 4
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tap_does_not_reenter_and_errors_allow_retry() {
        for state in [
            Phase::Loading,
            Phase::Processing,
            Phase::Starting,
            Phase::Downloading,
        ] {
            assert!(state.busy());
            assert_eq!(state.action(), Action::Wait);
        }
        assert_eq!(Phase::Listening.action(), Action::Stop);
        assert_eq!(Phase::Missing.action(), Action::Load);
        assert!(setup_retry_blocks_action(Phase::Missing, true));
        assert!(setup_retry_blocks_action(Phase::Ready, true));
        assert!(!setup_retry_blocks_action(Phase::Missing, false));
        assert!(!setup_retry_blocks_action(Phase::Loading, true));
        for state in [
            Phase::Ready,
            Phase::Denied,
            Phase::Interrupted,
            Phase::Failed,
            Phase::Quiet,
        ] {
            assert!(!state.busy());
            assert_eq!(state.action(), Action::Start);
        }
    }

    #[test]
    fn rejects_silence_clicks_short_and_invalid_recordings() {
        let mut pcm = vec![0.0; 16000];
        assert!(!has_signal(&pcm));
        pcm[70] = 0.95;
        assert!(!has_signal(&pcm));
        pcm[100..2200].fill(0.08);
        assert!(!has_signal(&pcm[..3000]));
        assert!(has_signal(&pcm));
        pcm[0] = f32::NAN;
        assert!(!has_signal(&pcm));
        assert!(!has_signal(&vec![0.1; 480001]));
    }
}
