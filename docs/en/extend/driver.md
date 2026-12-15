# Writing a driver

By the end of this page, you know what to implement to carry calls or events by another means than the
provided ones, and what your driver must guarantee.

A transport driver is a library that carries calls or events by another means than the provided ones.
A call transport carries the request to the called service and brings its answer back. An event
transport publishes the events and delivers them separately to each service that reads them. Each
driver implements the interface described below, then declares itself under a name the configuration
can choose.

The event transport doesn't choose when to publish nor how to handle a failure: these decisions belong
respectively to the publisher, the component in charge of sending, and to the consumer, the component
in charge of receiving and running the handling. A NATS transport can thus reuse `outbox` stored
sending without rewriting the resumption of interrupted publications.

## Declaring a driver

A driver is declared in its library with a macro of the package, with three values:

| Value | Type | Role |
|---|---|---|
| `name` | `&'static str` | the name the service writes in its `.env` |
| `enabled` | `fn(&Config) -> bool` | says whether the service registered the library's provider: the simplest is to check whether the library's settings section exists |
| `make` | `fn(Container) -> impl Future<Output = laravel::Result<T>>` | builds the driver `T`, on first use |

| Macro | `T` implements | Chosen by |
|---|---|---|
| `rpc_transport!` | `RpcTransport` | `RPC_DRIVER` |
| `stream_transport!` | `StreamTransport` | `EVENT_STREAM_TRANSPORT_DRIVER`, or `Stream::driver("name")` for one stream |
| `stream_publisher!` | `Publisher` | `EVENT_STREAM_PUBLISHER_DRIVER` |
| `stream_consumer!` | `Consumer` | `EVENT_STREAM_CONSUMER_DRIVER` |

The NATS library of the complete example, further down, declares its event transport this way:

```rust
// laravel-archipelago-stream-transport-nats/src/lib.rs
mod config;
mod transport;

pub use config::NatsStream;
pub use transport::NatsStreamTransport;

use laravel::config::{Config, Env};
use laravel::container::Container;
use laravel::foundation::ServiceProvider;

pub struct NatsStreamServiceProvider;

impl ServiceProvider for NatsStreamServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }
}

archipelago::stream_transport! {
    name: "nats",
    enabled: |config: &Config| config.get::<NatsStream>().is_some(),
    make: |app: Container| async move {
        let nats = app.config().section::<NatsStream>();

        NatsStreamTransport::connect(&nats.url, &nats.stream, &nats.subject).await
    },
}
```

The service that wants this driver adds the library's provider, then chooses the name:

```rust
providers.add(NatsStreamServiceProvider);
```

```ini
EVENT_STREAM_TRANSPORT_DRIVER=nats
```

At startup, a name that no registered provider declares stops the service:
"EVENT_STREAM_TRANSPORT_DRIVER is `nats`, which isn't a registered stream transport".

## Calls

### The call transport

```rust
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Call {
    pub service: String,
    pub message: String,
    pub version: u32,
    pub payload: serde_json::Value,
    pub headers: std::collections::BTreeMap<String, String>,
}

pub trait RpcTransport: Send + Sync + 'static {
    async fn invoke(&self, call: &Call) -> laravel::Result<Option<serde_json::Value>>;
}
```

A call transport has two sides: sending at the caller and receiving at the called service. For a
`Grants` request sent to `iam`, which asks for a user's permissions, the path is the following:

```
caller                      chosen transport                 iam
    │                              │                           │
    │  rpc::send(Grants) ─────────►│                           │
    │                              │  request for iam ────────►│
    │                              │                           │  rpc::answer(call, caller) runs
    │                              │                           │  the answer function
    │                              │◄─────────── JSON answer ──┤
    │◄────────── permissions ──────┤                           │
```

The package prepares a `Call`, the complete request with the recipient, the message's name, its
version, its contents and its headers. Your `invoke` method must carry this request and wait for the
answer. With HTTP, the `RpcHttp::service` configuration binds `iam` to a server address. In the NATS
example below, `invoke` sends the request on the `iam.rpc.1.grants` subject; a subject is the name NATS
addresses messages to.

At `iam`, your library must provide the code that listens for requests, authenticates the caller and
recovers the sent `Call`. The core function `rpc::answer(call, caller)` then chooses the function annotated
`#[answers]`, in charge of answering the message. Your receiving code returns the result to `invoke`,
which gives the JSON answer back to the caller. In the NATS example, the `nats:listen` command does this
receiving; selecting NATS at the caller doesn't start this command at `iam`.

