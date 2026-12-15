# Installation

```toml
[dependencies]
laravel-archipelago = { version = "0.5", features = ["database", "distributed-cache"] }
laravel-archipelago-rpc-http = "0.5"
laravel-archipelago-stream-transport-redis = "0.5"
laravel-archipelago-stream-publisher-outbox = "0.5"
```

| Library | Contents |
|---|---|
| `laravel-archipelago` | contracts, calls, events, copies |
| `laravel-archipelago-rpc-http` | calls over signed HTTP |
| `laravel-archipelago-stream-transport-redis` | events over Redis Streams |
| `laravel-archipelago-stream-publisher-outbox` | storing events before sending, and resuming sends |
| `laravel-archipelago-stream-consumer-inbox` | storing received events before handling them |

Install only the libraries the service uses. For a system other than HTTP or Redis, such as NATS, see
[drivers](/en/extend/driver).

`laravel-archipelago` has two Cargo features, to enable depending on what the service does:

- **`database`**, to keep a [copy](/en/talk/copies) of another service's data. The copy is a table in
  the service's database: the application needs a Laravel Rust database driver.
- **`distributed-cache`**, to remember call answers with
  [`.remember`](/en/talk/calls#remembering-an-answer). It adds the `distributed` cache store, on
  Redis.

A gateway that only sends calls, without a copy or a remembered answer, enables neither.

## The providers

Each library has its provider, which the service registers:

```rust
Application::configure()
    .with_providers(|providers| {
        providers.add(ArchipelagoServiceProvider);
        providers.add(RpcHttpServiceProvider);
        providers.add(RedisStreamServiceProvider);
        providers.add(OutboxPublisherServiceProvider);
    })
    .with_config(archipelago)
```

The package finds on its own, at startup, the functions marked `#[answers]` and `#[stream_handler]`,
as Laravel Rust finds `#[listener]` functions. Rust only compiles declared modules: a function in a
file without a `mod` line is ignored without a message.

## The tables

The package's tables (the outbox, the inbox, the copies) are created with yours, by `laravel migrate`.
