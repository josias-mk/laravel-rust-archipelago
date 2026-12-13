use laravel::Application;
use laravel::foundation::ApplicationBuilder;
use archipelago::ArchipelagoServiceProvider;
use archipelago_stream_publisher_outbox::OutboxPublisherServiceProvider;
use archipelago_stream_transport_redis::RedisStreamServiceProvider;

use crate::config::archipelago::archipelago;

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_migrations(laravel::db::migrations!("database/migrations"))
        .with_providers(|providers| {
            providers.add(ArchipelagoServiceProvider);
            providers.add(RedisStreamServiceProvider);
            providers.add(OutboxPublisherServiceProvider);
        })
        .with_config(archipelago)
        .with_routing(|routing, _| {
            routing.health("/up");
        })
}
