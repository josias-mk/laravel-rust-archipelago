use common::foundation::enums::Service;
use laravel::config::{Config, Env};
use archipelago::config::Archipelago;

pub fn archipelago(config: &mut Config, env: &Env) {
    // The services allowed to call iam, with each one's verifying key: only rpc:serve requires them.
    let archipelago = config.section_mut::<Archipelago>();
    for (caller, variable) in [
        (Service::Analytics, "RPC_ANALYTICS_VERIFY_KEY"),
        (Service::Gateway, "RPC_GATEWAY_VERIFY_KEY"),
    ] {
        if let Some(key) = env.get::<String>(variable) {
            archipelago.caller(caller.name(), key);
        }
    }
}