To make your transport selectable, call the `archipelago::rpc_transport!` macro in your
library. The macro binds a name, for example `nats`, to the function that builds your transport and to
the check that its library was enabled in the application. The `RPC_DRIVER=nats` setting then asks the
core to use this implementation for calls. The section [Declaring a driver](#declaring-a-driver)
details the three arguments.

The headers of a call, like those of an envelope, must arrive as they are: the package puts the
request's trace in them, which the called service picks up.

## Events

### The event transport

```rust
// Serialized as JSON using the documented wire format.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Envelope {
    pub id: String,
    pub emitter: String,
    pub name: String,
    pub payload: serde_json::Value,
    pub headers: std::collections::BTreeMap<String, String>,
    // UTC timestamp with six fractional digits: 2026-12-02T09:14:03.512000Z.
    pub emitted_at: laravel::time::Timestamp,
    pub recipients: Vec<String>,
    pub stream: String,
    pub version: u32,
}

// One position per successful send, followed by the error that stopped publication.
#[derive(Default)]
pub struct Published {
    pub positions: Vec<Option<String>>,
    pub error: Option<laravel::Error>,
}

// A delivered event held by this process until acknowledged or released.
pub struct Pulled {
    pub stream: String,
    // Position assigned by the broker; the entry ID for Redis.
    pub position: String,
    // Absent if the broker removed the event while it was reserved.
    pub envelope: Option<Envelope>,
    // Set for a failed-handler retry; only that handler runs again.
    pub retry: Option<Failure>,
}

// Still held by this process, or taken over after the reservation expired.
pub enum Hold {
    Held,
    Lost,
}

pub trait StreamTransport: Send + Sync + 'static {
    async fn publish(&self, envelopes: &[Envelope]) -> Published;
    async fn pull(&self, reader: &Reader) -> laravel::Result<Vec<Pulled>>;
    async fn renew(&self, reader: &Reader, pulled: &[Pulled]) -> laravel::Result<Vec<Hold>>;
    async fn acknowledge(&self, reader: &Reader, pulled: &Pulled) -> laravel::Result<Hold>;
    async fn release(&self, reader: &Reader, pulled: &Pulled) -> laravel::Result<Hold>;
}
```

The consumer calls the transport to read events, renew their reservation and confirm their receipt.
The consumer chooses when to run `send_welcome` and how to react to a failure. The transport applies
the requested operations with the means of its server, Redis or another system:

```
direct consumer                    send_welcome                    your transport
      │                                  │                                │
      │  pull(reader) ───────────────────────────────────────────────────►│  the next events,
      │◄────────────────────────────────────────────────────────── Ada ───┤  held for this process
      │  send_welcome(Ada) ─────────────►│                                │
      │                                  │                                │
      │  during the handler, every reader.heartbeat_time():               │
      │  renew(reader, [Ada]) ───────────────────────────────────────────►│
      │                                  │                                │
      │  acknowledge(reader, Ada) ───────────────────────────────────────►│  Ada won't come back
```

| Method | What it must do |
|---|---|
| `publish` | send a stream's envelopes in order, up to the first refusal |
| `pull` | give the next batch of events reserved for this process |
| `renew` | tell the server again that this process still holds these events; `Lost` for an event another one took over, without ever taking it back |
| `acknowledge` | confirm: the event no longer comes back; `Lost` if it no longer belonged to this process, without confirming anything |
| `release` | give back: the event comes back on the next `pull` |

`publish` sends each complete envelope as JSON, with its contents and headers, into the stream named by
its `stream` field. Sending stops at the first failure: Ada's signup event must not overtake the event
that updates Ada's copy if that update wasn't sent.

Your `publish` method returns a `Published` result. The `positions` list of this result tells which
events were sent successfully, in the same order as the received batch. A position is the identifier
the message server gives an event in the stream.

For each event sent, your transport adds to `positions` the identifier returned by the server. If the
server returns no identifier, your transport adds `None`: this item still counts as a successful send.
At the first failure, your transport fills in `error` and stops sending the batch.

The `outbox` publisher counts the items of `positions` to remove the sent publications from its
database. This list must therefore hold exactly one item per successful send, even when the server
gives no identifier.

The consumer calls `pull` to get the events to handle. The `reader` parameter gives the recipient
application, the process that reads, and the requested stream. Your method must reserve the returned
events for this process: another process of the same application must not handle these events during
this reservation.

Reading must take back the unconfirmed events before delivering new ones: first those already reserved
for this process, then those left by a process whose reservation expired. The
`reader.takeover_time()` delay decides when this takeover becomes possible. The method must also give
the events put back by `retry_failure` for this application; their `retry` field names the function to
run again, without replaying the other handling functions.

The number of returned events must respect `reader.pull_size()`. When no event is available, wait at
most `reader.wait_time()` before returning an empty batch: the consumer can then check its stop request
before asking for events again.

Each process reads under `reader.name()`, and each service keeps its own position under
`reader.service()`. A wait of the driver goes through `reader.pause(duration)`, which stops as soon as
`stream:consume` must stop. A background job of the driver, such as extending a lock, stops when
`reader.liveness().is_alive()` turns false: the process no longer reads.

The driver is declared with `archipelago::stream_transport!`, in its library, and a service
chooses it with `EVENT_STREAM_TRANSPORT_DRIVER=name`, or for one stream, with `Stream::driver("name")`.
[Declaring a driver](#declaring-a-driver), at the top of this page, shows how to declare it.

After a failure of `send_welcome`, the consumer decides on new tries and on the course to follow: wait,
give up, or keep the failure for a retry. With `direct` receiving, the transport must provide the
storage and retry operations the consumer asks for.

#### The guarantees to hold

The package can't check them: it's up to your driver to hold them, or to say which ones it doesn't
hold.

- **An unconfirmed delivery can be taken back.** The transport keeps the event until the consumer
  confirms it. A process stopped before that confirmation must not make the event disappear. With
  `inbox`, the consumer confirms after storing the handling in the database; the confirmation therefore
  doesn't mean that every function has already succeeded.
- **The events of a stream arrive in the order they were announced.** Without it, "Ada signed up" can
  pass before "Ada's copy changes": the copy is still empty, and the mail doesn't go out.
- **Each service reads all the events of the stream, at its own pace, without taking any from the
  other services.** A user change announcement must be able to update the copies of `notifications`
  and of `analytics`. One application reading this announcement must not take it away from the other.
- **What the package adds to an event arrives unchanged.** The package puts in it, among other things,
  what is needed to follow a request from one service to another. Without it, your tracing tool shows
  Ada's signup at `iam`, but not what it triggered at `notifications` and `analytics`.

Your driver's page also says what its server does when several instances of the same service read the
stream.

#### The optional capabilities

These are `StreamTransport` methods that have a default body: a driver only writes them if it can hold
them.

```rust
pub enum Position {
    At(laravel::time::Timestamp),
    Entry(String),
}

pub struct StreamStatus {
    pub lag: Option<u64>,
    pub pending: u64,
    pub oldest_tries: Option<u64>,
}

// Stored by the transport until retried or forgotten.
pub struct Failure {
    pub envelope: Envelope,
    pub handler_name: String,
    pub last_error: String,
    pub failure_count: u32,
    pub first_failed_at: laravel::time::Timestamp,
    pub last_failed_at: laravel::time::Timestamp,
}

// Methods on StreamTransport.
async fn leave(&self, reader: &Reader) -> laravel::Result<()>;
fn keeps_a_single_reader(&self) -> bool;
fn starts(&self) -> &'static [Start];
async fn skip_oldest(&self, service: &str, stream: &str) -> laravel::Result<Option<Envelope>>;
async fn skip_until(&self, service: &str, stream: &str, until: Position) -> laravel::Result<u64>;
async fn status(&self, service: &str, stream: &str) -> laravel::Result<Option<StreamStatus>>;
async fn record_failure(&self, service: &str, failure: &Failure) -> laravel::Result<()>;
async fn failures(&self, service: &str, stream: &str) -> laravel::Result<Vec<Failure>>;
async fn forget_failure(&self, service: &str, failure: &Failure) -> laravel::Result<bool>;
async fn retry_failure(&self, service: &str, failure: &Failure) -> laravel::Result<bool>;
fn read(&self, stream: &str, range: Range) -> BoxStream<'static, laravel::Result<Pulled>>;
async fn prune(&self, stream: &str, until: &Position) -> laravel::Result<u64>;
async fn clear(&self, stream: &str) -> laravel::Result<u64>;
async fn was_handled(&self, service: &str, envelope: &Envelope, handler: &str) -> laravel::Result<bool>;
async fn record_handled(&self, service: &str, envelope: &Envelope, handler: &str, ttl: Duration) -> laravel::Result<()>;
```

| Method | Enables | Without it |
|---|---|---|
| `leave` | a clean stop of `stream:consume` | what the process held waits for the takeover delay |
| `keeps_a_single_reader` | `EVENT_STREAM_CONSUMER_SINGLE_ACTIVE=true` | `stream:consume` refuses to read |
| `starts` | `EVENT_STREAM_CONSUMER_START=new`, or a stream declared with `.start(Start::New)` | `stream:consume` refuses to read |
| `skip_oldest`, `skip_until` | `stream:skip` | the command fails |
| `status` | `stream:monitor` | the service's lag shows as unknown |
| `record_failure`, `failures`, `forget_failure`, `retry_failure` | `defer` with `direct`, and the failure commands | a `defer` failure isn't kept: the event comes back, as with `block` |
| `was_handled`, `record_handled` | the `HandleOnce` interceptor | the handler fails on every delivery |
| `read` | `stream:replay`, `stream:export` | the command fails |
| `prune` | `stream:prune`, `stream:export --prune` | the command fails |
| `clear` | `stream:clear` | the command fails |

With `direct` receiving, the consumer is the component that runs the handling functions. When a
function uses up its tries with the `defer` rule, the consumer builds a `Failure`: the complete event,
the function's name, the error, the failure count, and the dates. The consumer then calls your
`record_failure` method to keep this data before confirming the event's receipt. Your transport doesn't
have to detect the handling error.

Your `record_failure` method must tell failures apart by service, event and function. If the same
handling fails again, the method increases the count and updates the error. The Redis transport writes
this data in Redis; another driver must provide the matching storage to allow `defer` with `direct`
receiving.

The `stream:retry-failures` command calls the consumer, which calls your `retry_failure` method. This
method removes the kept failure and prepares its reading by `pull`, with the `retry` field holding the
`Failure`. The consumer thus finds the function to run again, without running the other functions tied
to the event. If the failure was already retried or deleted, `retry_failure` answers `false`; two
simultaneous commands must not prepare two retries of the same failure.

Your `record_handled` method keeps the success of a function for the `ttl` duration, given by the
`HandleOnce` interceptor against double handling.

`read` with `range.acknowledged` and `prune` both stop before the first event that one of the services
reading the stream hasn't confirmed; `range.until` and `until` only make them stop earlier. The driver
compares the two limits itself: only it knows how to order its positions.

`read` returns events one by one. The driver asks its server for them as the server allows: with a
cursor if it has one, otherwise in batches whose size it sets itself, like the Redis driver with
`EVENT_STREAM_TRANSPORT_REDIS_READ_SIZE`. The reading command only keeps one event at a time.

A driver that answers `true` to `keeps_a_single_reader` reads alone when `reader.single_active()` is
true: the Redis driver takes a lock key, a RabbitMQ driver would take the server's "Single Active
Consumer" option. When it takes over, it takes back what the service had in progress before reading
new events.

A driver lists in `starts` where it can begin a new reader; `reader.start()` gives the one the service
asks for. The Redis driver answers `[Start::All, Start::New]`: it creates the read group at the first
event or after the last one. Without the method, a driver answers `[Start::All]`, as the memory driver
does.

The consumer calls `renew` every `reader.heartbeat_time()` during handling: this interval between two
extensions must be shorter than `reader.takeover_time()`, so that another process doesn't take over an
event still being handled.

### Publishers

A publisher decides how an emitted event leaves the service. It is declared the same way, with
`archipelago::stream_publisher!`, and `EVENT_STREAM_PUBLISHER_DRIVER=name` chooses it:

```rust
pub trait Publisher: Send + Sync + 'static {
    // Called by emit(), inside the caller's transaction when present.
    async fn emit(&self, envelope: Envelope) -> laravel::Result<()>;

    // For stream:monitor: pending publications, or None when not tracked.
    async fn waiting(&self) -> laravel::Result<Option<u64>> { Ok(None) }
}
```

| Publisher | Provided by | What it does |
|---|---|---|
| `outbox` | `laravel-archipelago-stream-publisher-outbox`, default | writes the outbox in the transaction and sends right after the commit; its `stream:publish` command resumes what a dead process left behind |
| `direct` | the core | sends after the commit, without an outbox |
| another | a library | for example an outbox read from the database log, like Debezium |

To send, a publisher calls `archipelago::stream::send(&envelopes)`, which goes through the
chosen transport and returns a `Published`. A publisher that sends later brings its own command, as
`outbox` brings `stream:publish`, and its tables through its own migrations. Its settings (pause, waits
between two tries) carry its name: `EVENT_STREAM_PUBLISHER_{NAME}_…`, like
`EVENT_STREAM_PUBLISHER_OUTBOX_SLEEP_TIME`.

### Consumers

A consumer decides how the service receives its events. It is declared with
`archipelago::stream_consumer!`, and `EVENT_STREAM_CONSUMER_DRIVER=name` chooses it. The core
keeps `stream:consume` and the names of the failure commands, and passes them to the chosen consumer:

```rust
pub trait Consumer: Send + Sync + 'static {
    // stream:consume: receive, handle and acknowledge until shutdown.
    async fn consume(&self, reader: &Reader) -> laravel::Result<()>;
    // stream:list-failures, newest first.
    async fn failed(&self, stream: &str) -> laravel::Result<Vec<Failure>>;
    // stream:retry-failures: retry only the failed handler; false if already removed.
    async fn retry(&self, failures: &[Failure]) -> laravel::Result<Vec<bool>>;
    // stream:forget-failure and stream:flush-failures
    async fn forget(&self, failures: &[Failure]) -> laravel::Result<u64>;
}
```

| Consumer | Provided by | What it does |
|---|---|---|
| `direct` | the core, default | handles each event as soon as it pulls it, then confirms it; its failures and the `HandleOnce` successes are kept by the transport |
| `inbox` | `laravel-archipelago-stream-consumer-inbox` | writes the event in its table on arrival, confirms it, handles it; the row turns to done in the handler's transaction |

A consumer runs the service's handlers through the `archipelago::stream::handling` module,
which `direct` and `inbox` both use:

| Function | What it returns |
|---|---|
| `handling::handlers(&envelope)` | the service's handlers for this event, none if it is meant for others |
| `handling::handler(&envelope, name)` | a handler by its name, for a retry |
| `handling::transport(stream)` | the stream's transport |
| `handling::receiving(&envelope, &work)` | the work, wrapped in the receiving interceptors |
| `handler.name()` | its name, for example `notifications::handlers::send_welcome` |
| `handler.options(&envelope)` | its `HandlerOptions`: its own, then the stream's, then the service's |
| `handler.run(&envelope)` | one try, wrapped in the service's interceptors then its own |

The consumer applies `tries`, `backoff` and `on_failure` itself: `HandlerOptions` gives
them already resolved by `tries()`, `backoff()` and `on_failure()`.

### Archives

The package has no archive driver: `stream:export` and `stream:import` write and read on a Laravel Rust
disk, the one named by `EVENT_STREAM_ARCHIVE_DISK` (the default disk when it is empty). Another
storage, such as S3, is one more Laravel Rust disk (`filesystem.md`).

## A complete example: NATS

[NATS](https://docs.nats.io/) is a message server, like Redis. The following example shows two
libraries to write to connect the applications to NATS: `laravel-archipelago-rpc-nats` carries calls
through NATS request-reply; `laravel-archipelago-stream-transport-nats` carries events through
JetStream, the part of NATS that keeps messages. A service takes one, the other, or both:
`notifications` can read its events on NATS and call `iam` over HTTP. The services don't change: only
their providers and their `.env` change.

```
calls:
  analytics                    NATS                          iam
      │                         │                             │
      │  Grants ───────────────►│  subject iam.rpc.1.grants ─►│  iam listens on this subject
      │◄────────────────────────┤◄────────────────── answer ──┤

events:
     iam                    JetStream, stream ARCHIPELAGO               notifications, analytics
      │                               │                                          │
      │  "Ada signed up", ───────────►│  the envelope's id is the message's id:  │
      │  subject archipelago.events   │  sent twice, kept once                   │
      │                               │                                          │
      │                               │  each service, through its durable ─────►│  its own position
      │                               │  consumer ("notifications", "analytics") │
      │                               │                                          │
      │                               │◄────────────────── handled: confirmed ───┤
      │                               │◄────────────────── released: put back ───┤
      │                               │  one unconfirmed message at a time       │
```

Both rely on [`async-nats`](https://docs.rs/async-nats), the official NATS client for Rust, which runs
on Tokio like Laravel Rust.

### Calls: `laravel-archipelago-rpc-nats`

The caller sends a NATS request. The called service listens on its subjects in a process started next
to its server, like the event reader: `./iam nats:listen`. Like `laravel-archipelago-rpc-http`, the
library takes the service's name from the `Archipelago` section.

```toml
# laravel-archipelago-rpc-nats/Cargo.toml
[package]
name = "laravel-archipelago-rpc-nats"
version = "0.1.0"
edition = "2024"

[lib]
name = "archipelago_rpc_nats"

[dependencies]
laravel-rust = { version = "0.1", default-features = false }
laravel-archipelago = "0.5"
async-nats = "0.53"
futures = "0.3"
serde = { version = "1", features = ["derive"] }
serde_json = "1"
```

```rust
// laravel-archipelago-rpc-nats/src/lib.rs
mod config;
mod listen_command;
mod transport;

pub use config::RpcNats;
pub use transport::{NatsTransport, listen};

use laravel::config::{Config, Env};
use laravel::container::{Container, Registrar};
use laravel::foundation::ServiceProvider;

pub struct RpcNatsServiceProvider;

impl ServiceProvider for RpcNatsServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        // Register the nats:listen command.
        app.discover(env!("CARGO_CRATE_NAME"));
    }
}

// RPC_DRIVER=nats selects this driver when its provider registers
// the RpcNats configuration section.
archipelago::rpc_transport! {
    name: "nats",
    enabled: |config: &Config| config.get::<RpcNats>().is_some(),
    make: |app: Container| async move { NatsTransport::connect(&app.config().section::<RpcNats>().url).await },
}
```

```rust
// laravel-archipelago-rpc-nats/src/config.rs
use laravel::config::Section;

#[derive(Clone, Section)]
pub struct RpcNats {
    #[env("RPC_NATS_URL", default = "nats://127.0.0.1:4222")]
    pub url: String,
}
```

```rust
// laravel-archipelago-rpc-nats/src/transport.rs
use futures::StreamExt;
use archipelago::rpc::auth::{Signature, Signed};
use archipelago::rpc::{self, Call, RpcTransport};
use serde::{Deserialize, Serialize};
use serde_json::Value;

// A call on the wire: the call as JSON, with its headers, and its signature, which covers the subject too.
#[derive(Serialize, Deserialize)]
struct Request {
    caller: String,
    timestamp: String,
    signature: String,
    call: String,
}

// Wire reply: iam's answer or an error.
#[derive(Serialize, Deserialize)]
enum Reply {
    Answer(Option<Value>),
    Failure(String),
}

pub struct NatsTransport {
    client: async_nats::Client,
}

impl NatsTransport {
    pub async fn connect(url: &str) -> laravel::Result<Self> {
        Ok(Self {
            client: async_nats::connect(url).await?,
        })
    }
}

fn subject(service: &str, version: u32, message: &str) -> String {
    format!("{service}.rpc.{version}.{message}")
}

// what a call's signature covers on NATS: its subject and the call, whose JSON carries the headers
fn signed<'a>(subject: &'a str, call: &'a str) -> Signed<'a> {
    Signed {
        route: subject,
        body: call,
        context: "",
    }
}

impl RpcTransport for NatsTransport {
    async fn invoke(&self, call: &Call) -> laravel::Result<Option<Value>> {
        let subject = subject(&call.service, call.version, &call.message);
        let json = serde_json::to_string(call)?;
        // signed by this service with its RPC_SIGN_KEY
        let signature = Signature::of(&signed(&subject, &json))?;
        let request = Request {
            caller: signature.caller,
            timestamp: signature.timestamp,
            signature: signature.value,
            call: json,
        };
        let response = self.client.request(subject, serde_json::to_vec(&request)?.into()).await?;

        match serde_json::from_slice(&response.payload)? {
            Reply::Answer(answer) => Ok(answer),
            Reply::Failure(message) => Err(laravel::Error::msg(message)),
        }
    }
}

// Receiver started with ./iam nats:listen.
pub async fn listen(url: &str, service: &str) -> laravel::Result<()> {
    let client = async_nats::connect(url).await?;
    // Each request goes to one of iam's listening processes.
    let mut requests = client
        .queue_subscribe(format!("{service}.rpc.>"), service.to_owned())
        .await?;

    while let Some(request) = requests.next().await {
        let Some(reply) = request.reply.clone() else {
            continue;
        };

        // Reply with an error without stopping the listener.
        let answer = match answer(&request.subject, &request.payload).await {
            Ok(answer) => Reply::Answer(answer),
            Err(error) => Reply::Failure(error.to_string()),
        };

        client.publish(reply, serde_json::to_vec(&answer)?.into()).await?;
    }

    Ok(())
}

// the answer, once the caller's signature checks out for the subject the call came on
async fn answer(subject: &str, payload: &[u8]) -> laravel::Result<Option<Value>> {
    let request: Request = serde_json::from_slice(payload).map_err(|error| laravel::abort_with(400, error.to_string()))?;
    let signature = Signature {
        caller: request.caller,
        timestamp: request.timestamp,
        value: request.signature,
    };
    let caller = signature.verify(&signed(subject, &request.call))?;
    let call: Call = serde_json::from_str(&request.call).map_err(|error| laravel::abort_with(400, error.to_string()))?;

    rpc::answer(call, caller).await
}
```

```rust
// laravel-archipelago-rpc-nats/src/listen_command.rs
use laravel::config::Section;
use laravel::console::{Console, command};
use archipelago::config::Archipelago;

use crate::{RpcNats, listen};

/// Answer calls received through NATS.
#[command("nats:listen")]
pub async fn nats_listen(
    console: &mut Console,
    archipelago: Section<Archipelago>,
    nats: Section<RpcNats>,
) -> laravel::Result<()> {
    console.line(format!("{} answers its calls on {}", archipelago.name, nats.url));

    listen(&nats.url, &archipelago.name).await
}
```

### Events: `laravel-archipelago-stream-transport-nats`

```toml
# laravel-archipelago-stream-transport-nats/Cargo.toml
[package]
name = "laravel-archipelago-stream-transport-nats"
version = "0.1.0"
edition = "2024"

[lib]
name = "archipelago_stream_transport_nats"

[dependencies]
laravel-rust = { version = "0.1", default-features = false }
laravel-archipelago = "0.5"
async-nats = "0.53"
futures = "0.3"
serde_json = "1"
```

The `src/lib.rs` file is the one of [Declaring a driver](#declaring-a-driver).

```rust
// laravel-archipelago-stream-transport-nats/src/config.rs
use laravel::config::Section;

#[derive(Clone, Section)]
pub struct NatsStream {
    #[env("EVENT_STREAM_TRANSPORT_NATS_URL", default = "nats://127.0.0.1:4222")]
    pub url: String,
    // The JetStream stream that stores events.
    #[env("EVENT_STREAM_TRANSPORT_NATS_STREAM", default = "ARCHIPELAGO")]
    pub stream: String,
    #[env("EVENT_STREAM_TRANSPORT_NATS_SUBJECT", default = "archipelago.events")]
    pub subject: String,
}
```

`notifications` and `analytics` must each receive the announcement that updates their copy of Ada. The
transport therefore creates at NATS one remembered read per application name, called a *durable
consumer*: `notifications`'s confirmations don't move `analytics`'s read forward, and a restart finds
the read already created.

In the code below, `max_ack_pending` is the NATS limit on the number of events delivered without
confirmation. The value set to one stops NATS from delivering the next event before the previous one
is confirmed. This limit applies to delivery; with `inbox`, the confirmation comes after storing in the
database, before the handling functions run.

The code keeps each `Message`, the object delivered by the NATS library, until it is confirmed or put
back. When the Archipelago consumer asks to extend the reservation during `send_welcome`, the transport
must find this object to send the extension to NATS. The
[NATS documentation](https://docs.nats.io/learn/jetstream/pull-consumers) describes this reading by
successive message requests.

This confirmation concerns the delivery of the event, not the success of each handling function. With
the `inbox` consumer, Archipelago keeps in `notifications`'s database one row per event and per
function; an error of `send_welcome` can then be retried without asking NATS to manage the functions'
failures. The transport below provides sending, reading, extending, confirming and putting back; the
storage of the handling belongs to the `inbox` consumer.

| Operation | At NATS JetStream |
|---|---|
| `pull` | `fetch` of the service's durable consumer |
| `renew` | `ack_with(AckKind::Progress)` |
| `acknowledge` | `ack` |
| `release` | `ack_with(AckKind::Nak(None))` |

```rust
// laravel-archipelago-stream-transport-nats/src/transport.rs
use std::collections::HashMap;
use std::sync::Mutex;

use async_nats::jetstream::consumer::{AckPolicy, DeliverPolicy, pull};
use async_nats::jetstream::message::PublishMessage;
use async_nats::jetstream::{self, AckKind, Message, stream};
use futures::StreamExt;
use archipelago::stream::{Envelope, Hold, Published, Pulled, Reader, Start, StreamTransport};

pub struct NatsStreamTransport {
    jetstream: jetstream::Context,
    stream: String,
    subject: String,
    // Messages held by this application, indexed by stream sequence.
    held: Mutex<HashMap<String, Message>>,
}

impl NatsStreamTransport {
    pub async fn connect(url: &str, stream: &str, subject: &str) -> laravel::Result<Self> {
        let jetstream = jetstream::new(async_nats::connect(url).await?);

        jetstream
            .get_or_create_stream(stream::Config {
                name: stream.to_owned(),
                subjects: vec![subject.to_owned()],
                ..Default::default()
            })
            .await?;

        Ok(Self {
            jetstream,
            stream: stream.to_owned(),
            subject: subject.to_owned(),
            held: Mutex::default(),
        })
    }

    fn take(&self, pulled: &Pulled) -> Option<Message> {
        self.held.lock().expect("held").remove(&pulled.position)
    }
}

impl NatsStreamTransport {
    async fn publish_one(&self, envelope: &Envelope) -> laravel::Result<Option<String>> {
        let message = PublishMessage::build()
            .payload(serde_json::to_vec(envelope)?.into())
            .message_id(envelope.id.clone());

        // The second await confirms storage and returns the stream sequence.
        let ack = self.jetstream.send_publish(self.subject.clone(), message).await?.await?;

        Ok(Some(ack.sequence.to_string()))
    }
}

impl StreamTransport for NatsStreamTransport {
    // Send in order and stop at the first failure.
    async fn publish(&self, envelopes: &[Envelope]) -> Published {
        let mut published = Published::default();
        for envelope in envelopes {
            match self.publish_one(envelope).await {
                Ok(position) => published.positions.push(position),
                Err(error) => {
                    published.error = Some(error);
                    break;
                }
            }
        }

        published
    }

    async fn pull(&self, reader: &Reader) -> laravel::Result<Vec<Pulled>> {
        let stream = self.jetstream.get_stream(&self.stream).await?;
        let durable = stream
            .get_or_create_consumer(
                reader.service(),
                pull::Config {
                    durable_name: Some(reader.service().to_owned()),
                    ack_policy: AckPolicy::Explicit,
                    // EVENT_STREAM_CONSUMER_START, read by NATS when it creates the consumer.
                    deliver_policy: match reader.start() {
                        Start::All => DeliverPolicy::All,
                        Start::New => DeliverPolicy::New,
                    },
                    // An unacknowledged message becomes available after the takeover delay.
                    ack_wait: reader.takeover_time(),
                    max_ack_pending: 1,
                    ..Default::default()
                },
            )
            .await?;

        // Wait up to EVENT_STREAM_CONSUMER_WAIT_TIME for a message.
        let mut batch = durable
            .fetch()
            .max_messages(1)
            .expires(reader.wait_time())
            .messages()
            .await?;
        let mut pulled = Vec::new();
        while let Some(message) = batch.next().await {
            let message = message.map_err(nats)?;
            let position = message.info().map_err(nats)?.stream_sequence.to_string();
            let envelope: Envelope = serde_json::from_slice(&message.payload)?;
            self.held.lock().expect("held").insert(position.clone(), message);
            pulled.push(Pulled {
                stream: reader.stream().to_owned(),
                position,
                envelope: Some(envelope),
                retry: None,
            });
        }

        Ok(pulled)
    }

    async fn renew(&self, _reader: &Reader, pulled: &[Pulled]) -> laravel::Result<Vec<Hold>> {
        let mut holds = Vec::new();
        for event in pulled {
            let message = self.held.lock().expect("held").get(&event.position).cloned();
            holds.push(match message {
                Some(message) => {
                    message.ack_with(AckKind::Progress).await.map_err(nats)?;
                    Hold::Held
                }
                None => Hold::Lost,
            });
        }

        Ok(holds)
    }

    async fn acknowledge(&self, _reader: &Reader, pulled: &Pulled) -> laravel::Result<Hold> {
        let Some(message) = self.take(pulled) else {
            return Ok(Hold::Lost);
        };
        message.ack().await.map_err(nats)?;

        Ok(Hold::Held)
    }

    async fn release(&self, _reader: &Reader, pulled: &Pulled) -> laravel::Result<Hold> {
        let Some(message) = self.take(pulled) else {
            return Ok(Hold::Lost);
        };
        message.ack_with(AckKind::Nak(None)).await.map_err(nats)?;

        Ok(Hold::Held)
    }
}

// async-nats gives some errors boxed, which `?` can't turn into a laravel::Error
fn nats(error: Box<dyn std::error::Error + Send + Sync>) -> laravel::Error {
    laravel::Error::msg(error.to_string())
}
```

### In a service

`iam` takes both libraries:

```rust
// services/iam/src/app.rs, using NATS instead of HTTP and Redis
use common::foundation::FoundationServiceProvider;
use laravel::Application;
use laravel::foundation::ApplicationBuilder;
use archipelago::ArchipelagoServiceProvider;
use archipelago_rpc_nats::RpcNatsServiceProvider;
use archipelago_stream_transport_nats::NatsStreamServiceProvider;

use crate::config::archipelago::archipelago;

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_config(archipelago)
        .with_providers(|providers| {
            providers.add(ArchipelagoServiceProvider);
            providers.add(NatsStreamServiceProvider);
            providers.add(RpcNatsServiceProvider);
            providers.add(FoundationServiceProvider);
        })
}
```

```ini
# services/iam/.env
EVENT_STREAM_TRANSPORT_DRIVER=nats
RPC_DRIVER=nats
EVENT_STREAM_TRANSPORT_NATS_URL=nats://nats.svc:4222
RPC_NATS_URL=nats://nats.svc:4222
```

The signature doesn't depend on the transport: `analytics` still signs with its `RPC_SIGN_KEY`, and
`iam` keeps in its configuration file its verifying key, `RPC_ANALYTICS_VERIFY_KEY`, and the list of
`#[answers(callers = [...])]`. Moving from HTTP to NATS changes neither the keys nor the callers
allowed.

How these two drivers hold each guarantee:

- **Each service reads all the events.** NATS keeps for each service, under its name, where it is in
  its reading.
- **An unconfirmed delivery comes back.** NATS gives back an event whose delivery wasn't confirmed.
  With `inbox`, Archipelago confirms after storing in the database; retrying a failed function then
  uses this storage.
- **Deliveries move forward one at a time.** The example's `max_ack_pending` limit holds back the next
  delivery until the previous one is confirmed. With `inbox`, this confirmation doesn't mean that every
  handling function succeeded.
- **What the package adds arrives unchanged.** The event and the call travel whole, as JSON.

With NATS, calls still carry a per-service Ed25519 signature: a connection to the NATS server
does not prove to `iam` which caller sent a request. NATS subject permissions remain separate from
the permissions on `#[answers]`.
