# Keeping a copy of another service's data

By the end of this page, you know how to keep in a service's database a copy of another service's data,
read it, choose what it keeps and repair it.

A copy is a table, in a service's database, that holds the shared fields of another service's data.
The package keeps it up to date from that service's announcements. The service then reads this data at
home, even when the other one is stopped. In the example project, `notifications` keeps a copy of
`iam`'s users to prepare Ada's welcome mail.

```
iam                        stream                       notifications
 │                            │                               │
 │  Ada is saved, changed     │                               │
 │  or deleted                │                               │
 │                            │                               │
 │  announces Ada's ─────────►│                               │
 │  shared columns            │                               │
 │                            │  the consumer receives it ───►│
 │                            │                               │  the package writes Ada
 │                            │                               │  in the iam_users table
```

## Naming the shared fields

Nothing is copied without being named: the service that owns the data announces the copy's columns,
and only them. At `iam`, the password and the tokens don't leave.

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
    // Locale recorded at registration.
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

When the signup action creates Ada, the package emits the announcement of the shared fields in the same
transaction. Changes to and deletion of the `User` model also trigger the announcements the copy needs.
The `#[shadowed]` marker links these operations to Laravel Rust's `Created`, `Updated` and
`Deleted<User>` model events, with `#[listener(at_dispatch)]` to act inside the writing transaction. A
column declared in the copy but missing from `User` stops `iam` from starting.

## The shape of the copy

The service that owns the data describes it once, with its table, for every service that will want to
keep it. At `iam`:

```rust
mod user_shadow;

pub use user_shadow::UserShadow;
```

```rust
use laravel::auth::Authenticatable;
use laravel::hash::PasswordHash;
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
    // Source timestamp: ignore announcements older than the stored row.
    pub updated_at: Timestamp,
}

// The request user authenticates through iam; this copy has no password or token.
impl Authenticatable for UserShadow {
    type Id = i64;

    fn auth_id(&self) -> i64 {
        self.id
    }

    fn auth_password(&self) -> Option<&PasswordHash> {
        None
    }

    fn remember_token(&self) -> Option<&str> {
        None
    }
}
```

The copy also serves as the user of a request: `analytics`, which keeps it like `notifications`, finds
there the person named by `X-Identity`
([authentication](/en/use-cases/authentication)). Laravel Rust accepts a user
without a password, when they identified themselves elsewhere.

`analytics` also uses the creation date kept in this copy to compute signups per hour. This date comes
from `iam`, not from the moment the copy is received.

```rust
use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("iam_users", |table| {
            table.big_integer("id").primary();
            table.string("name");
            table.string("email");
            table.string("locale");
            table.timestamp("email_verified_at").nullable();
            table.timestamp("created_at");
            table.timestamp("updated_at");
        })
        .await
}
```

## Keeping the copy

