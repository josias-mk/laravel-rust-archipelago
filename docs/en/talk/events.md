# Publishing and handling events

An event announces a fact that happened in a service. The other services react to it at their own
pace, without the announcing service knowing who listens: adding a service that reacts to a signup
requires no change at `iam`. To ask for something and wait for the answer, make [a call](/en/talk/calls)
instead.

The package provides the event, which the announcing service publishes in `common`; the announcement,
`.emit()`; the function that handles it, marked `#[stream_handler]`; sending kept in the database until
it leaves (`outbox`); and the command that reads the events, `stream:consume`.

On this page, `iam` announces Ada's signup, and `notifications` sends her a welcome mail:

```
iam                        stream                       notifications
 │                            │                               │
 │  one transaction:          │                               │
 │  writes Ada,               │                               │
 │  announces UserRegistered  │                               │
 │                            │                               │
 │  after the commit:         │                               │
 │  UserRegistered ──────────►│                               │
 │                            │  UserRegistered ─────────────►│  send_welcome
```

## Writing the event

An event is a structure that derives `Event` and carries `#[event]`. The announcing service publishes
it in `common`, so that the others can read it.

| Option | Required | Role | Without it |
|---|---|---|---|
| `name` | yes | the event's name on the stream | compile error |
| `version` | no | the contents' version, from 1 | `1` |
| `upcast` | no | the function that converts contents of an older version | no conversion |
| `stream` | no | the stream it goes out on | `default` |

```rust
use archipelago::stream::Event;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Event, Clone, Serialize, Deserialize)]
#[event(name = "iam.user.registered", version = 2, upcast = upcast)]
pub struct UserRegistered {
    pub user_id: i64,
}

// Version 1 named this field `id`.
fn upcast(from: u32, mut value: Value) -> Value {
    if from == 1
        && let Some(fields) = value.as_object_mut()
        && let Some(id) = fields.remove("id")
    {
        fields.insert("user_id".to_owned(), id);
    }

    value
}
```

