# Redis event streams

`laravel-archipelago-stream-transport-redis` publishes and reads events with Redis Streams. Its
provider, `RedisStreamServiceProvider`, registers the transport under the name `redis`. The library
needs Redis 7 or later. Another system plugs in through its own driver: see
[writing a driver](/en/extend/driver).

```toml
laravel-archipelago-stream-transport-redis = "0.6"
```

## Settings

| Variable | Default | Role |
|---|---|---|
| `EVENT_STREAM_TRANSPORT_REDIS_CONNECTION` | `default` | Laravel Rust Redis connection to the Redis shared by all the services; if no connection has that name, a service whose `EVENT_STREAM_TRANSPORT_DRIVER` is `redis` doesn't start |
| `EVENT_STREAM_TRANSPORT_REDIS_PREFIX` | `stream` | start of all the driver's keys |
| `EVENT_STREAM_TRANSPORT_REDIS_READ_SIZE` | 500 | entries asked for by each `XRANGE` of `read` (`stream:replay`, `stream:export`) and of `stream:skip` |

## Keys

Each key follows the same rule, from the widest to the most precise: `stream:{stream}`, then the
service, then what it keeps.

| Key | Type | Contents |
|---|---|---|
| `stream:{stream}` | stream | events |
| `stream:{stream}:{service}:reader` | lock | single reader |
| `stream:{stream}:{service}:failures` | index | failures |
| `stream:{stream}:{service}:failures:{event_id}:{handler}` | record | one failure |
| `stream:{stream}:{service}:retries` | stream | retries |
| `stream:{stream}:{service}:consumptions:{event_id}:{handler}` | marker, 7 days | successful handling |

`{stream}` is the stream's name, `{service}` the service's. In the stream, each service reads with its
own read group, named after it; it reads its retries with the same group. When its relays are in Redis,
`outbox` holds the `stream:{stream}:{service}:relay` key. All these keys, the relay's included, start
with the value of `EVENT_STREAM_TRANSPORT_REDIS_PREFIX`: `stream` by default. All the services sharing
a stream must have the same value.

## Reading

Reading is set for every driver, in [the configuration](/en/reference/configuration). The Redis driver
uses it this way:

| Variable | Default | At Redis |
|---|---|---|
| `EVENT_STREAM_CONSUMER_WAIT_TIME` | 5 s | `BLOCK` of `XREADGROUP` on the stream, on a separate connection; without an answer after twice that, the connection is considered lost |
| `EVENT_STREAM_CONSUMER_PULL_SIZE` | 50 | most events a `pull` returns, retries included |
| `EVENT_STREAM_CONSUMER_TAKEOVER_TIME` | 60 s | several readers: `XAUTOCLAIM` delay, and silence after which a process with no event in progress leaves the group; single reader: lifetime of the reader key |
| `EVENT_STREAM_CONSUMER_HANDLED_KEEP_TIME` | 7 days | lifetime of the `consumptions:{event_id}:{handler}` key that `HandleOnce` writes |

Each `stream:consume` process reads under the name `{service}:{uuid}`, drawn when it starts. Redis
notes under this name each event it gives it, until it is confirmed.

| Transport operation | At Redis |
|---|---|
| `pull` | `XAUTOCLAIM`, then `XREADGROUP`, on the stream then on the retries |
| `renew` | `XCLAIM` of what this process still holds |
| `acknowledge` | `XACK`; a retry is also erased |
| `release` | nothing: the entry stays with this process, read again first |
| `record_failure` | `HSET` of the record, `ZADD` in the index |
| `retry_failure` | record copied into the retries with `XADD`, then erased, in a single script |
| `was_handled`, `record_handled` | `EXISTS`, `SET … PX` |
| `read` | `XRANGE`, without taking anything; with `acknowledged`, up to the confirmed limit at most |
| `prune` | `XTRIM … MINID`, right after the older of `until` and the confirmed limit |
| `clear` | `XTRIM … MAXLEN 0`; the reading groups stay |

The transport computes a limit for each read group: the last position read if no event is waiting
for confirmation, or the position before the oldest waiting event. The stream's confirmed limit is the
oldest of these limits. Cleanup thus keeps the events still needed by at least one group.

