use std::collections::{BTreeMap, BTreeSet};

use laravel::config::Section;
use laravel::time::ExactDuration;

#[cfg(feature = "database")]
use crate::shadow::{Keeper, Kept};
use crate::stream::{HandlerOptions, OnHandleFailure, Start, Stream};
use crate::wait::Backoff;

#[cfg(feature = "distributed-cache")]
pub use crate::cache::DistributedStore;

#[derive(Debug, Clone, Section)]
pub struct Archipelago {
    #[env("SERVICE_NAME", required)]
    pub name: String,
    #[env("RPC_DRIVER", default = "http")]
    pub rpc_driver: String,
    #[env("RPC_TIMEOUT", seconds, default = 2)]
    pub rpc_timeout: ExactDuration,
    #[env("RPC_BREAKER_FAILURE_COUNT", default = 0)]
    pub rpc_breaker_failure_count: u32,
    #[env("RPC_BREAKER_OPEN_TIME", seconds, default = 10)]
    pub rpc_breaker_open_time: ExactDuration,
    // the Ed25519 key this service signs its calls with; only a service that sends calls needs it
    #[env("RPC_SIGN_KEY")]
    pub rpc_sign_key: Option<String>,
    // how far a call's signed time may be from the receiver's clock, either way
    #[env("RPC_TIMESTAMP_TOLERANCE", seconds, default = 30)]
    pub rpc_timestamp_tolerance: ExactDuration,
    #[env("EVENT_STREAM_TRANSPORT_DRIVER", default = "redis")]
    pub transport_driver: String,
    #[env("EVENT_STREAM_CONSUMER_WAIT_TIME", seconds, default = 5)]
    pub consumer_wait_time: ExactDuration,
    #[env("EVENT_STREAM_CONSUMER_PULL_SIZE", default = 50)]
    pub consumer_pull_size: u32,
    #[env("EVENT_STREAM_CONSUMER_TAKEOVER_TIME", seconds, default = 60)]
    pub consumer_takeover_time: ExactDuration,
    // how often a process tells its transport it still holds what it took; shorter than the takeover time
    #[env("EVENT_STREAM_CONSUMER_HEARTBEAT_TIME", seconds, default = 20)]
    pub consumer_heartbeat_time: ExactDuration,
    #[env("EVENT_STREAM_CONSUMER_SINGLE_ACTIVE", default = false)]
    pub consumer_single_active: bool,
    #[env("EVENT_STREAM_CONSUMER_START", default = Start::All)]
    pub consumer_start: Start,
    // how long HandleOnce remembers a handled event, so that it isn't handled again: 7 days
    #[env("EVENT_STREAM_CONSUMER_HANDLED_KEEP_TIME", seconds, default = 604_800)]
    pub consumer_handled_keep_time: ExactDuration,
    #[env("EVENT_STREAM_CONSUMER_ON_FAILURE", default = OnHandleFailure::Block)]
    pub consumer_on_failure: OnHandleFailure,
    #[env("EVENT_STREAM_CONSUMER_BACKOFF_TIMES", default = Backoff::default())]
    pub consumer_backoff_times: Backoff,
    // `direct` comes with the core; `inbox` with laravel-archipelago-stream-consumer-inbox
    #[env("EVENT_STREAM_CONSUMER_DRIVER", default = "direct")]
    pub consumer_driver: String,
    // `outbox`, the default, comes with laravel-archipelago-stream-publisher-outbox: forgotten, the service
    // doesn't start, rather than lose its events
    #[env("EVENT_STREAM_PUBLISHER_DRIVER", default = "outbox")]
    pub publisher_driver: String,
    // the Laravel Rust disk of `stream:export` and `stream:import`; empty for FILESYSTEM_DISK's
    #[env("EVENT_STREAM_ARCHIVE_DISK")]
    pub archive_disk: String,
    // how many rows of a source `shadows:announce`, or the answer to `shadows:want`, reads at a time
    #[cfg(feature = "database")]
    #[env("SHADOW_ANNOUNCE_SIZE", default = 100)]
    pub shadow_announce_size: u32,
    handler_crates: BTreeSet<String>,
    streams: BTreeMap<String, Stream>,
    callers: BTreeMap<String, String>,
    #[cfg(feature = "database")]
    kept: Vec<Kept>,
}

