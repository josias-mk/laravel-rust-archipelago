use std::collections::HashMap;
use std::sync::{LazyLock, PoisonError, RwLock};
use std::time::Duration;

use ed25519_dalek::{
    PUBLIC_KEY_LENGTH, SECRET_KEY_LENGTH, SIGNATURE_LENGTH, Signer, SigningKey, Verifier, VerifyingKey,
};
use laravel::time::Timestamp;
use rand_core::OsRng;

use crate::Archipelago;

// what a signature starts with, so that it can't be taken for a signature of anything else
const DOMAIN: &[u8] = b"archipelago-rpc-v1";

// What a call's signature covers besides its caller and its time: the transport's route for the message, the
// body and the headers, exactly as they travel.
pub struct Signed<'a> {
    pub route: &'a str,
    pub body: &'a str,
    pub context: &'a str,
}

// The signature a call travels with: who signs, when, and the Ed25519 signature in hex.
pub struct Signature {
    pub caller: String,
    pub timestamp: String,
    pub value: String,
}

// A caller whose signature checked out; only `Signature::verify` makes one.
pub struct Caller(String);

impl Caller {
    pub fn name(&self) -> &str {
        &self.0
    }
}

impl Signature {
    // signed by this service, now, with RPC_SIGN_KEY
    pub fn of(signed: &Signed) -> laravel::Result<Self> {
        let config = laravel::config();
        let archipelago = config.section::<Archipelago>();
        let key = archipelago
            .rpc_sign_key
            .as_deref()
            .ok_or_else(|| laravel::Error::msg("RPC_SIGN_KEY is required to send calls"))?;

        Self::by(key, &archipelago.name, laravel::now().timestamp().as_second(), signed)
    }

    // signed by `caller` with its key, for a client that isn't this service
    pub fn by(key: &str, caller: &str, timestamp: i64, signed: &Signed) -> laravel::Result<Self> {
        let timestamp = timestamp.to_string();
        let value = signing_key(key)?.sign(&message(caller, &timestamp, signed));

        Ok(Self {
            caller: caller.to_owned(),
            timestamp,
            value: hex::encode(value.to_bytes()),
        })
    }

    // the caller, when its signed time is within RPC_TIMESTAMP_TOLERANCE of this clock, with the key this service
    // registered for it by `Archipelago::caller`; 403 otherwise
    pub fn verify(&self, signed: &Signed) -> laravel::Result<Caller> {
        let config = laravel::config();
        let archipelago = config.section::<Archipelago>();
        let refused = || laravel::abort(403);
        let key = archipelago.caller_key(&self.caller).ok_or_else(refused)?;
        if !is_recent(&self.timestamp, Duration::from(archipelago.rpc_timestamp_tolerance)) {
            return Err(refused());
        }
        if !is_signed_by(key, &self.caller, &self.timestamp, signed, &self.value) {
            return Err(refused());
        }

        Ok(Caller(self.caller.clone()))
    }
}

// a new pair: the signing key stays with its service, the verifying key goes to the services it calls
pub fn generate() -> (String, String) {
    let key = SigningKey::generate(&mut OsRng);

    (hex::encode(key.to_bytes()), hex::encode(key.verifying_key().to_bytes()))
}

// a key built from its hex once, then reused by every call: building a signing key costs more than signing
static SIGNING_KEYS: LazyLock<RwLock<HashMap<String, SigningKey>>> = LazyLock::new(RwLock::default);
static VERIFYING_KEYS: LazyLock<RwLock<HashMap<String, VerifyingKey>>> = LazyLock::new(RwLock::default);

// RPC_SIGN_KEY and the keys of the callers, built once at the start rather than at the first call
pub(crate) fn check(archipelago: &Archipelago) -> laravel::Result<()> {
    if let Some(key) = &archipelago.rpc_sign_key {
        signing_key(key)?;
    }
    for (name, key) in archipelago.callers() {
        verifying_key(key).map_err(|error| laravel::Error::msg(format!("the key of the caller `{name}`: {error}")))?;
    }

    Ok(())
}

fn signing_key(key: &str) -> laravel::Result<SigningKey> {
    built(&SIGNING_KEYS, key, || {
        Ok(SigningKey::from_bytes(&decode::<SECRET_KEY_LENGTH>(
            key,
            "RPC_SIGN_KEY",
        )?))
    })
}