`version` identifies the format of the event's contents: the expected fields and their meaning. Here,
version 1 uses `id` and version 2 uses `user_id`; both versions are encoded as JSON. The `upcast`
function converts the old contents before handling ([evolving an event](#evolving-an-event)).
`UserRegistered` only carries the user's identifier. To prepare the welcome mail, `send_welcome`
reads the name and address in the [copy of the users](/en/talk/copies). These values follow the
changes `iam` announces, instead of staying those of an old signup event.

With `outbox` sending, the default, the signup action writes the event in the database in the same
transaction as the user. The publisher starts sending after the commit; the resume command can find
an event that wasn't sent after the process stopped
([what the package guarantees](#what-the-package-guarantees)).

## Announcing

`.emit().await?` announces the event. In a transaction, it only leaves once the transaction commits,
and never if it is rolled back, as a Laravel Rust event waits for the commit before its `#[listener]`
functions. Outside a transaction, it leaves right away: what was written before `emit` already is.

At `iam`, the signup action writes Ada and announces `UserRegistered` in the same transaction:

```rust
use common::foundation::enums::Locale;
use common::iam::events::UserRegistered;
use laravel::context;
use laravel::db;
use laravel::model::create;
use archipelago::stream::Event;

use crate::http::handlers::auth::RegisterRequest;
use crate::models::User;

pub async fn register_user(request: &RegisterRequest) -> laravel::Result<User> {
    let name = request.name.as_str();
    let email = request.email.as_str();
    let password = request.password.as_str();
    // Set by set_locale when the request arrives.
    let locale = context::get::<Locale>("locale").unwrap_or_default();

    db::transaction(async |_tx| {
        let user = create!(User { name, email, password, locale }).await?;

        UserRegistered { user_id: user.id }.emit().await?;

        Ok(user)
    })
    .await
}
```

## Handling

A service handles an event with an async function marked `#[stream_handler]`. Its first parameter is
the event: the function is linked to the event by that type. The next parameters ask for services
(`Inject<T>`) or settings (`Section<T>`), like a Laravel Rust `#[listener]`. It returns
`laravel::Result<()>`.

| Option | Role | Without it |
|---|---|---|
| `name` | the name under which the package keeps its successes and failures | the function's path, such as `app::handlers::send_welcome::send_welcome` |
| `interceptors` | the interceptors added to this function only, such as `HandleOnce` | only the whole service's |
| `tries`, `backoff`, `on_failure` | the tries, the waits between them, the conduct after the last failure | the stream's, then the service's ([a failing handler](/en/talk/events#a-failing-handler)) |

The functions of the service's `app` library are found on their own; another library adds its own with
`config.section_mut::<Archipelago>().discover(env!("CARGO_CRATE_NAME"))` in the `config` function of
its provider.

At `notifications`, `send_welcome` reads Ada in its [copy of the users](/en/talk/copies) and sends her
the welcome mail. `HandleOnce` sets aside a second delivery of the same event
([what the package guarantees](#what-the-package-guarantees)):

```rust
use common::iam::events::UserRegistered;
use common::iam::shadows::UserShadow;
use laravel::model::create;
use laravel::{db, mail};
use archipelago::stream::{HandleOnce, stream_handler};

use crate::mail::Welcome;
use crate::models::{Notification, NotificationType};

// The table allows another row for Ada; HandleOnce filters repeated deliveries.
#[stream_handler(interceptors = [HandleOnce])]
pub async fn send_welcome(event: UserRegistered) -> laravel::Result<()> {
    let user = UserShadow::find_or_fail(event.user_id).await?;

    // The row and the queued mail commit together.
    db::transaction(async |_tx| {
        create!(Notification {
            user_id: user.id,
            r#type: NotificationType::Welcome,
        })
        .await?;

        // The queued mail is released only after the transaction commits.
        mail::to(&user.email)
            .queue(Welcome { name: user.name.clone(), locale: user.locale })
            .await?;

        Ok(())
    })
    .await
}
```

## The processes to run

Like `queue:work` for jobs, each service runs long commands, under a process manager:

| Command | When | Role |
|---|---|---|
| `stream:publish` | `outbox` sending | resumes publications after their reservation expires |
| `stream:consume` | if the service reads events | hands them to its handlers; `--stream=shadows` for a stream other than `default`, in a separate process |

```shell
# Development.
laravel stream:consume
# Production, using the service binary.
./analytics stream:consume
```

With Redis Streams, the transport uses one read group for `analytics` and another for
`notifications`. `analytics`'s consumer resumes at its group's position after a stop, without changing
`notifications`'s. Several `analytics` processes share the events of the same group. To keep the order
between these processes, the [single reader](/en/reference/stream-redis#one-reader-or-several) setting
reserves reading for one process at a time.

With `outbox` sending, the publisher of the signup process tries sending after the transaction
commits. If this process stops before sending, the event stays in the database with a reservation that
expires. `stream:publish` resumes the publications whose reservation expired. Without this command,
these publications stay shown as unsent by `stream:monitor`. A stop requested with Ctrl+C lets the
commands finish the current work, as `queue:work` finishes the current job.

## What the package guarantees

**Sending starts after the transaction commits.** The publisher takes charge of the events emitted by
the signup action. The `EVENT_STREAM_PUBLISHER_DRIVER` setting chooses this component: `outbox` keeps
the event in the database before sending; `direct` prepares the send in memory. If the transaction is
rolled back, neither publisher sends the event.

**`outbox` (default)** keeps the event in the same transaction as the user: that's the principle of
the transactional outbox. `emit()` adds the row to `event_stream_publications`. After the commit, the
publisher of the process that received the signup tries to send it to the transport. The row holds the
event and that process's reservation, with an expiry date. The publisher renews this reservation while
it tries. After the process stops and the reservation expires, `stream:publish` resumes the send.

```
iam                        iam's database                 transport             stream:publish
 │                             │                              │                        │
 │  transaction:               │                              │                        │
 │  Ada + outbox row ─────────►│  row held by iam             │                        │
 │                             │                              │                        │
 │  after the commit:          │                              │                        │
 │  sends Ada ───────────────────────────────────────────────►│                        │
 │                             │                              │                        │
 │  send succeeded:            │                              │                        │
 │  removes the row ──────────►│                              │                        │
 │                             │                              │                        │
 │  send failed: iam keeps the row, tries again and extends its hold                   │
 │                             │                              │                        │
 ✗  iam stops:                 │  the hold expires            │                        │
                               │                              │                        │
                               │◄─────────────────────────────│── takes the row ───────┤
                               │                              │◄────── sends Ada ──────┤
```

The publisher therefore tries sending after the commit, without waiting for the resume command.
Several `stream:publish` processes can run on several machines: a reservation names the process
allowed to resume each stream. The `EVENT_STREAM_PUBLISHER_OUTBOX_RELAY_DRIVER` setting chooses where
this reservation is stored: the `event_stream_publication_relays` table with `database` by default, or
Redis with `redis`. `EVENT_STREAM_PUBLISHER_OUTBOX_TIMEOUT` sets how long to wait for the transport's
answer for a batch, 30 s by default. Without an answer within that delay, the publisher keeps the
unconfirmed events for a new try.

A stream's order is kept within one process: a failed event holds back the ones that process emitted
after it. Two processes that emit into the same stream each send their own.

`outbox`, its command and its tables come from the `laravel-archipelago-stream-publisher-outbox`
library: the service adds [its provider](/en/getting-started/installation), and `migrate` creates
its tables. The provider declares its migrations itself, from the library, when
`EVENT_STREAM_PUBLISHER_DRIVER` is `outbox`: there is no file to copy into the service.

If `stream:publish` isn't running, what a dead process left behind doesn't leave: `stream:monitor`
shows it among the pending publications. If a process stops between the send and the row's update,
the event goes out a second time with the same `id` in its envelope: a handler behind the
`HandleOnce` interceptor ignores it, the others must cope with receiving it twice.

**`direct`** sends the event right after the commit, without an outbox, like laravel-streamer. It
needs no table and no `stream:publish`. But if the process stops or the transport doesn't answer
between the commit and the send, the event is lost: Laravel Rust keeps its after-commit callbacks in
memory.

Another publisher plugs in through a library: see [writing a driver](/en/extend/driver).

The outbox only keeps what hasn't left yet: nothing to clean up. The package schedules
[no command](/en/talk/events#scheduling).

**Remembering successful handling.** The stream can deliver the same event twice after a stop. The
consumer is the component that receives events and runs the handlers. `EVENT_STREAM_CONSUMER_DRIVER`
chooses `direct` receiving by default, or `inbox` with storage in the database. These consumers
remember success at different moments:

- **`direct`**, with the `#[stream_handler(interceptors = [HandleOnce])]` interceptor, asks the
  transport whether the handler has already succeeded for this event. Without a recorded success, the
  interceptor lets the handler run, then asks the transport to remember the result. `EVENT_STREAM_CONSUMER_HANDLED_KEEP_TIME`
  sets how long it is kept, 7 days by default. With Redis, the success is stored under the key
  `stream:{stream}:{service}:consumptions:{event_id}:{handler}`.
- **`inbox`** writes one row per event and per handler on arrival. The consumer commits the handler's
  writes and the "handled" state in the same transaction. A new delivery finds the row already
  handled, without needing the `HandleOnce` interceptor.

The package records each success and each failure under the handler's name: by default, the
function's path, such as `app::handlers::send_welcome::send_welcome`. Moving or renaming the function
changes that name. `#[stream_handler(name = "notifications.send_welcome")]` gives a name that doesn't
change.

```
direct consumer                    send_welcome                    Redis transport
      │                                  │                                │
      │  pull ───────────────────────────────────────────────────────────►│
      │◄──────────────────────────────────────────── UserRegistered(Ada) ─┤
      │  already handled? ───────────────────────────────────────────────►│
      │◄──────────────────────────────────────────────────────────── no ──┤
      │  send_welcome(Ada) ─────────────►│                                │
      │◄────────────────── mail queued ──┤                                │
      │  remember "handled" 7 days ──────────────────────────────────────►│
      │  acknowledge ────────────────────────────────────────────────────►│
      │                                  │                                │
      │  Ada is delivered a second time:                                  │
      │  already handled? ───────────────────────────────────────────────►│
      │◄────────────────────────────────── yes: send_welcome doesn't run ─┤
```

That's the case of `notifications`'s
[`send_welcome`](#handling): its `notifications` table
accepts a second row for Ada, and a second delivery would send a second mail. With the marker, the
second delivery is set aside.

With `direct`, the success is kept right after the handler, outside its transaction: a stop between
the end of the handler and this write lets the handler run again on the next delivery. A handler
without the marker must cope with receiving the same event twice.

**A handler that fails** blocks the stream, drops the event, or sets it aside to retry it alone,
[as you choose](/en/talk/events#a-failing-handler).

**The order is the order of sending.** The events of a single transaction leave in the order they were
emitted. Between two simultaneous requests, nothing is guaranteed.

## Interceptors

An interceptor implements `StreamInterceptor` and adds a check or a measure around a step. The four
methods below match emitting, publishing, receiving and each try of a
handler. `next.run()` runs the wrapped step: the interceptor's code can act before and after this
call.

```
iam                        stream                       notifications
 │                            │                               │
 │  emitting: start           │                               │
 │    emit(UserRegistered)    │                               │
 │  emitting: end             │                               │
 │                            │                               │
 │  publishing: start         │                               │
 │    the batch ─────────────►│                               │
 │  publishing: end           │                               │
 │                            │                               │  receiving: start
 │                            │  UserRegistered ─────────────►│
 │                            │                               │    handling: start
 │                            │                               │      send_welcome
 │                            │                               │    handling: end
 │                            │◄──────────── acknowledge ─────┤
 │                            │                               │  receiving: end
```

| Method | Where | Around |
|---|---|---|
| `emitting` | the emitter, in its request | `emit()`; the envelope can change before going on |
| `publishing` | the emitter | sending a batch to the transport |
| `receiving` | the receiver | one event, from `pull` to its acknowledgement |
| `handling` | the receiver | each try of each handler |

Each interceptor has a start, before `next.run()`, and an end, after it. The diagram above shows
`direct` receiving, where `handling` runs inside `receiving`. With `inbox`, the event is acknowledged
as soon as its row per handler is written, and `send_welcome` runs after the end of `receiving`:

```
with direct:
   stream                   direct consumer
      │                            │
      │  UserRegistered ──────────►│  receiving: start
      │                            │    handling: start
      │                            │      send_welcome
      │                            │    handling: end
      │◄────────── acknowledge ────┤
      │                            │  receiving: end

with inbox:
   stream                   inbox consumer                notifications database
      │                            │                               │
      │  UserRegistered ──────────►│  receiving: start             │
      │                            │  one row per handler ────────►│
      │◄────────── acknowledge ────┤                               │
      │                            │  receiving: end               │
      │                            │                               │
      │                            │  handling: start              │
      │                            │    send_welcome               │
      │                            │  handling: end                │
```

For example, this `Timing` interceptor, which isn't part of the example project, logs how long each
handling takes:

```rust
use std::time::Instant;

use archipelago::stream::{Envelope, HandleNext, StreamInterceptor};

pub struct Timing;

impl StreamInterceptor for Timing {
    async fn handling(&self, envelope: &Envelope, handler: &str, next: HandleNext<'_>) -> laravel::Result<()> {
        let started = Instant::now();
        let handled = next.run().await;
        tracing::info!(
            event = envelope.name.as_str(),
            handler,
            milliseconds = started.elapsed().as_millis() as u64,
            failed = handled.is_err(),
            "event handled"
        );

        handled
    }
}
```

For the whole service, with the call interceptors:

```rust
use laravel::Application;
use laravel::foundation::ApplicationBuilder;
use archipelago::{ArchipelagoServiceProvider, WithInterceptors};

use crate::interceptors::Timing;

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_providers(|providers| {
            providers.add(ArchipelagoServiceProvider);
        })
        .with_interceptors(|interceptors| {
            interceptors.stream(|stream| {
                stream.append(Timing);
            });
        })
}
```

To measure only `send_welcome`, the function carries the `#[stream_handler(interceptors = [Timing])]`
marker. The global interceptors wrap the interceptors declared on the function. If a try fails, the
`handling` interception runs again on the next try. Interceptors also run with
[the test fake](/en/talk/events#testing): `emitting` and `publishing` on emit, `receiving` and `handling` with
`stream::receive`.

## Handling in the background

A handler with a long job puts it in a Laravel Rust queue, inside its transaction: the queuing commits
with it, then a `queue:work` process does the job. In the example, `send_welcome` queues its mail this
way ([its code](#handling)).

`send_welcome` succeeding means the mail was queued, not that the recipient received it. After
queuing, sending errors follow the rules of Laravel Rust's queue. The handler's tries and its
`HandleOnce` interceptor cover the preparation and the queuing, not the later run of the mail.

## Testing

`stream::fake()` replaces the sending of events with storage in memory, without Redis. After the
transaction commits, the test checks what was emitted; a rolled-back transaction adds nothing.

```rust
let streams = stream::fake().await;

app.post("/api/v1/register")
    .json(json!({ "name": "Ada", "email": "ada@example.com", "password": "correct-horse" }))
    .await
    .assert_created();

streams.assert_emitted_where::<UserRegistered>(|event| event.user_id > 0);
```

`assert_emitted`, `assert_emitted_where` and `assert_emitted_times` check that an event is present and
how many times it was emitted; `assert_not_emitted`, `assert_not_emitted_where` and
`assert_nothing_emitted` check the absences. `emitted::<UserRegistered>()` returns the recorded events,
rebuilt from their JSON contents.

`stream::receive` delivers an event to the service's handlers, as `stream:consume` would. Delivered
twice, `UserRegistered` only creates one notification at `notifications`, thanks to `HandleOnce`:

```rust
let envelope = stream::envelope(&UserRegistered { user_id: 42 })?;

stream::receive(&envelope).await?;
stream::receive(&envelope).await?;

assert_eq!(Notification::query().count().await?, 1);
```

Interceptors also run in the fake: `emitting` and `publishing` on emission, `receiving` and `handling`
with `stream::receive`.

## Evolving an event

When the service that announces an event renames a field, the stream still holds the events published with the old name. The
version number lets the receiving code tell the two contents apart before running the handling
functions.

- **You add an optional field.** Everyone can still read the event: the version doesn't change.
- **You rename a field, remove it or change its meaning.** An already deployed service can no longer
  read it: move to the next version and write how to convert the old contents.

Here version 2 renames `id` to `user_id`:

```rust
use archipelago::stream::Event;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Event, Clone, Serialize, Deserialize)]
#[event(name = "iam.user.registered", version = 2, upcast = upcast)]
pub struct UserRegistered {
    pub user_id: i64,
}

// Version 1 named this field `id`.
fn upcast(from: u32, mut value: Value) -> Value {
    if from == 1
        && let Some(fields) = value.as_object_mut()
        && let Some(id) = fields.remove("id")
    {
        fields.insert("user_id".to_owned(), id);
    }

    value
}
```

Your handling functions receive the contents converted to their version. Deploy the services that
listen before `iam`: a service that receives a version newer than its own handles nothing, and the
event waits for its deployment.

## Choosing the recipients

By default, every service that has a function for the event handles it. The `emit_to` method lets you
give a list of recipient service names. Only these services' functions receive the event. In this
project, `UserRegistered` is handled by `notifications`; `analytics` uses the users copy announcements
for its signup statistics.

## The trace of a request

The trace of a request follows its calls and its events to the other services when Laravel Rust
traces, that is when its `opentelemetry` feature is enabled and an export address is set
([Laravel Rust tracing](https://github.com/laravel/rust-framework/blob/0.x/docs/tracing.md)). The
package has no feature to enable and nothing to write in the services:

- for a call, Laravel Rust's HTTP client sends `traceparent` as an HTTP header, and `rpc:serve` picks
  it up;
- for an event, the package puts `traceparent` in the envelope's headers when it is announced, and
  picks it up before each try of a handling function.

Ada's signup at `iam` and the sending of her welcome mail by `notifications` thus show up in a single
trace in your tracing tool. The format is W3C Trace Context, which Laravel Rust uses itself.

The format of an event on the network is in [Other languages](/en/reference/stream-redis#an-event-s-envelope).

## Carrying the context

A request's Laravel context doesn't follow the event: the handler runs in the context of the service
that receives.

For example, during Ada's signup, `iam`'s `set_locale` middleware stores her language in the Laravel context:
`context::add("locale", "fr")`. Every log line of `iam` then carries `locale=fr`. When `notifications`
handles `iam.user.registered`, its context doesn't hold that language: the handling runs in
`notifications`'s context, not in that of `iam`'s request.

The `stream::PropagateContext` interceptor, provided by the package, does what Laravel does for a
queued job: the event takes along the values of the context of the one that announces it. On
announcement, `PropagateContext` adds each value written with `context::add` to the envelope's
headers, under the key `context.<name>`. Before each try of a handling function, it stores these
values in the receiving service's context.

```
iam                                    notifications
 │                                           │
 │  context::add("locale", "fr")             │
 │                                           │
 │  PropagateContext, on announcement:       │
 │  header context.locale = "fr"             │
 │                                           │
 │  UserRegistered { user_id: 42 } ─────────►│
 │                                           │  PropagateContext, before send_welcome:
 │                                           │  context::add("locale", "fr")
 │                                           │
 │                                           │  send_welcome reads "fr";
 │                                           │  the logs carry locale=fr
```

Values written with `context::add_hidden` stay in the service. `PropagateContext` isn't active by
default: enable it for the whole service, in the one that announces as well as in the one that
receives.

```rust
use laravel::Application;
use laravel::foundation::ApplicationBuilder;
use archipelago::stream::PropagateContext;
use archipelago::{ArchipelagoServiceProvider, WithInterceptors};

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_providers(|providers| {
            providers.add(ArchipelagoServiceProvider);
        })
        .with_interceptors(|interceptors| {
            interceptors.stream(|stream| {
                stream.append(PropagateContext);
            });
        })
}
```

For calls, the `rpc::PropagateContext` interceptor does the same
([carrying the context of a call](/en/talk/calls#carrying-the-context)).

## Scheduling

The package registers no cleanup task in the schedule. Add the tasks needed for receiving rows already
handled, kept failures, and old stream events:

```rust
use laravel::schedule::{self, Schedule};

#[schedule::tasks]
fn stream_maintenance(schedule: &mut Schedule) {
    // When EVENT_STREAM_CONSUMER_DRIVER=inbox.
    schedule.command("stream:prune-consumptions --until=7d").daily();
    // For handlers using defer.
    schedule.command("stream:flush-failures --until=7d").daily();
    // iam is the only emitter on the default stream; seven days stay for stream:replay.
    schedule.command("stream:prune --until=7d").daily();
}
```

| Command | What it avoids |
|---|---|
| `stream:prune-consumptions --until=7d` | an endless inbox |
| `stream:flush-failures --until=7d` | failures kept forever |
| `stream:prune --until=7d` | a stream that fills Redis's memory |

The outbox needs no cleanup command: the publisher deletes the rows whose sending is confirmed.
`stream:prune-consumptions --until=7d` keeps the rows handled less than 7 days ago: an event read again
after its row is gone would be handled again. Without `--until`, the command deletes every handled row.
With `direct`, the `HandleOnce` successes kept by the transport expire on their own after
`EVENT_STREAM_CONSUMER_HANDLED_KEEP_TIME` (7 days). `stream:prune` only removes what all the services
reading the stream have confirmed, and nothing after `--until` (the task's date, read again on each
run): `--until=7d` keeps 7 days, which `stream:replay` can read again. The stream is shared by
the three services: one task is enough, and it runs in `iam`, the only service that writes to the
`default` stream.

Redis only knows a service from its first `stream:consume`, and a new service reads the stream from
its start: started within the 7 days, it misses nothing the stream keeps. For a service deployed but
not started yet, `--services=<name>` stops `stream:prune` from removing anything as long as that
service has never read the stream.

A service added later that doesn't want the old events starts with `EVENT_STREAM_CONSUMER_START=new`:
a `notifications` added on the fifth day then sends no welcome mail for the registrations already in
the stream, only for the next ones. That service has nothing to protect, and `--services` is useless
for it. The setting only counts at the first `stream:consume`: afterwards, the service goes on from its
own position. A stream declared with `.start(…)` replaces it for that stream: `notifications` can read
`default` as `Start::New` and `shadows` as `Start::All` ([declaring a stream](/en/reference/configuration)).

## Clearing the stream

`stream:clear` removes every event of the stream, handled or not, as `queue:clear` does for a job
queue: for example, a stream filled with malformed events during development. In production, the
command asks for a confirmation; `--force` runs it without asking. Each service keeps its position and
goes on with the first event written afterwards. The failures kept for a retry stay: each keeps the
whole message.

```shell
./iam stream:clear
./iam stream:clear --stream=shadows --force
```

## A failing handler

When a handler fails, the consumer tries it again according to three options: `tries` sets the number
of tries, `backoff` the waits between tries, `on_failure` the course after the last failure. The
consumer takes the handler's options, then the stream's for the missing options, then the
application's settings.

In the example below, the consumer tries `send_welcome` again up to three times. After the third
failure, the `defer` rule keeps the failure for a retry and lets the following events be handled:

```rust
use common::iam::events::UserRegistered;
use common::iam::shadows::UserShadow;
use laravel::model::create;
use laravel::{db, mail};
use laravel::time::ToSpan;
use archipelago::stream::{HandleOnce, stream_handler};

use crate::mail::Welcome;
use crate::models::{Notification, NotificationType};

// The table allows another row for Ada; HandleOnce filters repeated deliveries.
#[stream_handler(tries = 3, backoff = [10.seconds(), 1.minutes()], on_failure = defer, interceptors = [HandleOnce])]
pub async fn send_welcome(event: UserRegistered) -> laravel::Result<()> {
    let user = UserShadow::find_or_fail(event.user_id).await?;

    // The row and the queued mail commit together.
    db::transaction(async |_tx| {
        create!(Notification {
            user_id: user.id,
            r#type: NotificationType::Welcome,
        })
        .await?;

        // The queued mail is released only after the transaction commits.
        mail::to(&user.email)
            .queue(Welcome { name: user.name.clone(), locale: user.locale })
            .await?;

        Ok(())
    })
    .await
}
```

| Rule | What happens to the handler | The following events |
|---|---|---|
| `block` (default) | tried again until it succeeds, `tries` doesn't count | wait |
| `skip` | given up for this event | go through |
| `defer` | its failure is kept for a retry | go through |

Take `block` when order matters, or when a service not yet redeployed must wait for an event it can't
read yet. If the service runs as several processes, or can restart while an event blocks, add
`EVENT_STREAM_CONSUMER_SINGLE_ACTIVE=true`: without it, order isn't guaranteed between the processes.
The event's other handlers, already done, aren't run again: only the failing one is retried.
`stream:monitor` shows how many times the blocking event was handed to the service.

Renewing the reservation depends on the consumer:

```
with direct:
 direct consumer                Redis transport
       │                               │
       │  renew(Ada's event) ─────────►│
       │◄──── reservation extended ────┤

with inbox:
 inbox consumer                 notifications database
       │                               │
       │  extends the row's ──────────►│
       │  reservation                  │
       │                               │
       │  commits together ───────────►│
       │  the handler's writes         │
       │  and the "handled" state      │
```

With `direct`, the consumer asks the transport to renew the reservation during handling and the waits
between tries. `EVENT_STREAM_CONSUMER_HEARTBEAT_TIME` sets the renewal interval, 20 s by default.
`EVENT_STREAM_CONSUMER_TAKEOVER_TIME` sets the delay before another process takes over, 60 s by
default. After renewal failures during the difference between these two durations, the consumer gives
up the current run.

With `inbox`, the consumer renews the row's reservation in the database during handling. Before
committing the transaction, the consumer checks that the reservation still belongs to this run. If
another process took the row over, the writes of this transaction are rolled back.

### With `defer`

When a handler uses up its tries with `defer`, the `direct` consumer builds a record holding the event,
the handler's name and the information about the error. The consumer calls `record_failure`, the
transport method in charge of keeping this failure. The Redis transport is the code that writes this
data in the Redis server; the transport doesn't decide whether the handler failed.

```
direct consumer                    send_welcome                    Redis transport
      │                                  │                                │
      │  send_welcome(Ada) ─────────────►│                                │
      │◄──────────────────────── error ──┤                                │
      │                                  │                                │
      │  retries per tries and backoff   │                                │
      │                                  │                                │
      │  keeps the failure ──────────────────────────────────────────────►│
      │◄──────────────────────────────────────────────────── failure kept ┤
      │  acknowledge ────────────────────────────────────────────────────►│
```

The consumer confirms the receipt after the failure is stored. If this storage fails, the consumer
doesn't confirm the event: the work to resume isn't abandoned.

If several handlers of the service read this event, only the one that failed is kept, and only it will
be retried. One failure per event and per handler: delivered again and failing a second time, the same
handler adds a failure to the first instead of creating another. The failure keeps the whole message:
`stream:prune` can remove the event from the stream without the retry losing it. With the `inbox`
consumer, failures are rows of its table.

```shell
# List notifications failures, newest first.
./notifications stream:list-failures
# Retry all failures or filter by event ID, event name and handler.
./notifications stream:retry-failures all
./notifications stream:retry-failures <event id>
./notifications stream:retry-failures all --event=iam.user.registered --handler=send_welcome
```

```
stream:retry-failures       stream:consume          send_welcome          Redis transport
        │                          │                      │                      │
        │  retries Ada's failure ───────────────────────────────────────────────►│
        │                          │                      │                      │  removes the failure
        │                          │                      │                      │  from the list
        │                          │  pull ─────────────────────────────────────►│
        │                          │◄──── UserRegistered, for send_welcome only ─┤
        │                          │  send_welcome ──────►│                      │
        │                          │  acknowledge ──────────────────────────────►│
```

With `direct` and Redis, the transport copies the event into `notifications`'s retry stream, then
removes the failure record. `notifications`'s consumer reads this stream and calls only `send_welcome`
again. The consumers of the other applications don't read this retry stream.

With `inbox`, the command puts the handling row back to waiting in `notifications`'s database. The
consumer takes this row back and runs the matching handler. In both cases, a new failure puts the
handling back in the list with one more failure; a success ends the handling. Two simultaneous retry
commands only put the same failure back once. If the handler was renamed, the command reports the name
it can't find and keeps the failure.

If the failure can't be kept, for example when Redis doesn't answer, the event isn't confirmed: it comes
back, as with `block`, until the failure is kept.

`defer` doesn't keep order. An event retried after newer ones can overwrite a value.

### Unblocking a service

With `block`, a handler that keeps failing holds the stream back. To unblock the service before fixing
it:

```shell
# Skip the oldest failed event for this service.
./notifications stream:skip
# Skip all events up to a date, including unread events.
./notifications stream:skip --until="2026-12-02 12:00"
```

## Reading old events again

```shell
./notifications stream:replay --since="2026-12-02 09:00" --until="2026-12-02 10:00" --where=name=iam.user.registered
```

The command reads a slice of the stream and gives it to the service's handlers. The service's position
doesn't move and new events keep being handled. A handler behind the `HandleOnce` interceptor ignores what it
has already handled; the others run again, and must cope with it.

## Seeing where the service stands

```shell
# Show lag, failures and pending publications.
./notifications stream:monitor
# Forget one failure without retrying, or failures older than two days.
./notifications stream:forget-failure <event id>
./notifications stream:flush-failures --until=2d
```

A removed service keeps its position, and `stream:prune` keeps everything it hasn't read. Delete its
group in each stream it read, `{stream}` being the stream's name:

```shell
redis-cli -n 5 XGROUP DESTROY stream:{stream} analytics
```

## Archiving

```shell
./iam stream:export archives/events.jsonl --until="2026-12-01 00:00" --acknowledged --prune
./iam stream:import archives/events.jsonl
```

The export copies the stream's contents, one envelope per line, to the Laravel Rust disk named by
`EVENT_STREAM_ARCHIVE_DISK` (the default disk when it is empty). `--acknowledged` only keeps what all
the services reading the stream have confirmed; with `--until`, the export stops at the older of the
two limits. `--prune` then removes from the stream exactly what the export read: run one after the
other, `stream:export` then `stream:prune` would each compute its own limit, and an event confirmed in
between would be removed without being archived. The import puts an archive back into its streams,
with the same identifiers: every service receives it again. An archive doesn't keep the stream's
positions: on import, `--since` and `--until` take dates. For a single service to read again, use
`stream:replay`.
