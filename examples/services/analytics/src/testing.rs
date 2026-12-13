use common::foundation::enums::Service;
use laravel::Application;
use laravel::config::cache::StoreConfig;
use laravel::config::{Config, Env};
use laravel::foundation::ApplicationBuilder;

pub fn create() -> Application {
    configure().create()
}

// each test gets an empty in-memory SQLite database and caches; events stay in the process, calls to iam are faked
pub fn configure() -> ApplicationBuilder {
    crate::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("SERVICE_NAME", Service::Analytics.name()),
            ("DATABASE_URL", "sqlite::memory:"),
            ("CACHE_STORE", "memory"),
            ("IAM_HOST", "http://127.0.0.1:9001"),
            ("RPC_SECRET", "a-secret-for-tests"),
            ("GATEWAY_SECRET", "another-secret-for-tests"),
            ("EVENT_STREAM_TRANSPORT_DRIVER", "memory"),
            ("EVENT_STREAM_PUBLISHER_DRIVER", "direct"),
        ])
        .with_config(|config: &mut Config, _env: &Env| {
            config.cache.add_store("distributed", StoreConfig::Memory);
        })
        .refresh_database()
}
