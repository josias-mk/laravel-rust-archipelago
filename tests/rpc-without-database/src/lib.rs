use laravel::Application;
use laravel::foundation::ApplicationBuilder;
use laravel::validation::Validate;
use archipelago::ArchipelagoServiceProvider;
use archipelago::rpc::{self, Message};
use archipelago_rpc_http::RpcHttpServiceProvider;
use serde::{Deserialize, Serialize};

pub const GATEWAY: &str = "gateway";
// a development pair only: the gateway signs with the first, iam checks with the second
pub const GATEWAY_SIGN_KEY: &str = "1111111111111111111111111111111111111111111111111111111111111111";
pub const GATEWAY_VERIFY_KEY: &str = "d04ab232742bb4ab3a1368bd4615e4e6d0224ab71a016baf8520a332c9778737";

#[derive(Message, Serialize, Deserialize, Validate)]
#[rpc(service = "iam", answer = i64)]
pub struct FindUserByToken {
    #[validate(required)]
    pub token: String,
}

pub async fn user_of_token(token: &str) -> laravel::Result<Option<i64>> {
    rpc::send(FindUserByToken { token: token.to_owned() }).await
}

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_providers(|providers| {
            providers.add(ArchipelagoServiceProvider);
            providers.add(RpcHttpServiceProvider);
        })
}

pub mod testing {
    use laravel::Application;

    pub fn create() -> Application {
        super::configure()
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .with_envs([
                ("SERVICE_NAME", super::GATEWAY),
                ("RPC_SIGN_KEY", super::GATEWAY_SIGN_KEY),
                ("EVENT_STREAM_TRANSPORT_DRIVER", "memory"),
                ("EVENT_STREAM_PUBLISHER_DRIVER", "direct"),
            ])
            .create()
    }
}
