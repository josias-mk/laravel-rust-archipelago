# Connecting a service

By the end of this page, `analytics` loads the package, knows how to reach `iam`, and shares the
stream with the other services.

In this example, `analytics` stays an ordinary Laravel Rust application. Add the package, the HTTP
and Redis transports, and stored sending. Then configure the name `analytics`, the address of `iam`,
and the shared Redis for events and remembered answers.

## The dependencies

```toml
# services/analytics/Cargo.toml, under [dependencies]
laravel-archipelago = { version = "0.4", features = ["database", "distributed-cache"] }
laravel-archipelago-rpc-http = "0.4"
laravel-archipelago-stream-transport-redis = "0.4"
laravel-archipelago-stream-publisher-outbox = "0.4"
common = { path = "../../common" }
```

## The providers

`analytics` enables the core's `database` feature because `keep::<UserShadow>()` keeps the copy of
the users in `analytics`'s database. The outbox also enables this feature for its own table. A gateway
that only makes HTTP calls to `iam` uses the core and `rpc-http` without this feature and without a
Laravel Rust database driver.

A provider enables a library in the application: its settings, its commands, and the components it
needs to work. `analytics` registers the providers of the package, of the transports, and of the
shared code:

```rust
// services/analytics/src/app.rs, providers
use common::foundation::FoundationServiceProvider;
use laravel::Application;
use laravel::foundation::ApplicationBuilder;
use archipelago::ArchipelagoServiceProvider;
use archipelago_rpc_http::RpcHttpServiceProvider;
use archipelago_stream_publisher_outbox::OutboxPublisherServiceProvider;
use archipelago_stream_transport_redis::RedisStreamServiceProvider;

use crate::config::archipelago::archipelago;

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_providers(|providers| {
            providers.add(ArchipelagoServiceProvider);
            providers.add(RpcHttpServiceProvider);
            providers.add(RedisStreamServiceProvider);
            providers.add(OutboxPublisherServiceProvider);
            providers.add(FoundationServiceProvider);
        })
        .with_config(archipelago)
}
```

`FoundationServiceProvider`, defined in [`common`](/en/talk/common#what-foundation-adds), enables the
gateway's settings, identity checking, and detection of the visitor's language.

`OutboxPublisherServiceProvider` enables sending with storage before publishing, the default choice.
The provider declares the table of events to send and, with
`EVENT_STREAM_PUBLISHER_OUTBOX_RELAY_DRIVER=database`, the table that reserves each stream for one
resume process. This setting chooses where reservations are stored; `database` is its default value.
The `migrate` command creates these tables from the migrations the library provides.

A service that sends with `EVENT_STREAM_PUBLISHER_DRIVER=direct` doesn't add the library, and doesn't
have these tables.

## The configuration

The provider reads simple values, such as the application name and the shared secret, from the
[`.env`](#the-environment). The configuration file declares the address of `iam` for HTTP calls and
the copy of the users to keep. `with_config(archipelago)` asks Laravel Rust to run this declaration
while it configures the application:

```rust
// services/analytics/src/config/archipelago.rs
use common::foundation::enums::Service;
use common::iam::shadows::UserShadow;
use laravel::config::{Config, Env};
use archipelago::config::Archipelago;
use archipelago_rpc_http::config::RpcHttp;

pub fn archipelago(config: &mut Config, env: &Env) {
    // The HTTP driver configures the addresses analytics calls.
    config
        .section_mut::<RpcHttp>()
        .service(Service::Iam.name(), env.require::<String>("IAM_HOST"));
    // The authenticated request user is read from this copy.
    config.section_mut::<Archipelago>().keep::<UserShadow>();
}
```

```rust
// services/analytics/src/config/mod.rs, alongside existing configuration files
pub mod archipelago;
```

Only the called services need an address. `analytics` listens to `iam`'s events without having to
reach it for that.

## The shared Redis

The Redis transport carries events over the Redis connection that
`EVENT_STREAM_TRANSPORT_REDIS_CONNECTION` names. Remembered answers go to the `distributed` cache
store, which the package declares with the `distributed-cache` feature in `Cargo.toml`
(`features = ["database", "distributed-cache"]`), as Laravel declares its `redis` store. `analytics`
keeps Ada's permission list there, and `iam` erases it there after a change of roles.

That store works like Laravel's `redis` store, except for the key: Laravel writes the application's
prefix, `CACHE_PREFIX`, before every key, and this store takes it off. `analytics` and `iam` therefore
read and erase the same key, `iam:grants:42`.

The store reads its Redis connection's name in `DISTRIBUTED_CACHE_CONNECTION`, as Laravel's `redis`
store reads `REDIS_CACHE_CONNECTION`. Without that variable, it's `default`, the
connection that `REDIS_URL` and `REDIS_DB` describe. In the example, `REDIS_URL` points to the Redis
shared by the three services, and `REDIS_DB=5` picks the database there. A service whose private
Redis isn't the shared one adds a connection in `src/config/redis.rs`, as the Redis page of the
Laravel Rust documentation shows, then gives its name to `EVENT_STREAM_TRANSPORT_REDIS_CONNECTION` and
to `DISTRIBUTED_CACHE_CONNECTION`.

The `default` connection also serves job queues on Redis, since `REDIS_QUEUE_CONNECTION` is
`default`. A service that puts its jobs on Redis gives them another connection: queue keys have no
application prefix, and one service would run another's jobs.

## The environment

```ini
# services/analytics/.env.example
SERVICE_NAME=analytics
SERVER_PORT=8003
DB_CONNECTION=postgres
DATABASE_URL=postgres://postgres@127.0.0.1/analytics
IAM_HOST=http://127.0.0.1:9001
# Use the same values in all services; share RPC_SECRET with the gateway too.
RPC_SECRET=a-long-shared-secret
GATEWAY_SECRET=another-long-secret
EVENT_STREAM_TRANSPORT_DRIVER=redis
# Shared Redis for the event stream and cached RPC answers.
REDIS_URL=redis://127.0.0.1:6379
REDIS_DB=5
EVENT_STREAM_CONSUMER_ON_FAILURE=defer
```

`IAM_HOST` points to `iam`'s internal call server, not its web server. In the example, `iam` sets
`RPC_HTTP_PORT=9001` and runs `./iam rpc:serve` to answer permission requests. `iam`'s web server, on
`SERVER_PORT=8001`, receives the login and registration routes.

`SERVICE_NAME` is the name the others use. It appears in the address of its messages
(`/iam/rpc/1/grants`), on the events it emits, and on its read position in the stream: changing it
after going to production makes it read the stream again from the start.

## The tables

The package's tables are created with yours:

```shell
laravel migrate
```

## What next

At startup, the package finds on its own the functions marked `#[answers]` and `#[stream_handler]`,
as Laravel Rust finds `#[listener]` functions. You have nothing more to declare. However, Rust only
compiles declared modules: if you forget the `mod` line, the function is ignored without any message.