fn verifying_key(key: &str) -> laravel::Result<VerifyingKey> {
    built(&VERIFYING_KEYS, key, || {
        VerifyingKey::from_bytes(&decode::<PUBLIC_KEY_LENGTH>(key, "a caller's key")?)
            .map_err(|_| laravel::Error::msg("a caller's key isn't an Ed25519 key"))
    })
}

fn built<K: Clone>(
    keys: &RwLock<HashMap<String, K>>,
    key: &str,
    build: impl FnOnce() -> laravel::Result<K>,
) -> laravel::Result<K> {
    if let Some(built) = keys.read().unwrap_or_else(PoisonError::into_inner).get(key) {
        return Ok(built.clone());
    }
    let built = build()?;
    keys.write()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(key.to_owned(), built.clone());

    Ok(built)
}

fn decode<const N: usize>(key: &str, what: &str) -> laravel::Result<[u8; N]> {
    hex::decode(key)
        .ok()
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or_else(|| laravel::Error::msg(format!("{what} must be {N} bytes in hex")))
}

fn is_signed_by(key: &str, caller: &str, timestamp: &str, signed: &Signed, value: &str) -> bool {
    let (Ok(key), Some(value)) = (
        verifying_key(key),
        hex::decode(value)
            .ok()
            .and_then(|bytes| <[u8; SIGNATURE_LENGTH]>::try_from(bytes).ok()),
    ) else {
        return false;
    };

    key.verify(
        &message(caller, timestamp, signed),
        &ed25519_dalek::Signature::from_bytes(&value),
    )
    .is_ok()
}

// each field after its length, so that no field can borrow bytes from the next one
fn message(caller: &str, timestamp: &str, signed: &Signed) -> Vec<u8> {
    let mut message = DOMAIN.to_vec();
    for field in [caller, timestamp, signed.route, signed.body, signed.context] {
        message.extend_from_slice(&(field.len() as u64).to_be_bytes());
        message.extend_from_slice(field.as_bytes());
    }

    message
}

// signed less than `ttl` ago, or that far ahead, for clocks a little apart
fn is_recent(timestamp: &str, ttl: Duration) -> bool {
    let Some(signed_at) = timestamp
        .parse::<i64>()
        .ok()
        .and_then(|seconds| Timestamp::from_second(seconds).ok())
    else {
        return false;
    };

    laravel::now().timestamp().duration_since(signed_at).unsigned_abs() <= ttl
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRANTS: Signed = Signed {
        route: "/iam/rpc/1/grants",
        body: r#"{"payload":{"user_id":42}}"#,
        context: r#"{"call-id":"a"}"#,
    };

    #[test]
    fn analytics_s_signature_holds_for_its_own_call_only() {
        let (key, verifying) = generate();
        let signature = Signature::by(&key, "analytics", 1_794_050_000, &GRANTS).expect("a valid key");
        let at = |caller: &str, timestamp: &str, signed: &Signed| {
            is_signed_by(&verifying, caller, timestamp, signed, &signature.value)
        };

        assert!(at("analytics", "1794050000", &GRANTS));
        assert!(!at("gateway", "1794050000", &GRANTS));
        assert!(!at("analytics", "1794050001", &GRANTS));
        assert!(!at(
            "analytics",
            "1794050000",
            &Signed {
                route: "/iam/rpc/1/roles",
                ..GRANTS
            }
        ));
        assert!(!at(
            "analytics",
            "1794050000",
            &Signed {
                body: r#"{"payload":{"user_id":7}}"#,
                ..GRANTS
            }
        ));
        assert!(!at(
            "analytics",
            "1794050000",
            &Signed {
                context: r#"{"call-id":"b"}"#,
                ..GRANTS
            }
        ));

        let (_, other) = generate();
        assert!(!is_signed_by(
            &other,
            "analytics",
            "1794050000",
            &GRANTS,
            &signature.value
        ));
    }

    // the vector the Go gateway's test checks too: both sign the same bytes
    #[test]
    fn the_gateway_signs_the_bytes_the_package_signs() {
        let key = "1111111111111111111111111111111111111111111111111111111111111111";
        let signed = Signed {
            route: "/iam/rpc/1/find-user-by-token",
            body: r#"{"payload":{"token":"k3J"}}"#,
            context: r#"{"call-id":"a"}"#,
        };

        let signature = Signature::by(key, "gateway", 1_794_050_000, &signed).expect("a valid key");

        assert_eq!(
            signature.value,
            "a434275b84e45a79acd61b4632060842d59eb058a74c8145d29ee6c8d7a48f59\
             c3fc680ce736f8c28d501101adab4a514feedcbf64503b8819b21983a8741009"
        );
    }
}
