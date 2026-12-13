use laravel::Application;
use laravel::axum::Router;
use laravel::axum::body::Bytes;
use laravel::axum::extract::{DefaultBodyLimit, OriginalUri, Path, State};
use laravel::axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use laravel::axum::response::{IntoResponse, Response};
use laravel::axum::routing::post;
use laravel::console::{Console, command};
use laravel::http::RequestId;
use archipelago::config::Archipelago;
use tokio::sync::watch;
use tracing::Instrument;

use crate::config::RpcHttp;
use crate::receive::receive;

// what each call needs: the application, and the signal that SERVER_SHUTDOWN_TIMEOUT has passed since the stop
#[derive(Clone)]
struct Served {
    app: Application,
    cut_off: watch::Receiver<bool>,
}

// The RPC route alone, answered inside the application that runs the command, as `reverb:start` serves its own routes.
fn router(app: &Application, cut_off: watch::Receiver<bool>) -> Router {
    let config = app.config();
    let rpc = config.section::<RpcHttp>();
    let path = rpc.path(&config.section::<Archipelago>().name, "{version}", "{message}");

    Router::new()
        .route(&path, post(answer))
        .layer(DefaultBodyLimit::max(rpc.max_body_size))
        .with_state(Served { app: app.clone(), cut_off })
}

async fn answer(
    State(served): State<Served>,
    id: RequestId,
    Path((version, message)): Path<(u32, String)>,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let span = tracing::info_span!("rpc", otel.kind = "server", rpc.message = %message, rpc.version = version, url.path = uri.path(), request.id = %id);
    archipelago::__private::continue_trace(
        &span,
        headers.iter().filter_map(|(name, value)| Some((name.as_str(), value.to_str().ok()?))),
    );

    let mut cut_off = served.cut_off.clone();
    let answered = served
        .app
        .scope(async || match receive(version, message, uri.path(), &headers, &body).await {
            Ok(response) => response.into_http(),
            Err(error) if error.status().is_server_error() => {
                let status = error.status();
                laravel::report(error);
                status.into_response()
            }
            Err(error) => (error.status(), error.to_string()).into_response(),
        })
        .instrument(span);
    let mut response = tokio::select! {
        response = answered => response,
        Ok(_) = cut_off.wait_for(|cut| *cut) => (
            StatusCode::SERVICE_UNAVAILABLE,
            [(header::CONNECTION, "close")],
            "The server stopped before the call finished.",
        )
            .into_response(),
    };
    if let Ok(value) = HeaderValue::from_str(&id.to_string()) {
        response.headers_mut().insert("x-request-id", value);
    }

    response
}