The service that keeps the copy declares it with one line in its
[configuration file](/en/reference/configuration#the-configuration-file).
`laravel migrate` then creates the table, and `stream:consume` keeps it up to date.

```rust
use common::iam::shadows::UserShadow;
use laravel::config::{Config, Env};
use archipelago::config::Archipelago;

pub fn archipelago(config: &mut Config, _env: &Env) {
    // notifications keeps a copy of iam's users.
    config.section_mut::<Archipelago>().keep::<UserShadow>();
}
```

## Reading the copy

The copy reads like any model, and isn't written: only the package writes it, from the owner's
announcements. The `notifications` handler [`send_welcome`](/en/talk/events#handling) reads Ada there
with `UserShadow::find_or_fail(event.user_id)`, then writes to her in the language she had when she
signed up, which the copy keeps like her name and address.

The signup action creates the `User` model before emitting `UserRegistered`. The package therefore
announces Ada's copy before the signup event, in the same transaction and on the same stream. With a
single reader, the consumer handles the copy announcement before calling `send_welcome`. To keep this
order with several `notifications` processes, enable `EVENT_STREAM_CONSUMER_SINGLE_ACTIVE=true`: the
transport then reserves reading for one process at a time
([Redis reading](/en/reference/stream-redis#one-reader-or-several)).

## What the copy refuses

- Saving or deleting a `UserShadow` returns an error: only the package writes the copy.
- Bulk writes (`update!` or `delete` on a query) escape this refusal, because Laravel Rust then runs no
  model protection. Don't do them on a copy.

## Deletions and delays

Each row has a version, which the package compares: an announcement older than the kept row is
ignored. By default, the version is `updated_at`, the source's date that the copy keeps; a copy
without `updated_at` has no version. In that case, the synchronisation handling applies the values of
each received announcement without comparing dates.

A user deleted at `iam` is removed from the copy. As Laravel Rust has no soft deletion, the package
keeps the date of the removal in a table of its own, `shadow_removals`, created by `migrate` in a
service that keeps a copy: an announcement older than the removal doesn't make the row reappear. For a
deletion, the version is the more recent of the two dates, `updated_at` and the date of the removal.

## Choosing what the copy keeps

The owner announces all its rows, to every service that keeps its copy. Each of these services can
decide, row by row, what it keeps of them: that is the role of a `Keeper`. It takes the copy as
declared (its columns, its table, its migration) and adds its own rules:

| Method | What it decides | Without it |
|---|---|---|
| `should_be_shadowed(row)` | whether the row is kept; a refused row isn't written, and leaves the copy if it was there | every row is kept |
| `version(row)` | the version compared with the kept row's: an older announcement is ignored | `updated_at` in milliseconds, if the copy has it |
| `before_sync(row, previous)` | the values the copy computes itself before writing, which the owner doesn't announce | none |

`keep::<UserShadow>()` keeps the copy with the default rules. A service passes its `Keeper` instead:
`keep::<MailableUsers>()`.

For example, a service that only writes to users who verified their address keeps only those:

```rust
use common::iam::shadows::UserShadow;
use archipelago::shadow::Keeper;

// iam's user copy filtered to users eligible for email.
pub struct MailableUsers;

impl Keeper for MailableUsers {
    type Shadow = UserShadow;

    fn should_be_shadowed(user: &UserShadow) -> bool {
        user.email_verified_at.is_some()
    }
}
```

```rust
use laravel::config::{Config, Env};
use archipelago::config::Archipelago;

use crate::shadows::mailable_users::MailableUsers;

pub fn archipelago(config: &mut Config, _env: &Env) {
    config.section_mut::<Archipelago>().keep::<MailableUsers>();
}
```

`UserShadow` has the `email_verified_at` field for that, which `User` has too.

## Reacting when the copy changes

The package writes the copy through model writes: Laravel Rust then fires `Created`, `Updated` and
`Deleted<UserShadow>`, which a `#[listener]` of the service listens to as for any model. For example,
this listener, which isn't part of the example project:

```rust
use common::iam::shadows::UserShadow;
use laravel::event::{Event, listener};
use laravel::model::Updated;

#[listener]
pub async fn address_changed(event: Event<Updated<UserShadow>>) -> laravel::Result<()> {
    if event.changes.has(UserShadow::email) {
        tracing::info!(user_id = event.model.id, "the address of a user changed at iam");
    }

    Ok(())
}
```

## Filling and repairing

A copy added afterwards is empty, and a bulk write at the service that owns the data isn't announced.
The same commands settle
both cases:

```shell
# The application keeping the copy requests the source rows.
./notifications shadows:want --sources=users
# Or the source owner announces the rows.
./iam shadows:announce users --keepers=notifications
```

## A source on its own stream

By default, a copy travels on the `default` stream, with the other events. A table that changes a lot
can delay them; the copy then goes on a separate stream:
`#[shadow(service = "iam", source = "users", stream = "shadows", migrations = …)]`. The owner and those
that keep the copy read the same declaration. This stream is declared, in the
[configuration file](/en/reference/configuration#the-configuration-file), at `iam` and at those that
keep the copy, with `archipelago.stream("shadows", Stream::driver("redis"))`; the latter run a second
consumer:

```shell
./notifications stream:consume --stream=shadows
```

Order only exists within a stream. Here, `send_welcome` needs the copy to be filled before the signup:
keep both on the same stream.

## Testing

A test can't write the copy itself: it refuses every write except the package's. `shadow::announce`
sends the announcement as `iam` would, and the package writes it in the copy:

```rust
let ada: UserShadow = serde_json::from_value(json!({
    "id": 42,
    "name": "Ada",
    "email": "ada@example.com",
    "locale": "fr",
    "created_at": laravel::now().timestamp(),
    "updated_at": laravel::now().timestamp(),
}))?;
shadow::announce(ada).await?;
```

## On the wire

A program written in another language can own a copy. It announces each change with an
`archipelago.shadow.changed` event on the copy's stream:

```json
{
  "id": "0191f3c2-8a41-7c2e-9b55-3f1c7d0a4e88",
  "emitter": "iam",
  "name": "archipelago.shadow.changed",
  "payload": {
    "source": "users",
    "key": 42,
    "attributes": { "name": "Ada", "email": "ada@example.com", "updated_at": "2026-12-02T09:14:03Z" }
  },
  "headers": {},
  "emitted_at": "2026-12-02T09:14:03.512000Z",
  "recipients": [],
  "stream": "default",
  "version": 1
}
```

`source` is the source table, `key` the row's identifier and `attributes` the copied columns. A
deletion adds, next to `attributes`, a `deleted_at` field: the date of the deletion, used to ignore an
older announcement arriving after it.
