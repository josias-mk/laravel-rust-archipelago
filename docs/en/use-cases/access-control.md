# Controlling access by role

## The need

`analytics` only shows its figures to a user who has the `analytics.signups.read` permission. Roles and
their permissions belong to `iam`. `analytics` must therefore ask `iam` for them, without calling it on
every request, and see a removed role right away.

```
analytics                       shared Redis                      iam
    │                               │                              │
    │  iam:grants:42? ─────────────►│                              │
    │                               │                              │
    │  found:                       │                              │
    │◄────── the permissions ───────┤                              │
    │                               │                              │
    │  missing:                     │                              │
    │  Grants { user_id: 42 } ────────────────────────────────────►│
    │◄─────────────────────────────────────── the permissions ─────┤
    │  remembers them 7 days ──────►│                              │
    │                               │                              │
    │                               │           Ada's roles change │
    │                               │◄── erases iam:grants:42 ─────┤
```

## What the package provides

- **A call**: the `Grants` message and `iam`'s `#[answers]` function ([calls](/en/talk/calls)).
- **A remembered answer** under a key the caller and `iam` share, without an application prefix
  ([remembering an answer](/en/talk/calls#remembering-an-answer)).

The authorization policy is Laravel Rust's.

## The steps

**1. A shared key.** `iam` publishes in the shared library the function that builds the answer's key,
so that the caller that remembers and `iam` that erases use the same one: `iam:grants:42`.

**2. `analytics` asks and remembers.** A user's permissions are remembered for 7 days:

```rust
let grants = rpc::send(Grants { user_id })
    .remember(IamCacheKey::grants(user_id).as_str(), 7.days())
    .await?
    .unwrap_or_default();

let allowed = grants.iter().any(|granted| granted == "analytics.signups.read");
```

**3. A policy decides.** The statistics read policy allows the user when the list holds the permission,
and refuses with 403 otherwise.

**4. `iam` erases the answer when the roles change.** The action that gives or removes a role erases the
user's remembered answer; `analytics`'s next request asks `iam` again:

```rust
user.roles().attach(role_id).await?;
cache::store("distributed")?.forget(IamCacheKey::grants(user.id).as_str()).await?;
```

| Request to `analytics` | Answer |
|---|---|
| permission held | 200 |
| permission missing | 403 |
| `iam` stopped, answer already remembered | 200 |
| `iam` stopped, nothing remembered | 503 |

## The complete code

In the repository: `examples/common/src/iam/services/iam_client.rs`,
`examples/services/analytics/src/policies/signup.rs` and
`examples/services/iam/src/actions/assign_role.rs`.
