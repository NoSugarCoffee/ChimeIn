use crate::Phase;

#[derive(Default, Debug, PartialEq)]
pub enum Capture {
    #[default]
    Requesting,
    Waiting,
    Starting,
    Listening,
    Closed,
}

#[derive(Clone, Copy, Debug)]
pub enum Event {
    Granted(bool),
    Active,
    FirstFrame,
    LostFocus,
    Background,
    Interruption(bool),
    Route(bool),
    Reset,
    ActivationTimeout,
    Timeout,
    Stop,
    Denied,
    Failure,
}

#[derive(Debug, PartialEq)]
pub enum Effect {
    Ignore,
    Wait,
    Start,
    Listen,
    Submit,
    Cancel(Phase),
}

impl Capture {
    pub fn handle(&mut self, event: Event) -> Effect {
        use Capture::*;
        use Effect::*;
        use Event::*;
        let (next, effect) = match (&*self, event) {
            (Closed, _) => return Ignore,
            (_, Background) => (Closed, Cancel(Phase::Background)),
            (Requesting, Denied) => (Closed, Cancel(Phase::Denied)),
            (Requesting, Granted(false)) => (Waiting, Wait),
            (Requesting, Granted(true)) | (Waiting, Active) => (Starting, Start),
            (Starting, FirstFrame) => (Listening, Listen),
            (Waiting, ActivationTimeout) | (Starting, Timeout) => (Closed, Cancel(Phase::TimedOut)),
            (Starting | Listening, LostFocus) => (Closed, Cancel(Phase::LostFocus)),
            (Starting | Listening, Interruption(true)) => (Closed, Cancel(Phase::Interrupted)),
            (Starting | Listening, Route(true)) => (Closed, Cancel(Phase::RouteChanged)),
            (Starting | Listening, Reset) => (Closed, Cancel(Phase::SessionReset)),
            (Starting | Listening, Failure) => (Closed, Cancel(Phase::InputFailed)),
            (Starting | Listening, Stop) => (Closed, Submit),
            _ => return Ignore,
        };
        *self = next;
        effect
    }
}

#[cfg(test)]
mod tests {
    use super::{Capture, Effect::*, Event::*, Phase};
    #[test]
    fn permission_and_first_frame_can_arrive_after_inactivity() {
        let mut c = Capture::default();
        for (event, expected) in [
            (LostFocus, Ignore),
            (Granted(false), Wait),
            (Active, Start),
            (Active, Ignore),
            (ActivationTimeout, Ignore),
            (Route(false), Ignore),
            (Interruption(false), Ignore),
            (FirstFrame, Listen),
            (Timeout, Ignore),
            (Stop, Submit),
            (Stop, Ignore),
            (Interruption(true), Ignore),
            (Route(true), Ignore),
        ] {
            assert_eq!(c.handle(event), expected);
        }
    }
    #[test]
    fn late_permission_and_activation_never_reopen() {
        for events in [
            vec![Background],
            vec![Granted(false), Background],
            vec![Granted(false), ActivationTimeout],
            vec![Denied],
        ] {
            let mut c = Capture::default();
            for e in events {
                c.handle(e);
            }
            assert_eq!(c.handle(Granted(true)), Ignore);
            assert_eq!(c.handle(Active), Ignore);
        }
        let mut c = Capture::default();
        assert_eq!(c.handle(Active), Ignore);
        assert_eq!(c.handle(Granted(true)), Start);
        assert_eq!(c.handle(FirstFrame), Listen);
        assert_eq!(c.handle(Stop), Submit);
    }
    #[test]
    fn stop_before_first_frame_never_reopens_the_microphone() {
        let mut c = Capture::default();
        assert_eq!(c.handle(Granted(true)), Start);
        assert_eq!(c.handle(Stop), Submit);
        assert_eq!(c.handle(FirstFrame), Ignore);
        assert_eq!(c.handle(Timeout), Ignore);
    }

    #[test]
    fn every_cancellation_is_terminal() {
        for (event, phase) in [
            (LostFocus, Phase::LostFocus),
            (Background, Phase::Background),
            (Interruption(true), Phase::Interrupted),
            (Route(true), Phase::RouteChanged),
            (Reset, Phase::SessionReset),
            (Timeout, Phase::TimedOut),
            (Failure, Phase::InputFailed),
        ] {
            let mut c = Capture::default();
            assert_eq!(c.handle(Granted(true)), Start);
            assert_eq!(c.handle(event), Cancel(phase));
            assert_eq!(c.handle(Stop), Ignore);
            assert_eq!(c.handle(Active), Ignore);
            assert_eq!(c.handle(FirstFrame), Ignore);
        }
    }
}
