# Deploying a service

By the end of this page, you know what must run for a service and what the deployment must guarantee,
whatever the tool.

## A service's processes

A service is one binary. Without an argument, it serves HTTP requests; with a command, it runs that
command.

| Process | Command | For a service that… |
|---|---|---|
| HTTP server | `./iam` | receives HTTP requests |
| internal call server | `./iam rpc:serve` | has `#[answers]` answers |
| sending resumption | `./iam stream:publish` | sends with `outbox` |
| event handling | `./iam stream:consume` | has handlers, keeps a copy, or owns copied data |
| queue handling | `./iam queue:work` | queues jobs or mails |
| scheduling | `./iam schedule:work` | has scheduled tasks |

`schedule:work` runs without stopping and starts the tasks due every minute. With a cron, run
`schedule:run` every minute instead.

Migrations run before startup: `./iam migrate --force`.

The example's deployment in containers is in `examples/deploy/`:
`docker compose -f examples/deploy/compose.yml up --build`.

## What the services must have in common

- **`RPC_SECRET`**: a service with another secret sees all its calls refused.
- **`GATEWAY_SECRET`**: the gateway signs, the services check.
- **The Redis of `EVENT_STREAM_TRANSPORT_REDIS_CONNECTION`**: the stream travels there.
- **The Redis of `DISTRIBUTED_CACHE_CONNECTION`**: a data owner erases there the answers the others
  remember, in the `distributed` cache store.

Both settings name a Laravel Rust Redis connection, `default` by default. Every service points that
connection to the same server and the same database.

## What must stay separate

- **Each service's database.** Two services on the same database end up reading each other's tables.
- **The Redis database of the queues.** Queue keys have no application prefix: give each service a
  `REDIS_DB` different from the shared Redis one.

## Network

- Only the gateway is exposed to the public.
- The `/{service}/rpc/…` addresses never go through it.
- Run `rpc:serve` to receive signed calls. It listens on `RPC_HTTP_HOST` and `RPC_HTTP_PORT`: give
  `RPC_HTTP_HOST` the address of the internal network's interface. The web server always refuses
  internal calls; the call server refuses application routes
  ([server configuration](/en/reference/rpc-http#the-internal-call-server)).

## Several instances

- Routing to the instances belongs to your gateway or your network infrastructure. The package provides
  no HTTP request load balancer.
- If a service enables [`RetryGuard`](/en/talk/calls#refusing-a-call-already-received), set
  `CACHE_STORE` to `redis` or `database`. Otherwise each instance keeps the calls already received to
  itself, and a copied call can be replayed on another one.
- If you run `stream:consume` on several instances of a service, what happens depends on the server
  that carries the events (Redis, NATS…). With Redis, events are spread between the instances, and the
  order is no longer guaranteed ([Redis event streams](/en/reference/stream-redis#guarantees)).

## Stopping

On `SIGTERM`, the `stream:consume` command receives a stop request and lets the current handling
finish. Set your process manager's stop delay to cover the duration of this handling before it sends a
forced stop signal. This delay depends on the work done by your application's handlers, the functions
that handle received events.

## Deployment order

| Change | Deploy first |
|---|---|
| new version of a message | the service that answers |
| new version of an event | the services that listen |
| new service that keeps a copy | it, then `shadows:want` |
