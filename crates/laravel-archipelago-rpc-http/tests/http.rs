use std::future::IntoFuture;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};

use ed25519_dalek::{Signer, SigningKey};
use laravel::Application;
use laravel::config::{Config, Env};
use laravel::foundation::ApplicationBuilder;
use laravel::http::client;
use laravel::testing::MakesConsoleRequests;
use laravel::time::ToSpan;
use laravel::validation::Validate;
use archipelago::config::Archipelago;
use archipelago::rpc::auth::generate;
use archipelago::rpc::{self, Message, Unavailable, answers};
use archipelago::ArchipelagoServiceProvider;
use archipelago_rpc_http::RpcHttpServiceProvider;
use archipelago_rpc_http::config::RpcHttp;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

const IAM: &str = "iam";
const ANALYTICS: &str = "analytics";
const GATEWAY: &str = "gateway";

// each caller's signing and verifying keys, drawn once for the whole test binary; iam knows both callers
static ANALYTICS_KEYS: LazyLock<(String, String)> = LazyLock::new(generate);
static GATEWAY_KEYS: LazyLock<(String, String)> = LazyLock::new(generate);

#[derive(Debug, Message, Serialize, Deserialize, Validate)]
#[rpc(service = IAM, answer = Vec<String>)]
struct Grants {
    #[validate(min_value(1))]
    user_id: i64,
}

// iam: Ada (42) is an analyst, Bob (7) has no role, nobody else exists; only analytics may ask
#[answers(callers = [ANALYTICS])]
async fn grants(message: Grants) -> laravel::Result<Option<Vec<String>>> {
    Ok(match message.user_id {
        42 => Some(vec!["analytics.signups.read".to_owned()]),
        7 => Some(vec![]),
        _ => None,
    })
}

#[tokio::test]
async fn analytics_asks_iam_for_the_permissions_of_ada_and_bob() -> laravel::Result<()> {
    let (iam, _server) = serve_iam().await;
    let analytics = analytics(&iam, []);

    let (ada, bob, nobody) = analytics
        .scope(async || {
            (
                rpc::send(Grants { user_id: 42 }).await,
                rpc::send(Grants { user_id: 7 }).await,
                rpc::send(Grants { user_id: 99 }).await,
            )
        })
        .await;

    assert_eq!(ada?, Some(vec!["analytics.signups.read".to_owned()]));
    assert_eq!(bob?, Some(vec![]));
    assert_eq!(nobody?, None);

    Ok(())
}

#[tokio::test]
async fn a_call_written_by_hand_follows_the_documented_format() {
    let (iam, _server) = serve_iam().await;
    let analytics = analytics(&iam, []);
    let now = || laravel::now().timestamp().as_second();

    let statuses = analytics
        .scope(async || {
            let ada = json!({ "user_id": 42 });
            let first = post(&iam, "grants", &ada, "call-1", now()).await;
            let answer: Value = first.json().expect("iam answers JSON");

            (
                first.status().as_u16(),
                answer,
                post(&iam, "grants", &ada, "call-1", now()).await.status().as_u16(),
                post(&iam, "grants", &ada, "call-2", now() - 120)
                    .await
                    .status()
                    .as_u16(),
                post(&iam, "grants", &json!({ "user_id": 99 }), "call-3", now())
                    .await
                    .status()
                    .as_u16(),
                post(&iam, "grants", &json!({ "user_id": 0 }), "call-4", now())
                    .await
                    .status()
                    .as_u16(),
                post(&iam, "roles", &ada, "call-5", now()).await.status().as_u16(),
                client::post(format!("{iam}/iam/rpc/1/grants"))
                    .body(json!({ "payload": ada }).to_string(), "application/json")
                    .await
                    .expect("iam answers")
                    .status()
                    .as_u16(),
            )
        })
        .await;

    assert_eq!(
        statuses,
        (200, json!(["analytics.signups.read"]), 200, 403, 404, 422, 400, 403)
    );
}

#[tokio::test]
async fn the_gateway_signs_its_own_calls_but_may_not_ask_for_grants() {
    let (iam, _server) = serve_iam().await;
    let ada = json!({ "user_id": 42 });

    let status = analytics(&iam, [])
        .scope(async || {
            post_as(&iam, &ada, "call-6", (GATEWAY, &GATEWAY_KEYS.0), GATEWAY)
                .await
                .status()
                .as_u16()
        })
        .await;

    assert_eq!(status, 403);
}