/// Answer signed HTTP calls on RPC_HTTP_HOST and RPC_HTTP_PORT, without the application's routes.
#[command("rpc:serve", long_running)]
pub async fn rpc_serve(app: &Application, console: &mut Console) -> laravel::Result<()> {
    let config = app.config();
    let rpc = config.section::<RpcHttp>();
    let port = rpc
        .port
        .ok_or_else(|| laravel::Error::msg("rpc:serve requires RPC_HTTP_PORT"))?;
    let host = rpc.host.clone().unwrap_or_else(|| config.server.host.clone());
    let listener = tokio::net::TcpListener::bind((host.as_str(), port.get())).await?;
    console.info(format!("RPC server running at `http://{}`. Press Ctrl+C to stop.", listener.local_addr()?));

    // calls still running SERVER_SHUTDOWN_TIMEOUT after the stop get a 503, as the web server answers
    let (cut, cut_off) = watch::channel(false);
    let (stopping, grace) = (console.shutdown(), *config.server.shutdown_timeout);
    laravel::task::spawn(async move {
        stopping.await;
        tokio::time::sleep(grace).await;
        let _ = cut.send(true);
    });
    laravel::axum::serve(listener, router(app, cut_off))
        .with_graceful_shutdown(console.shutdown())
        .await?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use laravel::config::{Config, Env};
    use laravel::http::client;
    use laravel::testing::MakesHttpRequests;
    use laravel::time::ToSpan;
    use laravel::validation::Validate;
    use archipelago::rpc::{self, Message, PropagateContext, answers};
    use archipelago::testing;
    use archipelago::{ArchipelagoServiceProvider, WithInterceptors};
    use serde::{Deserialize, Serialize};
    use serde_json::json;

    use super::*;
    use crate::RpcHttpServiceProvider;

    struct Permissions(Vec<String>);

    #[derive(Message, Serialize, Deserialize, Validate)]
    #[rpc(service = "iam", answer = Vec<String>)]
    struct Grants {
        user_id: i64,
    }

    #[derive(Message, Serialize, Deserialize, Validate)]
    #[rpc(service = "roles", answer = Vec<String>)]
    struct Roles {
        user_id: i64,
    }

    // An answer uses the application's services, database, cache and configuration, and calls another service.
    #[answers]
    async fn grants(message: Grants) -> laravel::Result<Option<Vec<String>>> {
        // Bob's grants take five seconds: long enough for the server to stop meanwhile
        if message.user_id == 7 {
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        }
        let permissions = laravel::resolve::<Permissions>().await?;
        laravel::db::table("sqlite_master").count().await?;
        let roles = rpc::send(Roles { user_id: message.user_id }).await?.unwrap_or_default();
        laravel::cache::put("grants:last-user", message.user_id, 1.minutes()).await?;
        let service = laravel::config().section::<Archipelago>().name.clone();
        let tenant = laravel::context::get::<serde_json::Value>("tenant").unwrap_or_default();
        let tenant = tenant["name"].as_str().unwrap_or_default().to_owned();

        Ok((message.user_id == 42).then(|| [permissions.0.clone(), roles, vec![service, tenant]].concat()))
    }

    fn iam() -> Application {
        Application::configure()
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .with_envs([
                ("SERVICE_NAME", "iam"),
                ("DB_CONNECTION", "sqlite"),
                ("DATABASE_URL", "sqlite::memory:"),
                ("RPC_SECRET", "test-secret"),
                ("EVENT_STREAM_PUBLISHER_DRIVER", "direct"),
                ("EVENT_STREAM_TRANSPORT_DRIVER", "memory"),
            ])
            .with_providers(|providers| {
                providers.add(ArchipelagoServiceProvider);
                providers.add(RpcHttpServiceProvider);
            })
            .with_interceptors(|interceptors| {
                interceptors.rpc(|rpc| {
                    rpc.append(PropagateContext);
                });
            })
            .with_config(|config: &mut Config, _: &Env| {
                config.section_mut::<Archipelago>().discover(env!("CARGO_CRATE_NAME"));
                config.section_mut::<RpcHttp>().path = "internal/{service}/{version}/{message}".to_owned();
            })
            .with_services(|services| {
                services.instance(Permissions(vec!["analytics.signups.read".to_owned()]));
            })
            .with_routing(|routing, _| {
                routing.health("/up");
                routing.routes(|route| {
                    route.post("/api/v1/login", || async { "application route" });
                });
            })
            .create()
    }

    #[tokio::test]
    async fn internal_calls_keep_application_dependencies_without_its_web_routes() -> laravel::Result<()> {
        let app = iam();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let rpc = format!("http://{}", listener.local_addr()?);
        let (_cut, cut_off) = watch::channel(false);
        tokio::spawn(laravel::axum::serve(listener, router(&app, cut_off)).into_future());

        assert!(!app.routes().iter().any(|route| route.uri == "/internal/iam/{version}/{message}"));
        app.post("/internal/iam/1/grants").await.assert_not_found();

        let body = json!({ "payload": { "user_id": 42 } }).to_string();
        app.scope(async || -> laravel::Result<()> {
            let roles = testing::rpc::fake().await;
            roles.answer::<Roles>(Some(vec!["admin".to_owned()]));

            assert_eq!(client::post(format!("{rpc}/api/v1/login")).await?.status().as_u16(), 404);
            assert_eq!(client::get(format!("{rpc}/up")).await?.status().as_u16(), 404);
            assert_eq!(client::get(format!("{rpc}/internal/iam/1/grants")).await?.status().as_u16(), 405);
            assert_eq!(client::post(format!("{rpc}/internal/iam/1/grants")).await?.status().as_u16(), 403);
            let too_large = client::post(format!("{rpc}/internal/iam/1/grants"))
                .body("x".repeat(2_097_153), "application/json")
                .await?;
            assert_eq!(too_large.status().as_u16(), 413);

            let context = r#"{"call-id":"a","context.tenant":"{\"id\":7,\"name\":\"acme\"}"}"#;
            let timestamp = laravel::now().timestamp().as_second().to_string();
            let signature = crate::signature::sign("test-secret", &timestamp, "/internal/iam/1/grants", &body, context)?;
            let response = client::post(format!("{rpc}/internal/iam/1/grants"))
                .header("x-request-id", "gateway-42")
                .header(crate::headers::TIMESTAMP, timestamp)
                .header(crate::headers::CONTEXT, context)
                .header(crate::headers::SIGNATURE, signature)
                .body(body.clone(), "application/json")
                .await?;
            assert_eq!(response.status().as_u16(), 200);
            assert_eq!(response.header("x-request-id"), Some("gateway-42"));
            assert_eq!(response.json::<Vec<String>>()?, ["analytics.signups.read", "admin", "iam", "acme"]);
            let sent = roles.sent();
            assert_eq!(sent[0].headers.get("context.tenant").map(String::as_str), Some(r#"{"id":7,"name":"acme"}"#));
            roles.assert_sent::<Roles>(|roles| roles.user_id == 42);
            assert_eq!(laravel::cache::get::<i64>("grants:last-user").await?, Some(42));
            Ok(())
        })
        .await
    }

    #[tokio::test]
    async fn a_call_still_running_when_the_shutdown_timeout_passes_gets_a_503() -> laravel::Result<()> {
        let app = iam();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let rpc = format!("http://{}", listener.local_addr()?);
        let (cut, cut_off) = watch::channel(false);
        tokio::spawn(laravel::axum::serve(listener, router(&app, cut_off)).into_future());

        app.scope(async || -> laravel::Result<()> {
            let body = json!({ "payload": { "user_id": 7 } }).to_string();
            let context = r#"{"call-id":"b"}"#;
            let timestamp = laravel::now().timestamp().as_second().to_string();
            let signature = crate::signature::sign("test-secret", &timestamp, "/internal/iam/1/grants", &body, context)?;
            let bob = client::post(format!("{rpc}/internal/iam/1/grants"))
                .header(crate::headers::TIMESTAMP, timestamp)
                .header(crate::headers::CONTEXT, context)
                .header(crate::headers::SIGNATURE, signature)
                .body(body, "application/json");
            let cutting = async {
                tokio::time::sleep(std::time::Duration::from_millis(300)).await;
                let _ = cut.send(true);
            };
            let (bob, ()) = tokio::join!(bob, cutting);

            assert_eq!(bob?.status().as_u16(), 503);
            Ok(())
        })
        .await
    }
}
