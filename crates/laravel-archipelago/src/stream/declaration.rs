use laravel::time::ExactDuration;

use crate::stream::{HandlerOptions, OnHandleFailure, Start};
use crate::wait::Backoff;

// a stream the service declares in its configuration file, with its transport and the options of its handlers:
// `archipelago.stream("shadows", Stream::driver("redis").tries(3))`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stream {
    pub(crate) driver: String,
    pub(crate) options: HandlerOptions,
    pub(crate) start: Option<Start>,
}

impl Stream {
    pub fn driver(name: impl Into<String>) -> Self {
        Self {
            driver: name.into(),
            options: HandlerOptions::default(),
            start: None,
        }
    }

    // where the service reads this stream from at its first stream:consume; EVENT_STREAM_CONSUMER_START otherwise
    #[must_use]
    pub fn start(mut self, start: Start) -> Self {
        self.start = Some(start);

        self
    }

    // tries before `on_failure` applies; with `block`, it tries until the handler succeeds
    #[must_use]
    pub fn tries(mut self, tries: u32) -> Self {
        self.options.tries = Some(tries.max(1));

        self
    }

    // the waits between two tries, such as `[10.seconds(), 1.minutes()]`; the last one repeats
    #[must_use]
    pub fn backoff(mut self, waits: impl IntoIterator<Item = impl Into<ExactDuration>>) -> Self {
        self.options.backoff = Some(Backoff::new(waits.into_iter().map(|wait| wait.into().into())));

        self
    }

    #[must_use]
    pub fn on_failure(mut self, rule: OnHandleFailure) -> Self {
        self.options.on_failure = Some(rule);

        self
    }
}