#[tokio::test]
async fn the_gateway_signing_under_analytics_name_is_refused() {
    let (iam, _server) = serve_iam().await;
    let ada = json!({ "user_id": 42 });

    let status = analytics(&iam, [])
        .scope(async || {
            post_as(&iam, &ada, "call-7", (GATEWAY, &GATEWAY_KEYS.0), ANALYTICS)
                .await
                .status()
                .as_u16()
        })
        .await;

    assert_eq!(status, 403);
}

#[tokio::test]
async fn a_service_signing_with_another_key_is_refused() {
    let (iam, _server) = serve_iam().await;
    let analytics = analytics(&iam, [("RPC_SIGN_KEY", GATEWAY_KEYS.0.as_str())]);

    let error = analytics
        .scope(async || rpc::send(Grants { user_id: 42 }).await)
        .await
        .expect_err("iam refuses the signature");

    assert_eq!(error.status().as_u16(), 500);
    assert!(error.to_string().contains("403"), "{error}");
}

#[tokio::test]
async fn iam_down_answers_503() {
    let iam = {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("a free port");

        format!("http://{}", listener.local_addr().expect("an address"))
    };
    let analytics = analytics(&iam, []);

    let error = analytics
        .scope(async || rpc::send(Grants { user_id: 42 }).await)
        .await
        .expect_err("nobody listens");

    assert!(error.is::<Unavailable>(), "{error}");
    assert_eq!(error.status().as_u16(), 503);
}

#[tokio::test]
async fn iam_too_slow_answers_503() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a free port");
    let iam = format!("http://{}", listener.local_addr().expect("an address"));
    let _server = tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((connection, _)) = listener.accept().await {
            held.push(connection);
        }
    });
    let analytics = analytics(&iam, [("RPC_TIMEOUT", "1")]);

    let error = analytics
        .scope(async || rpc::send(Grants { user_id: 42 }).await)
        .await
        .expect_err("iam never answers");

    assert_eq!(error.status().as_u16(), 503);
}

#[tokio::test]
async fn by_default_every_call_reaches_iam_even_after_failures() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a free port");
    let iam = format!("http://{}", listener.local_addr().expect("an address"));
    let attempts = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&attempts);
    let _server = tokio::spawn(async move {
        while let Ok((connection, _)) = listener.accept().await {
            counted.fetch_add(1, Ordering::SeqCst);
            drop(connection);
        }
    });
    let analytics = analytics(&iam, []);

    analytics
        .scope(async || {
            for _ in 0..7 {
                let _ = rpc::send(Grants { user_id: 42 }).await;
            }
        })
        .await;

    assert_eq!(attempts.load(Ordering::SeqCst), 7);
}

#[tokio::test]
async fn after_five_failures_iam_is_put_aside() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a free port");
    let iam = format!("http://{}", listener.local_addr().expect("an address"));
    let attempts = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&attempts);
    let _server = tokio::spawn(async move {
        while let Ok((connection, _)) = listener.accept().await {
            counted.fetch_add(1, Ordering::SeqCst);
            drop(connection);
        }
    });
    let analytics = analytics(&iam, [("RPC_BREAKER_FAILURE_COUNT", "5")]);

    let statuses = analytics
        .scope(async || {
            let mut statuses = Vec::new();
            for _ in 0..7 {
                let error = rpc::send(Grants { user_id: 42 }).await.expect_err("iam fails");
                statuses.push(error.status().as_u16());
            }

            statuses
        })
        .await;

    assert_eq!(statuses, vec![503; 7]);
    assert_eq!(attempts.load(Ordering::SeqCst), 5);
}

#[tokio::test]
async fn once_put_aside_iam_is_tried_again_by_a_single_call() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a free port");
    let iam = format!("http://{}", listener.local_addr().expect("an address"));
    let attempts = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&attempts);
    let _server = tokio::spawn(async move {
        while let Ok((connection, _)) = listener.accept().await {
            counted.fetch_add(1, Ordering::SeqCst);
            drop(connection);
        }
    });
    let analytics = analytics(&iam, [("RPC_BREAKER_FAILURE_COUNT", "5")]);

    analytics
        .scope(async || {
            for _ in 0..5 {
                let _ = rpc::send(Grants { user_id: 42 }).await;
            }
        })
        .await;
    analytics.travel(11.seconds());
    let (first, second, third) = analytics
        .scope(async || {
            tokio::join!(
                rpc::send(Grants { user_id: 42 }).into_future(),
                rpc::send(Grants { user_id: 7 }).into_future(),
                rpc::send(Grants { user_id: 99 }).into_future(),
            )
        })
        .await;

    for error in [first, second, third].map(|answer| answer.expect_err("iam is still down")) {
        assert!(error.is::<Unavailable>(), "{error}");
        assert_eq!(error.status().as_u16(), 503);
    }
    assert_eq!(attempts.load(Ordering::SeqCst), 6);
}