impl Archipelago {
    // a service allowed to call this one, with its verifying key: its RPC_SIGN_KEY's public half, as
    // `rpc:keys` prints it
    pub fn caller(&mut self, name: impl Into<String>, key: impl Into<String>) -> &mut Self {
        self.callers.insert(name.into(), key.into());

        self
    }

    pub(crate) fn caller_key(&self, name: &str) -> Option<&str> {
        self.callers.get(name).map(String::as_str)
    }

    pub(crate) fn callers(&self) -> impl Iterator<Item = (&str, &str)> {
        self.callers.iter().map(|(name, key)| (name.as_str(), key.as_str()))
    }

    pub fn has_callers(&self) -> bool {
        !self.callers.is_empty()
    }

    // the callers this service's #[answers] functions name but `caller` gave no key: each would get a 403
    pub fn callers_without_key(&self) -> Vec<&'static str> {
        crate::rpc::answers::named_callers(&self.name)
            .into_iter()
            .filter(|caller| !self.callers.contains_key(*caller))
            .collect()
    }

    // a copy of another service's rows this service keeps: `keep::<UserShadow>()` keeps all of it; a keeper of
    // the service's own, such as `keep::<MailableUsers>()`, redefines what it keeps
    #[cfg(feature = "database")]
    pub fn keep<K: Keeper>(&mut self) -> &mut Self {
        self.kept.push(Kept::of::<K>());

        self
    }

    #[cfg(feature = "database")]
    pub(crate) fn kept(&self) -> &[Kept] {
        &self.kept
    }

    // a stream besides `default`, or `default` with another driver or other failure options
    pub fn stream(&mut self, name: impl Into<String>, stream: Stream) -> &mut Self {
        self.streams.insert(name.into(), stream);

        self
    }

    // the options a handler of this stream takes when its own marks leave them unset: the stream's declaration,
    // then EVENT_STREAM_CONSUMER_ON_FAILURE and EVENT_STREAM_CONSUMER_BACKOFF_TIMES
    pub(crate) fn handler_options(&self, stream: &str) -> HandlerOptions {
        let service = HandlerOptions {
            tries: None,
            backoff: Some(self.consumer_backoff_times.clone()),
            on_failure: Some(self.consumer_on_failure),
        };

        match self.streams.get(stream) {
            Some(declared) => declared.options.clone().or(&service),
            None => service,
        }
    }

    // where the service reads this stream from at its first stream:consume: the stream's declaration, then
    // EVENT_STREAM_CONSUMER_START
    pub fn start_of(&self, stream: &str) -> Start {
        self.streams.get(stream).and_then(|declared| declared.start).unwrap_or(self.consumer_start)
    }

    pub(crate) fn declared_streams(&self) -> impl Iterator<Item = (&str, &Stream)> {
        self.streams.iter().map(|(name, stream)| (name.as_str(), stream))
    }

    // `default` exists without a declaration; any other stream must be declared, by the service that sends on it
    // as by those that read it
    pub(crate) fn stream_driver(&self, name: &str) -> laravel::Result<&str> {
        match self.streams.get(name) {
            Some(stream) => Ok(&stream.driver),
            None if name == "default" => Ok(&self.transport_driver),
            None => Err(laravel::Error::msg(format!(
                "the `{name}` stream isn't declared: add `archipelago.stream(\"{name}\", Stream::driver(…))` to \
                 src/config/archipelago.rs"
            ))),
        }
    }

    // a library whose #[stream_handler] functions this service runs, besides those of its own `app` crate
    pub fn discover(&mut self, crate_name: impl Into<String>) -> &mut Self {
        self.handler_crates.insert(crate_name.into());

        self
    }

    // the package's own handlers, such as the one that writes the copies, run in every service
    pub(crate) fn runs_handlers_of(&self, crate_name: &str) -> bool {
        crate_name == "app" || crate_name == env!("CARGO_CRATE_NAME") || self.handler_crates.contains(crate_name)
    }
}
