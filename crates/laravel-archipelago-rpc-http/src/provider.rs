use laravel::config::{Config, Env};
use laravel::container::{Container, Registrar};
use laravel::foundation::ServiceProvider;
use archipelago::config::Archipelago;

use crate::config::RpcHttp;
use crate::transport::HttpTransport;

pub struct RpcHttpServiceProvider;

impl ServiceProvider for RpcHttpServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.discover(env!("CARGO_CRATE_NAME"));
    }
}

// a service has `http` once it registered this provider, which sets the RpcHttp section
archipelago::rpc_transport! {
    name: "http",
    enabled: |config: &Config| config.get::<RpcHttp>().is_some(),
    make: |app: Container| async move {
        Ok(HttpTransport::new(
            app.config().section::<RpcHttp>().clone(),
            app.config().section::<Archipelago>(),
        ))
    },
}
