use laravel::config::redis::Redis;
use laravel::config::{Config, Env};
use laravel::container::Container;
use laravel::foundation::ServiceProvider;
use archipelago::config::Archipelago;

use crate::config::RedisStream;
use crate::transport::RedisStreamTransport;

pub struct RedisStreamServiceProvider;

impl ServiceProvider for RedisStreamServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    // a missing connection would only show at the first read or send
    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        let config = app.config();
        let connection = &config.section::<RedisStream>().connection;
        if config.section::<Archipelago>().transport_driver == "redis"
            && !config.section::<Redis>().connections.contains_key(connection)
        {
            return Err(laravel::Error::msg(format!(
                "EVENT_STREAM_TRANSPORT_REDIS_CONNECTION is `{connection}`, which isn't a Redis connection of config.redis"
            )));
        }

        Ok(())
    }
}

// a service has `redis` once it registered this provider, which sets the RedisStream section
archipelago::stream_transport! {
    name: "redis",
    enabled: |config: &Config| config.get::<RedisStream>().is_some(),
    make: |app: Container| async move { Ok(RedisStreamTransport::new(app.config().section::<RedisStream>().clone())) },
}
