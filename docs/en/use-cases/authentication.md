# Authenticating at the entrance

## The need

The client sends a token with each request. Only the gateway must check it: the services never read
the token, and they trust the identity the gateway passes on to them.

```
client                gateway (Go)                  iam                   analytics
  │                        │                         │                        │
  │  Bearer <token> ──────►│                         │                        │
  │                        │  FindUserByToken ──────►│                        │
  │                        │◄──────────── 42 ────────┤                        │
  │                        │  (nothing for an unknown token)                  │
  │                        │                         │                        │
  │                        │  the request, with signed X-Identity ───────────►│
  │                        │                         │                        │  checks the signature,
  │                        │                         │                        │  finds Ada in its copy
```

## What the package provides

- **A call** from a program written in Go: the signed format of a call is documented
  ([a call written in another language](/en/reference/rpc-http#a-call-written-in-another-language)).
- **A remembered answer** in a Redis the gateway reads, so as not to call `iam` on every request
  ([remembering an answer](/en/talk/calls#remembering-an-answer)).
- **The copy of the users** at each service, to find the user without calling `iam`
  ([copies](/en/talk/copies)).

The signature of `X-Identity` and the check in each service are written by the project, not by the
package.

## The steps

**1. `iam` answers `FindUserByToken`.** The message gives the token, the answer is its owner's
identifier, or `None` for an unknown or expired token:

```rust
#[derive(Message, Serialize, Deserialize, Validate)]
#[rpc(service = "iam", answer = i64)]
pub struct FindUserByToken {
    #[validate(required)]
    pub token: String,
}
```

At `iam`, the function that answers it also remembers the answer in the gateway's Redis, until the
token ends: the gateway reads it directly the next time.

**2. The gateway checks the token.** It first reads the remembered answer; otherwise, it sends
`FindUserByToken` to `iam`, signed as `gateway` with its `RPC_SIGN_KEY`; `iam` checks it with
`RPC_GATEWAY_VERIFY_KEY`, and `FindUserByToken` accepts the gateway only. For an owner found, it signs `X-Identity` with
`GATEWAY_SECRET`: a `{sub, exp}` content in base64url, followed by its HMAC-SHA256 signature.

**3. Each service finds the user.** A Laravel Rust guard (`RequestGuard`) checks the signature of
`X-Identity`, then looks the user up in the copy:

```rust
impl RequestGuard for TrustedIdentity {
    type User = UserShadow;

    async fn user(&self, request: &Request) -> laravel::Result<Option<UserShadow>> {
        let Some(id) = request.header("x-identity").and_then(verified_user_id) else {
            return Ok(None);
        };

        UserShadow::find(id).await
    }
}
```

A route is protected with `Authenticate::via::<TrustedIdentity>()`.

| Request to `analytics` | Answer |
|---|---|
| without `X-Identity`, forged or expired | 401 |
| user missing from the copy | 401 |
| valid identity | the request goes on, with the user found |

## The complete code

In the repository: `examples/gateway/plugins/auth` (the gateway in Go),
`examples/services/iam/src/rpc/find_user_by_token.rs` and `examples/common/src/foundation/auth` (the
signature and the guard).
