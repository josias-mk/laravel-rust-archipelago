# Calling another service

A call asks another service for something and waits for its answer. Use it when the service needs the
answer right away; to announce a fact without waiting for an answer, publish an
[event](/en/talk/events) instead. A call isn't part of the caller's transaction: if that transaction is
rolled back, what the called service did stays done.

The package provides the message, which the called service publishes in `common`; the function that
answers it, marked `#[answers]`; the sending, `rpc::send`; and the remembered answer, `.remember`. The
HTTP transport signs each call and serves the route that receives it
([Calls over HTTP](/en/reference/rpc-http)).

On this page, `analytics` asks `iam` for the permissions of Ada, user 42, with the `Grants` message:

```
analytics                                   iam
    │                                        │
    │  rpc::send(Grants { user_id: 42 })     │
    │  POST /iam/rpc/1/grants, signed ──────►│
    │                                        │  the grants function reads
    │                                        │  Ada's permissions
    │◄───── ["analytics.signups.read"] ──────┤
    │                                        │
    │  rpc::send returns Some([…])           │
```

## Sending a call

```rust
// The call IamClient::grants makes, before it remembers the answer.
use archipelago::rpc;
use common::iam::rpc::Grants;

pub async fn grants(user_id: i64) -> laravel::Result<Option<Vec<String>>> {
    rpc::send(Grants { user_id }).await
}
```

