# Laravel Archipelago

Crates for [Laravel Rust](https://github.com/laravel/rust-framework) applications that run as separate services. They
add three things: a call from one service to another, an event that many services read, and a read-only copy of
another service's rows. Calls and events use replaceable transports: choose a provided transport or write your own
without changing the code that sends calls or handles events.

## A call

`Grants` is the message shared by `analytics` and `iam`:

```rust
use laravel::validation::Validate;
use archipelago::rpc::Message;
use serde::{Deserialize, Serialize};

use crate::foundation::enums::Service;

#[derive(Message, Serialize, Deserialize, Validate)]
#[rpc(service = Service::Iam.name(), answer = Vec<String>)]
pub struct Grants {
    #[validate(min_value(1))]
    pub user_id: i64,
}
```

`analytics` sends the message to `iam`:

```rust
let grants = rpc::send(Grants { user_id: 42 }).await?;
```

`analytics` asks `iam` for the permissions of user 42. `Grants` is a message that both services depend on. The call is
an HTTP request signed with a secret that the services share. `iam` writes a function marked `#[answers]` that
returns the permissions, and the package serves the route.

`iam` answers `Grants` without adding an interceptor to this answer:

```rust
use common::iam::rpc::Grants;
use laravel::model::Relation;
use archipelago::rpc::answers;

use crate::models::{Permission, Role, User};

#[answers(interceptors = [])]
pub async fn grants(message: Grants) -> laravel::Result<Option<Vec<String>>> {
    let names = Permission::query()
        .has_where(Permission::roles, Role::users.exists_where(User::id.eq(message.user_id)))
        .order_by(Permission::name)
        .pluck(Permission::name)
        .await?;

    Ok(Some(names))
}
```

An interceptor adds a check or modifies an outgoing call. The empty list adds no interceptor to this answer;
globally installed interceptors still run. In the example application, `iam` installs `RetryGuard` for all its
answers. `RetryGuard` remembers call identifiers in Laravel
Rust's cache and refuses an identifier already received. With multiple instances of `iam`, set `CACHE_STORE=redis`
or `CACHE_STORE=database` so every instance checks the same cache.

## An event

`UserRegistered` is shared by `iam` and the services that listen for registrations:

```rust
use archipelago::stream::Event;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Event, Clone, Serialize, Deserialize)]
#[event(name = "iam.user.registered", version = 2, upcast = upcast)]
pub struct UserRegistered {
    pub user_id: i64,
}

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

`iam` emits the event when registering a user:

```rust
db::transaction(async |_tx| {
    let user = create!(User { name, email, password, locale }).await?;
    UserRegistered { user_id: user.id }.emit().await?;

    Ok(user)
})
.await
```

The publisher takes responsibility for sending emitted events. With the `outbox` publisher, `iam` saves the user
and `UserRegistered` in one transaction. The publisher sends the event after the transaction commits; if the
process stops first, the event remains in the database for a later attempt.
A service that has a function marked
`#[stream_handler]` for `UserRegistered`, such as `notifications`, receives it. `iam` does not know who listens.

## A read-only copy

The shared `UserShadow` defines the user fields that `iam` makes available to other services:

```rust
use laravel::model::model;
use laravel::time::Timestamp;
use archipelago::shadow::shadow;

use crate::foundation::enums::{Locale, Service};

#[shadow(service = Service::Iam.name(), source = "users", migrations = "src/iam/database/shadows/users")]
#[model(table = "iam_users")]
pub struct UserShadow {
    pub id: i64,
    pub name: String,
    pub email: String,
    pub locale: Locale,
    pub email_verified_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}
```

In `iam`, the `User` model names this copy with `#[shadowed(UserShadow)]`. The package announces changes to the
shared fields when `iam` changes a user:

```rust
use common::foundation::enums::Locale;
use common::iam::shadows::UserShadow;
use laravel::auth::{Authenticatable, RememberToken};
use laravel::hash::PasswordHash;
use laravel::model::{BelongsToMany, model};
use laravel::time::Timestamp;
use archipelago::shadow::shadowed;

use crate::models::Role;

#[shadowed(UserShadow)]
#[model]
#[derive(Authenticatable)]
pub struct User {
    pub id: i64,
    pub name: String,
    pub email: String,
    pub locale: Locale,
    pub email_verified_at: Option<Timestamp>,
    #[serde(skip)]
    pub password: PasswordHash,
    #[serde(skip)]
    pub remember_token: Option<RememberToken>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,

    #[belongs_to_many]
    pub roles: BelongsToMany<Role>,
}
```

`notifications` declares that it keeps this copy:

```rust
config.section_mut::<Archipelago>().keep::<UserShadow>();
```

`notifications` keeps the users' name, e-mail address and language in a table of its own database. `iam` announces each
change, and the package writes it. `notifications` reads the table like any model, with
`UserShadow::find_or_fail(user_id)`, and cannot write it.

## Choose your transports

The HTTP transport carries calls; the Redis Streams transport carries events. Each transport is a separate crate.
You can use the provided transports or write your own and select it in the configuration.

For example, `analytics` still sends `Grants` with `rpc::send` when you replace the HTTP transport. The transport
changes how the call reaches `iam`; the code that sends `Grants` stays the same.

## Libraries

| Crate | What it does |
|---|---|
| `laravel-archipelago` | calls, events, copies, interceptors and stream commands such as `stream:consume` and `stream:prune` |
| `laravel-archipelago-rpc-http` | sends and receives calls over HTTP |
| `laravel-archipelago-stream-transport-redis` | carries events over Redis Streams |
| `laravel-archipelago-stream-publisher-outbox` | stores events before sending; `stream:publish` resumes sending after a process stops |
| `laravel-archipelago-stream-consumer-inbox` | stores received events before handling; commits each handler's writes with its completion record |

## Install

A gateway that only calls `iam` needs no database driver:

```toml
[dependencies]
laravel-rust = { version = "0.1.5", default-features = false }
laravel-archipelago = "0.4"
laravel-archipelago-rpc-http = "0.4"
```

The gateway only calls `iam`; it does not publish or consume events. Set
`EVENT_STREAM_PUBLISHER_DRIVER=direct` and `EVENT_STREAM_TRANSPORT_DRIVER=memory` so it uses
the built-in drivers without an outbox database or a Redis event transport.

For `notifications` to keep the users of `iam`, enable the core's `database` feature and choose a Laravel Rust
database driver. The outbox and inbox crates enable the core's feature themselves, but do not choose the driver:

```toml
[dependencies]
laravel-rust = { version = "0.1.5", default-features = false, features = ["database-postgres", "redis"] }
laravel-archipelago = { version = "0.4", features = ["database"] }
laravel-archipelago-stream-transport-redis = "0.4"
laravel-archipelago-stream-publisher-outbox = "0.4"
```

Then [register the providers and configure the service](docs/en/understand/service.md): its name, the address of
`iam`, the shared signing secret and the Redis connection used for events.

HTTP calls require a separate server process: set `RPC_HTTP_PORT` and run `./iam rpc:serve`.
The web server always refuses call routes, including when `RPC_HTTP_PORT` is unset. The call server
refuses application routes. Callers use the dedicated port in `iam`'s configured address.

## Documentation

The documentation is in [`docs`](docs). It follows one example from start to end: a gateway, an `iam` service that
owns the users, a `notifications` service that welcomes each new user, and an `analytics` service that records
registration statistics each hour from its user copy. The code of that example is in [`examples`](examples).

To read the documentation in a browser:

```shell
cd docs
npm install
npm run dev
```

## Tests

```shell
cargo test --workspace
```

The tests need a Redis server on `127.0.0.1:6379`. By default they use SQLite in memory. To run them on PostgreSQL
or MySQL, set `DATABASE_URL`, for example `DATABASE_URL=postgres://postgres:secret@127.0.0.1:5432/postgres`.

## License

Laravel Archipelago is open-sourced software licensed under the [MIT license](LICENSE.md).
