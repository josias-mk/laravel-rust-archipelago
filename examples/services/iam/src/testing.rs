use common::foundation::enums::Service;
use laravel::Application;
use laravel::config::cache::StoreConfig;
use laravel::config::{Config, Env};
use laravel::foundation::ApplicationBuilder;
use archipelago::rpc::auth::generate;

pub fn create() -> Application {
    configure().create()
}

// each test gets an empty in-memory SQLite database and caches; events stay in the process; the callers' keys
// are drawn for the test, since no test signs a call to iam
pub fn configure() -> ApplicationBuilder {
    let (_, analytics) = generate();
    let (_, gateway) = generate();

    crate::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("RPC_ANALYTICS_VERIFY_KEY", analytics)
        .with_env("RPC_GATEWAY_VERIFY_KEY", gateway)
        .with_envs([
            ("SERVICE_NAME", Service::Iam.name()),
            ("DATABASE_URL", "sqlite::memory:"),
            ("CACHE_STORE", "memory"),
            ("GATEWAY_SECRET", "another-secret-for-tests"),
            ("EVENT_STREAM_TRANSPORT_DRIVER", "memory"),
            ("EVENT_STREAM_PUBLISHER_DRIVER", "direct"),
        ])
        .with_config(|config: &mut Config, _env: &Env| {
            config.cache.add_store("distributed", StoreConfig::Memory);
        })
        .refresh_database()
}
