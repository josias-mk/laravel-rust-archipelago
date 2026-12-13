use common::foundation::FoundationServiceProvider;
use laravel::Application;
use laravel::foundation::ApplicationBuilder;
use archipelago::rpc::RetryGuard;
use archipelago::{ArchipelagoServiceProvider, WithInterceptors};
use archipelago_rpc_http::RpcHttpServiceProvider;
use archipelago_stream_publisher_outbox::OutboxPublisherServiceProvider;
use archipelago_stream_transport_redis::RedisStreamServiceProvider;

use crate::config::cache::cache;
use crate::routes;

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_migrations(laravel::db::migrations!("database/migrations"))
        .with_config(cache)
        .with_providers(|providers| {
            providers.add(ArchipelagoServiceProvider);
            providers.add(RpcHttpServiceProvider);
            providers.add(RedisStreamServiceProvider);
            providers.add(OutboxPublisherServiceProvider);
            providers.add(FoundationServiceProvider);
        })
        .with_interceptors(|interceptors| {
            interceptors.rpc(|rpc| {
                rpc.append(RetryGuard);
            });
        })
        .with_routing(|routing, _| {
            routing.api(routes::api::routes).health("/up");
        })
}
