use app::{FindUserByToken, GATEWAY};
use laravel::config::{Config, Env};
use archipelago::config::Archipelago;
use archipelago::rpc::answers;

#[answers(callers = [GATEWAY])]
async fn find_user_by_token(message: FindUserByToken) -> laravel::Result<Option<i64>> {
    Ok((message.token == "ada-token").then_some(42))
}

fn main() -> std::process::ExitCode {
    app::configure()
        .with_config(|config: &mut Config, env: &Env| {
            if let Some(key) = env.get::<String>("RPC_GATEWAY_VERIFY_KEY") {
                config.section_mut::<Archipelago>().caller(GATEWAY, key);
            }
        })
        .with_routing(|routing, _| {
            routing.health("/up");
            routing.routes(|route| {
                route.post("/api/v1/login", || async { "application route" });
            });
        })
        .run()
}
