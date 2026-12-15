# Welcoming a new user

## The need

When Ada signs up at `iam`, `notifications` sends her a welcome mail, in her language. `iam` must not know
`notifications`, and the mail must go out even if `iam` stops in the meantime. Delivered twice, the
signup must not send two mails.

```
iam                        stream                       notifications
 │                            │                               │
 │  one transaction: Ada,     │                               │
 │  her copy announcement,    │                               │
 │  UserRegistered            │                               │
 │                            │                               │
 │  after the commit:         │                               │
 │  the copy announcement ───►│                               │
 │  UserRegistered ──────────►│                               │
 │                            │  the announcement ───────────►│  the package writes Ada's copy
 │                            │  UserRegistered ─────────────►│  send_welcome reads Ada in the copy
 │                            │                               │  and queues the mail
```

## What the package provides

- **An event** announced in the signup transaction, sent after it commits ([events](/en/talk/events)).
- **The copy of the users** at `notifications`, to read Ada's name, address and language without
  calling `iam` ([copies](/en/talk/copies)).
- **`HandleOnce`**, which sets aside a second delivery of the same event.

## The steps

**1. `iam` announces the signup.** The action writes Ada and announces `UserRegistered` in the same
transaction. The `User` model carries `#[shadowed(UserShadow)]`: its creation also announces Ada's copy,
before the event, on the same stream.

```rust
db::transaction(async |_tx| {
    let user = create!(User { name, email, password, locale }).await?;
    UserRegistered { user_id: user.id }.emit().await?;

    Ok(user)
})
.await
```

**2. `notifications` keeps the copy.** One configuration line is enough: `keep::<UserShadow>()`. The
consumer writes Ada's copy before handling `UserRegistered`.

**3. `notifications` sends the mail.** The handler reads Ada in the copy and queues the mail:

```rust
#[stream_handler(interceptors = [HandleOnce])]
pub async fn send_welcome(event: UserRegistered) -> laravel::Result<()> {
    let user = UserShadow::find_or_fail(event.user_id).await?;

    mail::to(&user.email)
        .queue(Welcome { name: user.name.clone(), locale: user.locale })
        .await
}
```

To keep the copy-then-signup order with several `notifications` processes, enable
`EVENT_STREAM_CONSUMER_SINGLE_ACTIVE=true`.

## The complete code

In the repository: `examples/services/iam/src/actions/register_user.rs`,
`examples/services/notifications/src/handlers/send_welcome.rs` and
`examples/services/notifications/src/config/archipelago.rs`.
