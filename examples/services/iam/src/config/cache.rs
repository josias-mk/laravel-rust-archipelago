use archipelago::config::DistributedStore;
use laravel::config::cache::StoreConfig;
use laravel::config::redis::ConnectionConfig;
use laravel::config::{Config, Env};

// gateway-cache, apart from the services' Redis: only iam writes it, only the gateway reads it.
pub fn cache(config: &mut Config, env: &Env) {
    if let Some(url) = env.get::<String>("GATEWAY_REDIS_URL") {
        config.redis.add_connection("gateway", ConnectionConfig::new(url));
        config.cache.add_store(
            "gateway",
            StoreConfig::custom("distributed").settings(DistributedStore::new().connection("gateway")),
        );
    }
}
