# Configuration

## The environment

The simple values come from the `.env`:

```ini
SERVICE_NAME=analytics
IAM_HOST=http://127.0.0.1:9001
# The key analytics signs its calls with, written by `rpc:keys`.
RPC_SIGN_KEY=2222222222222222222222222222222222222222222222222222222222222222
# How calls travel: http.
RPC_DRIVER=http
# How events travel: redis or memory.
EVENT_STREAM_TRANSPORT_DRIVER=redis
# How events leave: outbox (kept in the database until sent) or direct.
EVENT_STREAM_PUBLISHER_DRIVER=outbox
# How events are received: direct, or inbox (kept in the database until handled).
EVENT_STREAM_CONSUMER_DRIVER=direct
REDIS_URL=redis://127.0.0.1:6379
REDIS_DB=5
```

| Setting | Values | Default |
|---|---|---|
| `RPC_DRIVER` | `http`, or the name of another [driver](/en/extend/driver) | `http` |
| `EVENT_STREAM_TRANSPORT_DRIVER` | `redis`, `memory` | `redis` |
| `EVENT_STREAM_PUBLISHER_DRIVER` | `outbox` (library `…-publisher-outbox`), `direct` | `outbox` |
| `EVENT_STREAM_CONSUMER_DRIVER` | `direct`, `inbox` (library `…-consumer-inbox`) | `direct` |

A driver chosen without its library stops the service from starting.

- **`SERVICE_NAME`** is the name the others use: it appears in its messages' address
  (`/iam/rpc/1/grants`), on its events and on its reading position in the stream. Changing it after
  going to production makes it read the stream again from the start.
- **`IAM_HOST`** is the address of `iam`'s call server, not of its web server.

All the settings are in [the configuration reference](/en/reference/configuration).

## The configuration file

The configuration file declares what doesn't fit in a variable, such as the address of each called
service and the copies to keep:

```rust
pub fn archipelago(config: &mut Config, env: &Env) {
    config.section_mut::<RpcHttp>().service("iam", env.require::<String>("IAM_HOST"));
    config.section_mut::<Archipelago>().keep::<UserShadow>();
}
```

## The shared Redis

The stream goes through the Redis connection that `EVENT_STREAM_TRANSPORT_REDIS_CONNECTION` names,
`default` by default, the one `REDIS_URL` and `REDIS_DB` describe. Job queues also use `default`: a
service that puts its jobs on Redis gives them another connection, because their keys have no
application prefix.

## What is shared or separate between services

- **Shared where needed**: the Redis used for the stream and remembered answers, and, for each service
  that sends calls, its verifying key, given to the services it calls: `iam` gets
  `RPC_ANALYTICS_VERIFY_KEY` and `RPC_GATEWAY_VERIFY_KEY` ([the calls' signature](/en/reference/configuration#the-calls-signature)).
- **Separate for each service**: its database, the Redis database for its queues, and its
  `RPC_SIGN_KEY`, which never leaves the service.

## The shared library

Messages, events and the shape of copies go in a Rust library that every service depends on, `common`
in the example. A service never imports another's code: `analytics` sends `Grants` without depending on
`iam`'s models. Business logic, models and controllers don't go there.

A service gets a new version of `common` when it is rebuilt: during a deploy, two versions of a contract
exist, hence the versions of messages and events.