fn service(name: &str) -> ApplicationBuilder {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("SERVICE_NAME", name),
            ("EVENT_STREAM_TRANSPORT_DRIVER", "memory"),
            ("EVENT_STREAM_PUBLISHER_DRIVER", "direct"),
        ])
        .with_providers(|providers| {
            providers.add(ArchipelagoServiceProvider);
            providers.add(RpcHttpServiceProvider);
        })
}

async fn serve_iam() -> (String, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a free port");
    let socket = listener.local_addr().expect("an address");
    drop(listener);
    let address = format!("http://{socket}");
    let iam = service(IAM)
        .with_env("SERVER_HOST", socket.ip().to_string())
        .with_env("RPC_HTTP_PORT", socket.port().to_string())
        .with_config(|config: &mut Config, _: &Env| {
            config
                .section_mut::<Archipelago>()
                .caller(ANALYTICS, ANALYTICS_KEYS.1.clone())
                .caller(GATEWAY, GATEWAY_KEYS.1.clone());
        })
        .create();
    let server = tokio::spawn(async move {
        iam.command("rpc:serve").await.assert_successful();
    });
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            assert!(!server.is_finished(), "the RPC server stopped before listening");
            if tokio::net::TcpStream::connect(socket).await.is_ok() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the RPC server starts");

    (address, server)
}

fn analytics<const N: usize>(iam: &str, envs: [(&str, &str); N]) -> Application {
    let iam = iam.to_owned();

    service(ANALYTICS)
        .with_env("RPC_SIGN_KEY", ANALYTICS_KEYS.0.as_str())
        .with_envs(envs)
        .with_config(move |config: &mut Config, _env: &Env| {
            config.section_mut::<RpcHttp>().service(IAM, iam);
        })
        .create()
}

// analytics' call to `message`, signed at `timestamp`
async fn post(iam: &str, message: &str, payload: &Value, id: &str, timestamp: i64) -> client::Response {
    post_signed(iam, message, payload, id, timestamp, (ANALYTICS, &ANALYTICS_KEYS.0), ANALYTICS).await
}

// a call to Grants, signed now by `signer` with its key, and naming `caller`
async fn post_as(iam: &str, payload: &Value, id: &str, signer: (&str, &str), caller: &str) -> client::Response {
    let now = laravel::now().timestamp().as_second();

    post_signed(iam, "grants", payload, id, now, signer, caller).await
}

// a call signed as `Calls over HTTP` documents it, without the package: Ed25519 over the domain, then each field
// after its length on eight bytes
async fn post_signed(
    iam: &str,
    message: &str,
    payload: &Value,
    id: &str,
    timestamp: i64,
    (signer, key): (&str, &str),
    caller: &str,
) -> client::Response {
    let path = format!("/{IAM}/rpc/1/{message}");
    let body = json!({ "payload": payload }).to_string();
    let context = json!({ "call-id": id }).to_string();
    let timestamp = timestamp.to_string();
    let mut signed = b"archipelago-rpc-v1".to_vec();
    for field in [signer, &timestamp, &path, &body, &context] {
        signed.extend_from_slice(&(field.len() as u64).to_be_bytes());
        signed.extend_from_slice(field.as_bytes());
    }
    let key: [u8; 32] = hex::decode(key).expect("hex").try_into().expect("32 bytes");
    let signature = hex::encode(SigningKey::from_bytes(&key).sign(&signed).to_bytes());

    client::post(format!("{iam}{path}"))
        .accept_json()
        .header("x-rpc-caller", caller)
        .header("x-rpc-timestamp", timestamp)
        .header("x-rpc-context", context)
        .header("x-rpc-signature", signature)
        .body(body, "application/json")
        .await
        .expect("iam answers")
}