Waiting for new events blocks the connection that carries it: the driver does it on a separate
connection, as Laravel Rust's Redis documentation asks, so as not to hold back the process's other
commands. If Redis stops answering, the consumer reports the error and tries reading again.
`EVENT_STREAM_CONSUMER_BACKOFF_TIMES` sets the waits between these tries: by default 2, 4, 8, 16, 32,
then 60 seconds. After the last delay of the list, the consumer reuses that delay on each failure.

## One reader or several

**Several readers** (the default): each process of the service reads at the same time, and Redis spreads
the events between them. Order isn't guaranteed between them. A process signals every
`EVENT_STREAM_CONSUMER_HEARTBEAT_TIME` that it still holds what it handles: another one doesn't take it
away, even during a long handling or a wait between two tries. If it dies, what it held is taken over
by another after `EVENT_STREAM_CONSUMER_TAKEOVER_TIME`.

**Single reader** (`EVENT_STREAM_CONSUMER_SINGLE_ACTIVE=true`): only one process of the service reads
at a time. It holds the `stream:{stream}:{service}:reader` key and extends it every
`EVENT_STREAM_CONSUMER_HEARTBEAT_TIME` while it lives; the others wait, and check at the same pace
whether the key has been freed. When it takes over, a process takes back everything the service had in
progress, then handles it from the oldest to the newest before the new events:

```
notifications:7f3a                 Redis                    notifications:c21e
        │                             │                               │
        │  reads Ada's signup ───────►│                               │
        │  send_welcome fails         │                               │
        │  (block)                    │                               │
        ✗  the process stops          │                               │
                                      │                               │  waits for the lock to expire
                                      │                               │  (TAKEOVER_TIME)
                                      │◄──────── takes over reading ──┤
                                      │◄─ takes back what 7f3a held ──┤
                                      │◄──────── reads what follows ──┤
```

A clean stop gives the key back right away: the other process takes over without waiting.

## Guarantees

- **Each service reads all the events.** Redis keeps for each service, under its name, where it is in
  its reading.
- **A failed event comes back.** An event the service hasn't declared handled stays waiting and comes
  back to it.
- **Order holds with a single reader,** restarts included. With several readers, it isn't guaranteed.

Order only holds within a stream. By default all events go out on a single one.

After a failure, the course is set on the handler, on the stream, or by
`EVENT_STREAM_CONSUMER_ON_FAILURE`, shared by all the drivers: see
[the configuration](/en/reference/configuration).

| Value | Course |
|---|---|
| `block` | the handler is retried before the following events, after the waits |
| `skip` | it is given up for this event |
| `defer` | the failure is kept in `stream:{stream}:{service}:failures`, then retried on demand |

[A failing handler](/en/talk/events#a-failing-handler) details them.

Nothing is removed at write time: a service added later can read everything again, and you
[clean up the stream](/en/talk/events#scheduling) with a scheduled task.

## An event’s envelope

```json
{
  "id": "0191f3c2-8a41-7c2e-9b55-3f1c7d0a4e88",
  "emitter": "iam",
  "name": "iam.user.registered",
  "payload": { "id": 42 },
  "headers": { "traceparent": "00-4bf92f3577b34da6a3ce929d0e0e4736-5e1c2f0a9b3d4e6f-01" },
  "emitted_at": "2026-12-02T09:14:03.512000Z",
  "recipients": [],
  "stream": "default",
  "version": 1
}
```

The `id` identifier stays the same when the publisher tries sending this event again. The consumer,
which receives the events and runs the handling functions, uses this identifier to recognise a new
delivery and find the handling already recorded.

`headers` carries `traceparent` and `tracestate` (W3C Trace Context format) when the announcing service
traces. With the `PropagateContext` interceptor, it also carries one `context.<name>` key per context
value, whose value is a JSON text: `"context.locale": "\"fr\""`. A program written in another language
decodes this text to read the value, and encodes it as JSON to send one.

## The stream, for another language

| Item | Value |
|---|---|
| stream key | `stream:{stream}`, `{stream}` being the envelope's `stream` field |
| publishing | `XADD {key} * envelope {json}` |
| reading | one group named after the program |
| group creation | from `0`, or from `$` to read only the events written afterwards |
| acknowledgement | `XACK` after handling |