`rpc::send` checks the message's rules, sends it to the service the message names and returns its
answer: `Some(answer)`, or `None` when the called service answers that it has nothing to return. A call
that doesn't get through returns an error ([when it fails](#when-it-fails)). To remember the answer
instead of calling every time, add `.remember(key, duration)` before `.await`
([remembering an answer](#remembering-an-answer)).

## Writing the message

A call is a message: a structure that derives `Message` and carries `#[rpc]`. The called service
publishes it in `common`, so that its callers can send it. `#[rpc]` says who answers and what it
returns:

| Option | Required | Role | Without it |
|---|---|---|---|
| `service` | yes | the service that answers | compile error |
| `answer` | yes | the answer's type | compile error |
| `name` | no | the message's name on the wire | the structure's name in kebab case |
| `version` | no | the contents' version, from 1 | `1` |

`service` takes a string or a constant, such as `Service::Iam.name()`. Without `name`,
`FindUserByToken` is called `find-user-by-token` on the wire. The `laravel::validation` rules set on
the fields are checked before sending: a message that breaks them isn't sent.

At `iam`, `Grants` asks for a user's permissions, and the answer is the list of their names, such as
`["analytics.signups.read"]`:

```rust
use laravel::validation::Validate;
use archipelago::rpc::Message;
use serde::{Deserialize, Serialize};

use crate::foundation::enums::Service;

// Permissions granted by the user's roles.
#[derive(Message, Serialize, Deserialize, Validate)]
#[rpc(service = Service::Iam.name(), answer = Vec<String>)]
pub struct Grants {
    #[validate(min_value(1))]
    pub user_id: i64,
}
```

## Answering it

The called service answers with an async function marked `#[answers]`. It takes the message as its only
parameter and returns `laravel::Result<Option<Answer>>`, where `Answer` is the message's `answer`
type. The package finds the function at startup and serves the route that receives it: the service
writes no route.

- **`Some(answer)`** reaches the caller as `Some(answer)`; **`None`** reaches it as `None`.
- **One function per message and version**: if two functions answer the same message, the service
  refuses to start and names both.
- **On arrival too**, the package checks the message's rules before calling the function: a call
  written in another language that breaks them is refused.
- **`callers`, required**, names the services allowed to call this function:
  `#[answers(callers = [Service::Analytics.name()])]`. Another service, even declared and with a valid
  signature, gets 403 ([the calls' signature](/en/reference/configuration#the-calls-signature)).
- **`interceptors = [...]`** adds interceptors to this answer only
  ([interceptors](#interceptors)).

At `iam`, the function reads the permissions given by the user's roles, with `iam`'s `Permission`,
`Role` and `User` models (in `examples/services/iam/src/models`):

```rust
use common::foundation::enums::Service;
use common::iam::rpc::Grants;
use laravel::model::Relation;
use archipelago::rpc::answers;

use crate::models::{Permission, Role, User};

#[answers(callers = [Service::Analytics.name()])]
pub async fn grants(message: Grants) -> laravel::Result<Option<Vec<String>>> {
    let names = Permission::query()
        .has_where(Permission::roles, Role::users.exists_where(User::id.eq(message.user_id)))
        .order_by(Permission::name)
        .pluck(Permission::name)
        .await?;

    Ok(Some(names))
}
```

A user without a role gets an empty list: they have no permission.

## Where the called service answers

The caller declares the address of each service it calls, in its configuration file. Only the called
services need an address: `analytics` reads `iam`'s events without having to reach it for that.

```rust
use common::foundation::enums::Service;
use laravel::config::{Config, Env};
use archipelago_rpc_http::config::RpcHttp;

pub fn archipelago(config: &mut Config, env: &Env) {
    config
        .section_mut::<RpcHttp>()
        .service(Service::Iam.name(), env.require::<String>("IAM_HOST"));
}
```

Without `IAM_HOST`, `analytics` doesn't start.

`iam` receives calls on `RPC_HTTP_HOST` and `RPC_HTTP_PORT`, separate from its web server's address:
put `RPC_HTTP_HOST` on the internal network's interface
([the internal call server](/en/reference/rpc-http#the-internal-call-server)). `analytics` then sets
`IAM_HOST` to `iam`'s internal address, such as `http://10.0.0.5:9001`.

In production, Laravel Rust's web server refuses a request whose `Host` header isn't its `APP_URL`'s
host. The call server doesn't read that header: only the signature decides whether a call is accepted.
The exact format of a call is in [Calls over HTTP](/en/reference/rpc-http#on-the-wire).

## Remembering an answer

`.remember(key, duration)` returns the answer remembered under `key` if there is one. Otherwise, it
sends the call, remembers the answer for `duration` and returns it. It needs the `distributed-cache`
feature of `laravel-archipelago`.

- **The answer is remembered in the type the message declares**: the remembered JSON is the call's.
- **An empty list is remembered too**; a missing answer (`None`) isn't.
- **A remembered value that no longer reads** as the message's type, because a deploy changed that
  type, makes the call be sent again.
- **The store**: the answer goes to the `distributed` cache store, which the package adds with the
  `distributed-cache` feature. That store reads its Redis connection's name in
  `DISTRIBUTED_CACHE_CONNECTION` (`default` without it), as Laravel's `redis` store reads
  `REDIS_CACHE_CONNECTION`. Unlike Laravel's `redis` store, it doesn't write the application's prefix
  before the key: the `iam:grants:42` key is the same at the caller that remembers and at the called
  service that erases.
- **Another connection**: `.connection(name).remember(key, duration)` remembers on the `name` Redis
  connection.
- **Erasing**: the service that knows an answer is stale erases it with
  `cache::store("distributed")?.forget(key)`.
- **In Redis**, the answer is kept as JSON of the message's answer type, under the chosen key, preceded
  by `DISTRIBUTED_CACHE_PREFIX` (empty by default). A program written in another language reads and
  erases it the same way: `GET iam:grants:42`, `DEL iam:grants:42`.

Remember what is read often and changes rarely. Don't remember what must be exact on every request: a
token that was just revoked must stop working immediately.

In the example, `IamClient::grants` remembers a user's permission list for 7 days, under the
`iam:grants:{id}` key that `IamCacheKey` gives. `iam` erases that answer when the user's roles change
([Permissions](/en/use-cases/access-control)):

```rust
use archipelago::rpc;
use laravel::time::ToSpan;

use crate::iam::IamCacheKey;
use crate::iam::rpc::Grants;

pub struct IamClient;

impl IamClient {
    pub async fn grants(user_id: i64) -> laravel::Result<Vec<String>> {
        let grants = rpc::send(Grants { user_id })
            .remember(IamCacheKey::grants(user_id).as_str(), 7.days())
            .await?;

        Ok(grants.unwrap_or_default())
    }

    pub async fn has_permission(user_id: i64, permission: &str) -> laravel::Result<bool> {
        Ok(Self::grants(user_id).await?.iter().any(|granted| granted == permission))
    }
}
```

To write or erase on another connection than the `distributed` store's, a service declares a
`distributed` store on that connection, with
`StoreConfig::custom("distributed").settings(DistributedStore::new().connection(name))`, and uses it
by its name, like any Laravel store. That is what `iam` does for the Redis the gateway reads
([the gateway module](/en/use-cases/authentication)).

## Changing a message

The caller and the called service aren't deployed at the same instant. An extra optional field bothers
no one: the old callers don't send it and the version stays the same. If you add a required field,
rename or remove one, or change its meaning, an already deployed caller would send a question the called
service no longer understands. Then write a new version next to the old one, with `version` and the
same `name`. Here, version 2 of `Grants` only asks for the permissions of one service:

```rust
use laravel::validation::Validate;
use archipelago::rpc::Message;
use serde::{Deserialize, Serialize};

use crate::foundation::enums::Service;

// Version 1 returned permissions for every service.
#[derive(Message, Serialize, Deserialize, Validate)]
#[rpc(service = Service::Iam.name(), name = "grants", version = 2, answer = Vec<String>)]
pub struct GrantsV2 {
    #[validate(min_value(1))]
    pub user_id: i64,
    #[validate(required)]
    pub service: String,
}
```

`name = "grants"` keeps the address of the first version: without it, the address would come from the
structure's name, `grants-v2`. Version 1 answers `POST /iam/rpc/1/grants`, version 2
`POST /iam/rpc/2/grants`.

`iam` answers both, with one `#[answers]` function each, as long as callers use the first one. Deploy
the called service first, the callers afterwards.

## When it fails

| Situation | What the caller gets |
|---|---|
| the message doesn't pass its rules | 422, before anything is sent |
| no answer within 2 seconds | 503 |
| `RPC_BREAKER_FAILURE_COUNT` failures in a row, when that setting is on | immediate 503 |
| message or version unknown to the called service | 500 |
| wrong private key or unauthorised caller | 500 |
| called service's address missing | the caller doesn't start |

A call is never retried automatically: if the first attempt reached the called service but the answer
didn't come back, retrying it would run the action twice.

## Interceptors

An interceptor implements `RpcInterceptor`. Its `outgoing` method runs on the way out and can change
the call, for example its headers. Its `incoming` method runs on arrival, before the `#[answers]`
function, and can refuse the call. The interceptor receives the called service's name, the message, the
version, the contents and the headers.

A service enables an interceptor for all its calls and answers with `with_interceptors`, or for a
single answer with `#[answers(callers = [...], interceptors = [...])]`, which only acts on arrival. An empty list,
`#[answers(callers = [...], interceptors = [])]`, adds no interceptor to that answer; the whole service's interceptors
stay active. The package provides one, active only when a service adds it: `PropagateContext`.

The package also puts in the headers of each outgoing call a random identifier, `call-id`, signed with
the rest: an interceptor or an `#[answers]` function can read it to recognise the call.

### Carrying the context

The `PropagateContext` interceptor does what Laravel does for a queued job: the call takes along the
values of the caller's Laravel context. Without it, the answer runs in the called service's context,
which doesn't hold the caller's values.

On the way out, `PropagateContext` adds each value written with `context::add` to the call's headers,
under the key `context.<name>`. On arrival, it stores these values in the called service's context,
before the `#[answers]` function. Values written with `context::add_hidden` stay in the service.

In the example, `analytics`'s `set_locale` middleware stores the user's language in the context:
`context::add("locale", "fr")`. Every log line of `analytics` then carries `locale=fr`, and with
`PropagateContext`, so do `iam`'s while it answers:

```
analytics                                   iam
    │                                        │
    │  context::add("locale", "fr")          │
    │                                        │
    │  PropagateContext, on the way out:     │
    │  header context.locale = "fr"          │
    │                                        │
    │  Grants { user_id: 42 } ──────────────►│
    │                                        │  PropagateContext, on arrival:
    │                                        │  context::add("locale", "fr")
    │                                        │
    │                                        │  grants reads "fr";
    │                                        │  iam's logs carry locale=fr
```

Each service enables it for the whole service, the caller as well as the one that answers. Placed on a
single answer, with `#[answers(callers = [...], interceptors = [...])]`, it would only run on arrival and would send
nothing on the way out.

```rust
use laravel::Application;
use laravel::foundation::ApplicationBuilder;
use archipelago::rpc::PropagateContext;
use archipelago::{ArchipelagoServiceProvider, WithInterceptors};

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_providers(|providers| {
            providers.add(ArchipelagoServiceProvider);
        })
        .with_interceptors(|interceptors| {
            interceptors.rpc(|rpc| {
                rpc.append(PropagateContext);
            });
        })
}
```

Each `context.*` value is a JSON text, signed with the rest of `X-Rpc-Context`: a value changed on
the way makes the call refused. An object travels as well as a text or a number. A client written in
another language encodes each value as JSON to send it and decodes it to read it, for example in Go:

```go
// Send the caller's locale with the call.
locale, _ := json.Marshal("fr")
context := map[string]string{"call-id": id, "context.locale": string(locale)}
```

## Testing

`rpc::fake()` replaces the called service during the test: the tested service sends its calls as in
production, and a function of the test answers instead of `iam`.

```rust
// Ada (42) is an analyst; anyone else has no role.
fn grants(message: &Grants) -> Option<Vec<String>> {
    Some(match message.user_id {
        42 => vec!["analytics.signups.read".to_owned()],
        _ => vec![],
    })
}

let calls = rpc::fake().await;
calls.answer::<Grants>(grants);
```

- The message is checked by its rules before leaving: `Grants { user_id: 0 }` gives 422 and the test's
  function isn't called.
- Interceptors see the call on the way out, as in production.
- A message without a planned answer fails the test, with its name and contents.
- `assert_sent`, `assert_not_sent`, `assert_sent_count` and `assert_nothing_sent` check what was sent;
  `sent()` returns the sent calls, with their headers.
- `answer` also accepts a fixed answer, a series of answers, `rpc::sequence()`, or a service that is
  down, `rpc::unavailable()`. An exhausted series fails the call; `when_empty(answer)` gives the answer
  to return afterwards.
- The fake remembers no answer: a remembered answer lives in the `distributed` store. So that each test
  starts with an empty cache and without Redis, the test service replaces that store with the memory
  store, `config.cache.add_store("distributed", StoreConfig::Memory)`.

## Next

- **In the example project**: [Permissions](/en/use-cases/access-control) shows how `analytics` checks a
  permission with `Grants`, and how `iam` erases the remembered answer.
- **A call's format on the wire**, for a program written in another language:
  [Calls over HTTP](/en/reference/rpc-http#on-the-wire).
