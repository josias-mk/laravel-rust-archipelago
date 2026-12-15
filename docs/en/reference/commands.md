# Commands

In development, run them with `laravel <command>`; in production, with the service's binary.

## Events

| Command | Effect |
|---|---|
| `rpc:keys [--show] [--force]` | writes a new `RPC_SIGN_KEY` to `.env` and prints its verifying key, for the services it calls; `--show` prints the keys without writing; `--force` replaces an `RPC_SIGN_KEY` already set |
| `stream:consume` | handles received events |
| `stream:publish` | with `outbox`: resumes the sends left by a stopped process and carries on until the command stops |
| `stream:skip` | sets aside a blocking event |
| `stream:monitor` | the service's lag, failures, sends not yet gone |
| `stream:replay` | reads old events again |
| `stream:prune` | removes from the stream what all the services reading it have confirmed |
| `stream:clear [--force]` | removes every event of the stream, handled or not; asks for a confirmation in production, unless `--force` |
| `stream:export <file>` | copies the stream into an archive |
| `stream:import <file>` | puts an archive back into the stream |
| `stream:list-failures` | lists the failures set aside by `defer` |
| `stream:retry-failures <ids…\|all>` | sends these failures back to `stream:consume`, for their handler only |
| `stream:forget-failure <id>` | gives up a failure without retrying it |
| `stream:flush-failures` | erases the failures |
| `stream:list-publications` | with `outbox`: lists the events not yet sent, and the process holding each one |
| `stream:forget-publication <id>` | with `outbox`: gives up sending this event |
| `stream:prune-consumptions` | with `inbox`: removes the rows handled or given up, up to `--until` when given |

| Option | Commands |
|---|---|
| `--stream` | `consume`, `skip`, `monitor`, `replay`, `prune`, `clear`, `export`, `import`, and the four failure commands: `default` when missing |
| `--event` | `retry-failures`: only the failures of the events with this name |
| `--handler` | `retry-failures`, `forget-failure`: only the failures of this handler |
| `--since` | `replay`, `export`, `import` |
| `--until` | `replay`, `skip`, `prune`, `export`, `import`, `flush-failures`, `prune-consumptions` |
| `--where` | `replay`, `export`, `import` |
| `--emitter` | `export`, `import` |
| `--acknowledged` | `export`: only what everyone confirmed; with `--until`, the older of the two limits |
| `--prune` | `export`: then removes from the stream what was exported; not with `--since`, `--where`, `--emitter` |
| `--services` | `prune`, `export --prune`: services that read the stream; nothing is removed as long as one of them has never read it |
| `--force` | `clear`: without a confirmation in production |

`--since` and `--until` take a date in UTC (`"2026-12-02 09:00"`), like Laravel Rust's clock, a
duration counted back from the run (`7d`, `48h`, `30m`), or a stream entry identifier
(`1733130000000-0`): the identifier targets a precise event. A task scheduled with `--until=7d` reads
the date again on each run. `flush-failures` and `prune-consumptions` don't read the stream: they
refuse an entry identifier.

The commands marked "with `outbox`" come from the `laravel-archipelago-stream-publisher-outbox`
library, those marked "with `inbox`" from `laravel-archipelago-stream-consumer-inbox`.

### Resuming an interrupted send

With `outbox`, the action that emits an event keeps it in the service's database before sending. If the sending
process stops, `stream:publish` can resume this publication. The command waits for the previous
process's reservation to expire before resuming the send: two processes must not send the same
publication at the same time. Leave `stream:publish` running to resume later interruptions too.

`stream:list-publications` lets you find the identifier of an event still waiting;
`stream:forget-publication` deletes this publication when you give up sending it. Neither command
triggers a send. A sending process still alive retries on its own after the delays of the
`EVENT_STREAM_PUBLISHER_OUTBOX_BACKOFF_TIMES` setting.

### Retrying a failed handling

A failure's identifier is the event's: the same event may have failed in several handlers, the
functions that handle an event. `stream:retry-failures <id>` puts these handlings back to waiting;
`--handler` lets you choose a single function. The command prepares the retry, then `stream:consume`
runs the functions concerned.

```
stream:retry-failures            failure storage             stream:consume
        │                               │                           │
        │  puts back to waiting ───────►│                           │
        │                               │◄──── reads the retries ───┤
        │                               │                           │  runs the failed
        │                               │                           │  functions
```

Leave `stream:consume` running to run the retries the command prepared. A handling put back to waiting
leaves the failure list. If the function fails again, the handling comes back to this list with an
increased count. Two simultaneous retry commands only put the same failure back once.

The `EVENT_STREAM_CONSUMER_DRIVER` setting chooses the component that runs the handling functions,
called the consumer. This choice also decides where failures are stored:

- With `direct`, the consumer hands the recording of failures to the transport driver. The Redis
  driver keeps the event, the function's name and the error in Redis. On a retry, the Redis driver
  moves this data to a stream reserved for the handlings to run again for this service.
- With `inbox`, the consumer keeps the handlings in the application's database. The retry changes the
  handling's state from "failed" to "waiting"; the consumer finds this row and runs the function
  concerned again.

The failure commands, `stream:monitor` and `stream:replay` concern the service whose binary you run.
The [path of a failed handling](/en/talk/events#with-defer) shows the calls between the command, the
consumer and the transport.

## Calls

`rpc:serve` comes from `laravel-archipelago-rpc-http`. This command is needed to receive internal
calls: set their port with `RPC_HTTP_PORT` and run an `rpc:serve` process. Its listening address
is set with `RPC_HTTP_HOST`, and is the web server's, `SERVER_HOST`, when this setting is missing.
Without `RPC_HTTP_PORT`, the command refuses to start; the web server never receives the calls in its
place. See [the internal call server](/en/reference/rpc-http#the-internal-call-server).

## Copies

| Command | Run at | Effect |
|---|---|---|
| `shadows:want --sources=users` | the service that keeps | asks for the rows again |
| `shadows:announce users --keepers=notifications` | the owner | sends the rows again |

`shadows:want` emits the `archipelago.shadow.wanted` event; the owner answers with
`archipelago.shadow.changed` events.
